use super::*;
use std::sync::mpsc::{Receiver, channel};
use tiny_http::{Response, Server};

/// Answers each path in its own way and tells what it was sent.
fn server() -> (String, Receiver<String>) {
    let server = Server::http("127.0.0.1:0").unwrap();
    let url = format!("http://{}", server.server_addr());
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        while let Ok(mut req) = server.recv() {
            let mut body = String::new();
            req.as_reader().read_to_string(&mut body).unwrap();
            let headers: Vec<_> = req.headers().iter().map(ToString::to_string).collect();
            let _ = tx.send(format!(
                "{} {} {} | {body}",
                req.method(),
                req.url(),
                headers.join("; ")
            ));
            let answer = match req.url() {
                "/gone" => Response::from_string(" gone \n").with_status_code(410),
                "/huge" => Response::from_string("x".repeat(MAX_BODY + 1)),
                _ => Response::from_string("fine"),
            };
            let _ = req.respond(answer);
        }
    });
    (url, rx)
}

#[test]
fn a_get_returns_the_body_of_a_success_only() {
    let (url, _) = server();
    let mut http = HttpClient::new().unwrap();
    assert_eq!(http.get(&url, 5_000).as_deref(), Some(&b"fine"[..]));
    assert_eq!(http.get(&format!("{url}/gone"), 5_000), None);
    assert_eq!(
        http.get(&format!("{url}/huge"), 5_000),
        None,
        "a body without end is cut off"
    );
    assert_eq!(http.get("http://127.0.0.1:1", 5_000), None);
    assert_eq!(http.get("http://nul\0", 5_000), None);
}

#[test]
fn a_post_leaves_nothing_behind_for_the_next_request() {
    let (url, seen) = server();
    let mut http = HttpClient::new().unwrap();
    let answer = http.post(&format!("{url}/gone"), &["TTL: 120"], b"secret", 5_000);
    assert_eq!(answer, Ok((410, "gone".into())));
    let sent = seen.recv().unwrap();
    assert!(
        sent.starts_with("POST /gone") && sent.contains("TTL: 120") && sent.ends_with("| secret"),
        "{sent}"
    );
    assert!(!sent.contains("Expect"), "{sent}");
    http.get(&url, 5_000).unwrap();
    let next = seen.recv().unwrap();
    assert!(
        next.starts_with("GET / ") && !next.contains("TTL") && next.ends_with("| "),
        "{next}"
    );
}

#[test]
fn a_failed_post_says_why() {
    let mut http = HttpClient::new().unwrap();
    assert!(http.post("http://127.0.0.1:1", &[], b"", 5_000).unwrap_err().len() > 5);
    assert_eq!(http.post("http://nul\0", &[], b"", 5_000), Err("invalid url".into()));
    assert_eq!(
        http.post("http://127.0.0.1:1", &["a\0b"], b"", 5_000),
        Err("invalid header".into())
    );
}
