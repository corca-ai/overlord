//! Agents of this host write to each other. A real process stands for each agent.

use std::io::{Read, Write};
use std::process::{Child, Command};
use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};

use super::http::{Answer, Daemon, TRUSTED, request};
use super::test_session;
use crate::procs::{self, Agent};
use crate::team::{Label, Outcome};
use crate::tmux::fake;

impl Daemon {
    fn post_with(&self, path: &str, body: &Value, headers: &[(&str, &str)]) -> Answer {
        let headers = [&TRUSTED, headers].concat();
        self.ask(request(
            tiny_http::Method::Post,
            path,
            &headers,
            body.to_string().leak(),
        ))
    }
}

struct Program(Child);

impl Drop for Program {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn agent(pane: &str, name: Option<&str>) -> (Program, super::Session) {
    let program = Program(Command::new("/bin/sleep").arg("600").spawn().unwrap());
    let mut s = test_session(pane, Some(Agent::Claude), Some("idle"), 10);
    s.pid = i32::try_from(program.0.id()).unwrap();
    s.started = procs::bsd_info(s.pid).map(|i| i.start_secs);
    s.label = Label {
        name: name.map(String::from),
        ..Label::default()
    };
    (program, s)
}

fn send(daemon: &Daemon, from: &Program, to: &str, text: &str) -> (u16, Value) {
    let body = json!({ "caller": { "pid": from.0.id() }, "to": to, "text": text });
    let answer = daemon.post("/api/team/send", &body);
    (answer.status, answer.json())
}

/// What an agent reads at this moment.
fn read(daemon: &Daemon, session: &super::Session) -> String {
    let owner = super::super::team_api::owner(session).unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    let reply = Box::new(move |outcome| tx.send(outcome).unwrap());
    let until = Some(std::time::Instant::now());
    let waiter = crate::team::Waiter {
        owner,
        command: owner,
        until,
        reply,
    };
    daemon.0.inboxes.wait(waiter).unwrap();
    let Outcome::Messages(text, receipt) = rx.try_recv().unwrap() else {
        return String::new();
    };
    let printed = daemon.post("/api/team/printed", &serde_json::to_value(receipt).unwrap());
    assert_eq!(printed.json()["ok"], true);
    text
}

#[test]
fn an_agent_writes_to_another_by_its_full_address() {
    let daemon = Daemon::new();
    let ((engine, engine_s), (_research, research_s)) = (agent("%1", Some("engine")), agent("%2", Some("research")));
    let (nobody, nobody_s) = agent("%3", None);
    let again = [&engine_s, &research_s].map(|s| (s.pid, s.started));
    daemon.0.pretend(vec![engine_s, research_s, nobody_s]);
    let (status, said) = send(&daemon, &engine, "research@mac", "측정 끝났어.");
    assert_eq!(
        (status, said),
        (200, json!({ "saved": true, "waiting": false, "state": "idle" }))
    );
    let refused = |to: &str| send(&daemon, &engine, to, "x").0;
    assert_eq!(
        (refused("research"), refused("other@mac"), refused("research@moon")),
        (400, 404, 404)
    );
    let (status, said) = send(&daemon, &nobody, "engine@mac", "x");
    assert!(
        status == 409
            && said["error"]
                .as_str()
                .unwrap()
                .contains("tmux set -p -t %3 @overlord_name NAME")
    );
    let listed = daemon.0.local_session_values();
    assert_eq!((&listed[0]["unread"], &listed[1]["unread"]), (&json!(0), &json!(1)));
    let (_, mut session) = agent("%2", None);
    (session.pid, session.started) = again[1];
    assert_eq!(read(&daemon, &session), "engine@mac\t측정 끝났어.\n");
    assert_eq!(read(&daemon, &session), "");
}

#[test]
fn a_name_used_twice_neither_sends_nor_receives_until_it_is_cleared() {
    let daemon = Daemon::new();
    let sessions = || {
        [
            agent("%1", Some("twin")),
            agent("%2", Some("twin")),
            agent("%3", Some("other")),
        ]
    };
    let [(one, mut a), (_two, mut b), (other, c)] = sessions();
    crate::team::mark_duplicates([&mut a.label, &mut b.label].into_iter());
    daemon.0.pretend(vec![a, b, c]);
    assert_eq!(send(&daemon, &one, "other@mac", "x").0, 409);
    assert_eq!(send(&daemon, &other, "twin@mac", "x").0, 409);
    assert!(daemon.0.local_session_values().iter().all(|s| s["unread"] == 0));
}

#[test]
fn only_commands_of_this_host_speak_for_its_agents() {
    let daemon = Daemon::new();
    let (engine, session) = agent("%1", Some("engine"));
    daemon.0.pretend(vec![session]);
    let body = json!({ "caller": { "pid": engine.0.id() }, "to": "engine@mac", "text": "x" });
    let forwarded = daemon.post_with("/api/team/send", &body, &[("X-Forwarded-For", "100.64.0.9")]);
    assert_eq!(forwarded.status, 403);
    // Another daemon may, for agents of its own.
    let letter = |from: &str| json!({ "from": from, "to": "engine", "text": "hello" });
    let delivered = daemon.post_with(
        "/api/team/deliver",
        &letter("a@m2"),
        &[("X-Forwarded-For", "100.64.0.9")],
    );
    assert_eq!(delivered.status, 200);
    assert_eq!(daemon.post("/api/team/deliver", &letter("a\tb@m2")).status, 400);
}

#[test]
fn an_agent_learns_who_it_is_and_a_stranger_why_not() {
    let daemon = Daemon::new();
    let (engine, session) = agent("%1", Some("engine"));
    daemon.0.pretend(vec![session]);
    let me = |pid: u32| daemon.get(&format!("/api/team/me?pid={pid}")).json();
    let known = me(engine.0.id());
    assert_eq!(
        (&known["host"], &known["me"]["name"]),
        (&json!("mac"), &json!("engine"))
    );
    assert!(me(1)["reason"].as_str().unwrap().contains("not started by an agent"));
    let forwarded = daemon.get_with("/api/team/me?pid=1", &[("X-Forwarded-For", "100.64.0.9")]);
    assert_eq!(forwarded.status, 403);
}

/// Asks a daemon that has only so many workers.
#[derive(Clone, Copy)]
struct Address(std::net::SocketAddr);

impl Address {
    fn new() -> (Arc<tiny_http::Server>, Self) {
        let server = Arc::new(tiny_http::Server::http("127.0.0.1:0").unwrap());
        let address = server.server_addr().to_ip().unwrap();
        (server, Self(address))
    }

