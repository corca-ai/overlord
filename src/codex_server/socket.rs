//! The little of WebSocket that Codex's app server needs: text messages, both ways, over a
//! Unix socket.

use base64::{Engine, engine::general_purpose::STANDARD};
use std::io::{self, Read, Write};
use std::os::unix::net::UnixStream;
use std::time::Duration;

/// A message this long is none that was asked for.
const MAX_MESSAGE: u64 = 4 * 1024 * 1024;
const TEXT: u8 = 1;
const CLOSE: u8 = 8;
const PING: u8 = 9;
const PONG: u8 = 10;

pub(super) struct Socket {
    stream: UnixStream,
}

fn random<const N: usize>() -> io::Result<[u8; N]> {
    let mut bytes = [0; N];
    getrandom::getrandom(&mut bytes).map_err(io::Error::other)?;
    Ok(bytes)
}

impl Socket {
    pub(super) fn be_patient(&self, patience: Duration) -> io::Result<()> {
        self.stream.set_read_timeout(Some(patience))
    }

    pub(super) fn greet(mut stream: UnixStream) -> io::Result<Self> {
        let key = STANDARD.encode(random::<16>()?);
        write!(
            stream,
            "GET / HTTP/1.1\r\nHost: localhost\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\
             Sec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\n\r\n"
        )?;
        let mut head = Vec::new();
        while !head.ends_with(b"\r\n\r\n") {
            let mut byte = [0];
            stream.read_exact(&mut byte)?;
            head.push(byte[0]);
            if head.len() > 8192 {
                return Err(io::Error::other("no end of the greeting"));
            }
        }
        // The other end is this user's own program: its proof of the key adds nothing.
        if !head.starts_with(b"HTTP/1.1 101") {
            return Err(io::Error::other("not a WebSocket"));
        }
        Ok(Self { stream })
    }

    fn send_frame(&mut self, kind: u8, data: &[u8]) -> io::Result<()> {
        let mut frame = vec![0x80 | kind];
        match data.len() {
            n if n < 126 => frame.push(0x80 | n as u8),
            n => {
                let n = u16::try_from(n).map_err(io::Error::other)?;
                frame.push(0x80 | 126);
                frame.extend(n.to_be_bytes());
            }
        }
        let mask = random::<4>()?;
        frame.extend(mask);
        frame.extend(data.iter().zip(mask.iter().cycle()).map(|(byte, m)| byte ^ m));
        self.stream.write_all(&frame)
    }

    pub(super) fn send(&mut self, text: &str) -> io::Result<()> {
        self.send_frame(TEXT, text.as_bytes())
    }

    /// Whether the message ends with it, what kind it is, and its data.
    fn frame(&mut self) -> io::Result<(bool, u8, Vec<u8>)> {
        let mut head = [0; 2];
        self.stream.read_exact(&mut head)?;
        let size = match head[1] {
            126 => {
                let mut n = [0; 2];
                self.stream.read_exact(&mut n)?;
                u64::from(u16::from_be_bytes(n))
            }
            127 => {
                let mut n = [0; 8];
                self.stream.read_exact(&mut n)?;
                u64::from_be_bytes(n)
            }
            n => u64::from(n),
        };
        // A server never masks, which would make a small number a large one here.
        if head[1] > 127 || size > MAX_MESSAGE {
            return Err(io::Error::other("message too large"));
        }
        let mut data = vec![0; size as usize];
        self.stream.read_exact(&mut data)?;
        Ok((head[0] & 0x80 != 0, head[0] & 0x0f, data))
    }

    /// The next text message.
    pub(super) fn receive(&mut self) -> io::Result<Vec<u8>> {
        let mut message = Vec::new();
        loop {
            let (last, kind, data) = self.frame()?;
            match kind {
                CLOSE => return Err(io::Error::other("closed")),
                PING => self.send_frame(PONG, &data)?,
                PONG => {}
                _ => {
                    message.extend(data);
                    if last {
                        return Ok(message);
                    }
                    if message.len() as u64 > MAX_MESSAGE {
                        return Err(io::Error::other("message too large"));
                    }
                }
            }
        }
    }
}
