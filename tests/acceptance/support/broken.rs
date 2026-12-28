//! A service whose answers never reach their end.

use std::io::{Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::thread;

use super::process::LIMIT;

/// The most bytes of an endless answer.
const ENOUGH: usize = 64 << 20;

/// A server on a free port of `127.0.0.1`. It answers `GET /api/long` with a
/// long download, and closes the connection in the middle of each other answer.
pub struct Broken {
    pub url: String,
    heads: Arc<Mutex<Vec<String>>>,
}

impl Broken {
    /// Starts the server. Each answer has the header lines `headers`, and its
    /// body repeats `text`. The server waits for the end `end` of each request
    /// with a body.
    pub fn start(headers: &str, text: &str, end: &str) -> Self {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("a free port");
        let port = listener.local_addr().expect("an address").port();
        let heads: Arc<Mutex<Vec<String>>> = Arc::default();
        let record = Arc::clone(&heads);
        let [headers, text, end] = [headers, text, end].map(str::to_owned);
        thread::spawn(move || {
            for client in listener.incoming().flatten() {
                let (record, headers) = (Arc::clone(&record), headers.clone());
                let (text, end) = (text.clone(), end.clone());
                thread::spawn(move || {
                    let head = serve(client, &headers, &text, &end)?;
                    record.lock().expect("the record").push(head);
                    Some(())
                });
            }
        });
        Self {
            url: format!("http://127.0.0.1:{port}"),
            heads,
        }
    }

    /// The head of each request whose connection ended.
    pub fn ended(&self) -> Vec<String> {
        self.heads.lock().expect("the record").clone()
    }
}

/// Answers one request, and returns its head after the connection ended.
fn serve(mut client: TcpStream, headers: &str, text: &str, end: &str) -> Option<String> {
    client.set_read_timeout(Some(LIMIT)).ok()?;
    client.set_write_timeout(Some(LIMIT)).ok()?;
    let request = read_until(&mut client, "\r\n\r\n")?;
    let (head, body) = request.split_once("\r\n\r\n")?;
    if head.starts_with("POST ") && !body.contains(end) {
        read_until(&mut client, end)?;
    }
    if head.starts_with("GET /api/long ") {
        let start = format!("HTTP/1.1 200 OK\r\ncontent-length: {ENOUGH}\r\n{headers}\r\n");
        let part = text.repeat(1000);
        let mut left = ENOUGH;
        let mut sent = client.write_all(start.as_bytes());
        while sent.is_ok() && left > 0 {
            let size = left.min(part.len());
            sent = client.write_all(&part.as_bytes()[..size]);
            left -= size;
        }
        return Some(head.to_owned());
    }
    let (frame, start) = if head.starts_with("GET /api/chunks ") {
        ("transfer-encoding: chunked", "4000\r\n")
    } else {
        ("content-length: 16384", "")
    };
    let answer = format!("HTTP/1.1 200 OK\r\n{frame}\r\n{headers}\r\n{start}{text}");
    client.write_all(answer.as_bytes()).ok()?;
    // The end of the stream reaches the client after the text, and not before.
    client.shutdown(std::net::Shutdown::Write).ok()?;
    let _ = client.read_to_end(&mut Vec::new());
    Some(head.to_owned())
}

/// Reads until the text `end` arrived.
pub fn read_until(stream: &mut TcpStream, end: &str) -> Option<String> {
    let mut bytes = Vec::new();
    let mut part = [0; 1024];
    loop {
        let count = stream.read(&mut part).ok().filter(|&count| count > 0)?;
        bytes.extend_from_slice(&part[..count]);
        let text = String::from_utf8_lossy(&bytes);
        if text.contains(end) {
            return Some(text.into_owned());
        }
    }
}