    fn serve(server: &Arc<tiny_http::Server>, http: &Arc<super::super::Http>, workers: usize) {
        for _ in 0..workers {
            let (http, server) = (Arc::clone(http), Arc::clone(server));
            std::thread::spawn(move || {
                while let Ok(req) = server.recv() {
                    http.handle(req);
                }
            });
        }
    }

    fn get(self, path: &str) -> Value {
        let headers = format!("Host: {}\r\nConnection: close", self.0);
        let mut stream = std::net::TcpStream::connect(self.0).unwrap();
        write!(stream, "GET {path} HTTP/1.1\r\n{headers}\r\n\r\n").unwrap();
        let mut answer = String::new();
        stream.read_to_string(&mut answer).unwrap();
        serde_json::from_str(answer.split_once("\r\n\r\n").unwrap().1).unwrap()
    }

    fn post(self, path: &str, body: &Value) -> (u16, Value) {
        self.post_from("127.0.0.1", path, body)
    }

    fn post_from(self, source: &str, path: &str, body: &Value) -> (u16, Value) {
        let mut client = crate::push_http::HttpClient::new().unwrap();
        let source = format!("X-Forwarded-For: {source}");
        let mut headers = vec!["X-Overlord: 1"];
        // The proxy names the source; a command on the host itself goes without one.
        if source != "X-Forwarded-For: 127.0.0.1" {
            headers.push(&source);
        }
        let url = format!("http://{}{path}", self.0);
        let (status, text) = client
            .post(&url, &headers, body.to_string().as_bytes(), 10_000)
            .unwrap();
        (status, serde_json::from_str(&text).unwrap())
    }
}

#[test]
fn waiting_takes_no_worker_and_ends_with_the_first_message() {
    // On Linux the daemon looks up who is connected to the port it was given.
    let (server, address) = Address::new();
    let daemon = Daemon::called("mac", &address.0.to_string(), Vec::new(), &[]);
    let (engine, session) = agent("%1", Some("engine"));
    daemon.0.pretend(vec![session]);
    let http = Arc::new(daemon.0);
    Address::serve(&server, &http, 1);
    let wait = |ms: Option<u64>| json!({ "caller": { "pid": engine.0.id() }, "timeout_ms": ms });
    let refused = |body: &Value| address.post("/api/team/wait", body).0;
    assert_eq!(
        (refused(&json!({})), refused(&json!({ "caller": { "pid": 1 } }))),
        (400, 409)
    );
    assert_eq!(address.post_from("100.64.0.9", "/api/team/wait", &wait(Some(0))).0, 403);
    let looked = address.post("/api/team/wait", &wait(Some(0)));
    assert_eq!(looked, (200, json!({ "timed_out": true })));
    let forever = wait(None);
    let waiting = std::thread::spawn(move || address.post("/api/team/wait", &forever));
    while http.local_session_values()[0]["waiting"] != true {
        std::thread::sleep(Duration::from_millis(5));
    }
    let letter = json!({ "from": "a@m2", "to": "engine", "text": "go" });
    assert_eq!(address.post("/api/team/deliver", &letter).1["waiting"], true);
    let (status, said) = waiting.join().unwrap();
    assert_eq!((status, &said["text"]), (200, &json!("a@m2\tgo\n")));
}

/// `far` cannot dial `mac`, which keeps a line open to it. Nothing listens at the address that
/// `far` has for `mac`, but it is on the machine the line comes from.
fn hosts_with_a_line(consent: &[&str]) -> (Arc<super::super::Http>, Arc<super::super::Http>, Address) {
    let mac_url = ("mac".to_string(), "http://127.0.0.1:1".to_string());
    let (server, address) = Address::new();
    let far_url = ("far".to_string(), format!("http://{}", address.0));
    let far = Arc::new(Daemon::called("far", &address.0.to_string(), vec![mac_url, far_url.clone()], consent).0);
    // One is taken by who asks, until another has let the line in.
    Address::serve(&server, &far, 2);
    let mac = Arc::new(Daemon::called("mac", "127.0.0.1:7377", vec![far_url], &["far"]).0);
    (far, mac, address)
}

#[test]
fn a_host_that_cannot_dial_writes_and_lists_over_the_line_that_the_other_keeps_open() {
    let (far, mac, address) = hosts_with_a_line(&["far"]);
    let ((writer, writer_s), (_engine, engine_s)) = (agent("%1", Some("writer")), agent("%2", Some("engine")));
    far.pretend(vec![writer_s]);
    mac.pretend(vec![engine_s]);
    super::super::team_link::start(&mac);
    let write = |to: &str, text: &str| {
        let body = json!({ "caller": { "pid": writer.0.id() }, "to": to, "text": text });
        address.post("/api/team/send", &body)
    };
    assert_eq!(write("engine@mac", "hello").1["saved"], true);
    let (status, said) = write("nobody@mac", "hello");
    assert_eq!((status, &said["error"]), (404, &json!("nobody is called nobody@mac")));
    assert_eq!(mac.local_session_values()[0]["unread"], 1);
    let hosts = address.get("/api/team?all=1")["hosts"].clone();
    assert_eq!(
        (&hosts[1]["host"], &hosts[1]["agents"][0]["name"]),
        (&json!("mac"), &json!("engine"))
    );
}

#[test]
fn a_line_is_taken_only_with_consent_and_from_the_host_it_names() {
    let hello = |host: &str| json!({ "host": host, "answer": null });
    let (_, _, unasked) = hosts_with_a_line(&[]);
    assert_eq!(unasked.post("/api/team/link", &hello("mac")).0, 403);
    let (_, _, address) = hosts_with_a_line(&["far"]);
    assert_eq!(address.post("/api/team/link", &hello("other")).0, 403);
    let elsewhere = address.post_from("100.64.0.9", "/api/team/link", &hello("mac"));
    assert_eq!(elsewhere.0, 403);
}

#[test]
fn what_never_left_is_told_from_what_may_have_arrived() {
    use super::super::team_link::{Ask, Reply};
    let (far, _mac, address) = hosts_with_a_line(&["far"]);
    let ask = |ms| far.links.ask("mac", Ask::List, Duration::from_millis(ms));
    assert!(matches!(ask(20), Reply::NotAsked), "no line is open");
    // This one hears the question, and never answers.
    let line = std::thread::spawn(move || address.post("/api/team/link", &json!({ "host": "mac", "answer": null })));
    while !far.links.has_line("mac") {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(matches!(ask(100), Reply::Lost));
    assert_eq!(line.join().unwrap().1["ask"], "list");
}

#[test]
fn the_team_lists_agents_and_says_which_host_did_not_answer() {
    let mut daemon = Daemon::new();
    daemon.0.cfg.peers.push(("away".into(), "http://127.0.0.1:1".into()));
    let local = daemon.get("/api/team");
    assert_eq!(
        (local.status, local.json()["agents"].clone()),
        (200, json!([])),
        "no agents run here"
    );
    let all = daemon.get("/api/team?all=1").json();
    let own = &all["hosts"][0];
    assert_eq!((&own["host"], &own["agents"]), (&json!("mac"), &json!([])));
    assert!(own["capacity"]["cores"].is_u64() && own["accounts"].is_array(), "{own}");
    assert_eq!(all["hosts"][1], json!({ "host": "away", "agents": null }));
    fake::with(|t| t.silent = Some("list-panes"));
    daemon.0.invalidate_scan();
    assert_eq!(
        daemon.get("/api/team").status,
        503,
        "nothing is known, which is not nobody"
    );
}

#[test]
fn a_session_carries_the_name_and_project_of_its_pane() {
    let daemon = Daemon::new();
    fake::with(|t| {
        let options = "@overlord_project shop\n@overlord_name engine\n";
        t.options.insert(0, options.into());
    });
    let session = daemon.get("/api/sessions").json()["sessions"][0].clone();
    assert_eq!(
        (&session["name"], &session["project"]),
        (&json!("engine"), &json!("shop"))
    );
    assert_eq!(session["name_duplicate"], false);
}

fn words(line: &[&str]) -> Vec<String> {
    line.iter().map(|w| w.to_string()).collect()
}

/// This process is both the agent and the command it runs.
#[test]
fn the_commands_find_the_daemon_and_say_by_their_status_what_came_of_it() {
    use crate::team::cli::{announce, list, send, wait};
    let (server, address) = Address::new();
    let daemon = Daemon::called("mac", &address.0.to_string(), Vec::new(), &[]);
    let (_program, mut me) = agent("%1", Some("me"));
    me.pid = i32::try_from(std::process::id()).unwrap();
    me.started = procs::bsd_info(me.pid).map(|i| i.start_secs);
    let (_engine, engine) = agent("%2", Some("engine"));
    daemon.0.pretend(vec![me, engine]);
    let http = Arc::new(daemon.0);
    assert_eq!(send(&words(&["engine@mac", "no daemon yet"])), 1);
    assert_eq!((list(), wait(&[])), (1, 1));
    announce(&address.0.to_string());
    Address::serve(&server, &http, 2);
    assert_eq!(list(), 0);
    let now = words(&["--timeout", "0"]);
    assert_eq!(wait(&now), 3, "there is nothing");
    assert_eq!(send(&words(&["me@mac", "note to myself"])), 0);
    assert_eq!(wait(&now), 0);
    assert_eq!(wait(&now), 3, "it was printed, and is gone");
    assert_eq!(send(&words(&["nobody@mac", "x"])), 1);
    assert_eq!(send(&words(&["engine@mac", "two\nlines"])), 1);
    let misused = [
        send(&words(&["engine", "x"])),
        send(&words(&["engine@mac"])),
        wait(&words(&["30m"])),
    ];
    assert_eq!(misused, [2; 3]);
    assert_eq!(http.local_session_values()[1]["unread"], 0);
}
