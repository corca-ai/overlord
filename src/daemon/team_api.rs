//! What `overlord list` asks of the daemon (`/api/team`).

use serde_json::{Value, json};

use super::Http;
use super::http_util::{Resp, err, json_resp, query};
use super::scan::Session;
use crate::fs_util::lock;
use crate::procs::Agent;
use crate::push_http::HttpClient;

/// How long another host may take to tell who works there.
const PATIENCE_MS: i64 = 5_000;

fn member(s: &Session) -> Value {
    json!({
        "pane": s.pane.id,
        "agent": s.agent.map(Agent::as_str),
        "name": s.label.name,
        "problem": s.label.problem,
        "project": s.label.project,
        "state": s.state.as_ref().map_or("unknown", |state| state.kind),
    })
}

/// What another host says of itself, or nothing if it cannot be asked or does not know its agents.
fn report_of(url: &str) -> Option<Value> {
    let body = HttpClient::new()?.get(&format!("{url}/api/team"), PATIENCE_MS)?;
    let answer: Value = serde_json::from_slice(&body).ok()?;
    answer["agents"].is_array().then_some(answer)
}

impl Http {
    fn local_members(&self) -> Option<Vec<Value>> {
        let sessions = self.cached_scan();
        let known = !self.scan_is_outdated();
        known.then(|| sessions.iter().filter(|s| s.has_agent()).map(member).collect())
    }

    /// The agents of this host, what is free of it, and the accounts it is logged in to.
    fn own_report(&self) -> Option<Value> {
        crate::quota::touch();
        let agents = self.local_members()?;
        let accounts = lock(&self.quotas)["accounts"].clone();
        let capacity = crate::metrics::capacity();
        Some(json!({ "host": self.cfg.name, "agents": agents, "capacity": capacity, "accounts": accounts }))
    }

    /// What every configured host says of itself, or `null` for its agents where it did not
    /// answer. The others are asked at the same time, and each for itself only.
    fn all_reports(&self) -> Vec<Value> {
        let others: Vec<_> = self.cfg.others().collect();
        let answers: Vec<_> = std::thread::scope(|scope| {
            let asked: Vec<_> = others
                .iter()
                .map(|(_, url)| std::thread::Builder::new().spawn_scoped(scope, || report_of(url)))
                .collect();
            let own = self.own_report();
            let answers = asked.into_iter().map(|t| t.ok().and_then(|t| t.join().ok()).flatten());
            std::iter::once(own).chain(answers).collect()
        });
        let names = std::iter::once(&self.cfg.name).chain(others.iter().map(|(name, _)| name));
        names
            .zip(answers)
            .map(|(host, report)| {
                let mut report = report.unwrap_or_else(|| json!({ "agents": null }));
                // By the name that is used here.
                report["host"] = host.as_str().into();
                report
            })
            .collect()
    }

    pub(super) fn api_team(&self, url: &str) -> Resp {
        if query(url).contains_key("all") {
            return json_resp(200, &json!({ "hosts": self.all_reports() }));
        }
        match self.own_report() {
            Some(report) => json_resp(200, &report),
            None => err(503, crate::tmux::NO_ANSWER),
        }
    }
}
