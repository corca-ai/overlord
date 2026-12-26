//! What only shows on a real connection.
use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::Duration;

use super::http::Daemon;

/// Sends the text as it is to a daemon that answers one request, and reads the answer.
fn exchange(text: &str) -> String {
    let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
    let mut client = TcpStream::connect(server.server_addr().to_ip().unwrap()).unwrap();
    client.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    client.write_all(text.as_bytes()).unwrap();
    let request = server.recv_timeout(Duration::from_secs(5)).unwrap().unwrap();
    Daemon::new().handle(request);
    let mut answer = [0; 512];
    let n = client.read(&mut answer).unwrap();
    String::from_utf8_lossy(&answer[..n]).into_owned()
}

#[test]
fn a_false_length_costs_no_memory() {
    // Left to tiny_http, this length would end the whole process.
    let answer = exchange("POST /api/keys HTTP/1.1\r\nHost: evil\r\nContent-Length: 9000000000000000000\r\n\r\n");
    assert!(answer.starts_with("HTTP/1.1 413 "), "{answer}");
}
