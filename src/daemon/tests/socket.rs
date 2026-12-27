//! What only shows on a real connection.
use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::Duration;

use super::super::doorbell::Doorbell;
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

/// After their answer the connections stay open, as a browser's do. One ends, which frees one
/// thread, and several come at that very moment.
fn come_and_go(rounds: usize) {
    let server = std::sync::Arc::new(tiny_http::Server::http("127.0.0.1:0").unwrap());
    let address = server.server_addr().to_ip().unwrap();
    let bell = Doorbell::hang(address);
    std::thread::spawn(move || {
        while let Ok(request) = server.recv() {
            bell.ring();
            let _ = request.respond(tiny_http::Response::from_string("here"));
        }
    });
    let mut open: Vec<TcpStream> = Vec::new();
    for _ in 0..rounds {
        open.pop();
        let mut burst: Vec<_> = (0..4).map(|_| TcpStream::connect(address).unwrap()).collect();
        for client in &mut burst {
            client.write_all(b"GET / HTTP/1.1\r\nHost: x\r\n\r\n").unwrap();
        }
        for client in &mut burst {
            client.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            assert!(client.read(&mut [0; 512]).unwrap() > 0);
        }
        open.append(&mut burst);
    }
}

/// Without the doorbell about every sixth round of this leaves somebody waiting. More of them
/// would use up the ports of the machine.
#[test]
fn a_connection_does_not_wait_for_another_one_to_end() {
    (0..3).for_each(|_| come_and_go(60));
}
