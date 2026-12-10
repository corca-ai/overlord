//! Delivery to all or explicitly selected Web Push subscriptions.
use super::*;

pub(super) fn selected<'a>(
    subs: &'a [Subscription],
    endpoints: Option<&'a [String]>,
) -> impl Iterator<Item = &'a Subscription> {
    subs.iter()
        .filter(move |sub| endpoints.is_none_or(|list| list.contains(&sub.endpoint)))
}

pub fn send_all(title: &str, body: &str, url: &str, tag: &str) -> usize {
    send_selected(title, body, url, tag, None).sent
}

#[derive(Default, serde::Serialize)]
pub struct SendResult {
    pub sent: usize,
    pub rejected: usize,
    pub unknown: usize,
    pub not_attempted: usize,
}

/// Send to explicitly selected existing subscriptions, never to all subscribers.
pub fn send_to(title: &str, body: &str, url: &str, tag: &str, endpoints: &[String]) -> SendResult {
    send_selected(title, body, url, tag, Some(endpoints))
}

pub(super) fn account_delivery(result: &mut SendResult, response: Result<(u16, String), String>) -> bool {
    result.not_attempted -= 1;
    match response {
        Ok((200..=299, _)) => result.sent += 1,
        Ok((code @ 400..=499, detail)) => {
            result.rejected += 1;
            eprintln!("overlord: push failed HTTP {code}: {detail}");
            return matches!(code, 404 | 410);
        }
        Ok((code, detail)) => {
            result.unknown += 1;
            eprintln!("overlord: push failed HTTP {code}: {detail}");
        }
        Err(e) => {
            result.unknown += 1;
            eprintln!("overlord: push error: {e}");
        }
    }
    false
}

fn send_selected(title: &str, body: &str, url: &str, tag: &str, endpoints: Option<&[String]>) -> SendResult {
    let mut result = SendResult {
        not_attempted: endpoints.map_or(0, |list| list.iter().collect::<HashSet<_>>().len()),
        ..SendResult::default()
    };
    let Some((vapid, subs)) = load_push_targets() else {
        return result;
    };
    if endpoints.is_none() {
        result.not_attempted = subs.len();
    }
    let Ok(payload) = serde_json::to_vec(
        &json!({ "title": title, "body": body, "url": url, "tag": tag, "external": endpoints.is_some() }),
    ) else {
        return result;
    };
    let Some(mut http) = HttpClient::new() else {
        eprintln!("overlord: push error: curl init failed");
        return result;
    };
    let mut expired = Vec::new();
    for sub in selected(&subs, endpoints) {
        if account_delivery(&mut result, post_push(&mut http, &vapid, sub, &payload)) {
            expired.push(sub.endpoint.clone());
        }
    }
    prune_expired(&expired);
    result
}
