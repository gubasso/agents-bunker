//! A server that keeps the bytes of each connection as they arrive.

use std::io::{self, Read as _, Write as _};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::thread;

type Bytes = Arc<Mutex<Vec<String>>>;

/// Answers a request, whose head it gets.
type Answers = fn(&str, &mut TcpStream) -> io::Result<()>;

/// A server on a free port of `127.0.0.1`. It answers each complete request.
pub struct Raw {
    pub url: String,
    connections: Bytes,
}

impl Raw {
    pub fn start() -> Self {
        Self::start_with(|_, client| {
            client.write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\n\r\nok")
        })
    }

    pub fn start_with(answers: Answers) -> Self {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("a free port");
        let port = listener.local_addr().expect("an address").port();
        let connections = Bytes::default();
        let record = Arc::clone(&connections);
        thread::spawn(move || {
            for (index, client) in listener.incoming().flatten().enumerate() {
                record.lock().expect("the record").push(String::new());
                let record = Arc::clone(&record);
                thread::spawn(move || serve(client, &record, index, answers));
            }
        });
        Self {
            url: format!("http://127.0.0.1:{port}"),
            connections,
        }
    }

    /// The text that arrived on each connection so far.
    pub fn connections(&self) -> Vec<String> {
        self.connections.lock().expect("the record").clone()
    }
}

fn serve(mut client: TcpStream, record: &Bytes, index: usize, answers: Answers) -> io::Result<()> {
    let mut piece = [0; 4096];
    let mut answered = 0;
    loop {
        let count = client.read(&mut piece)?;
        if count == 0 {
            return Ok(());
        }
        let complete = {
            let mut record = record.lock().expect("the record");
            record[index].push_str(&String::from_utf8_lossy(&piece[..count]));
            requests(&record[index]).0
        };
        for (head, _) in complete.iter().skip(answered) {
            answers(head, &mut client)?;
        }
        answered = complete.len();
    }
}

/// Reads one whole answer, which has the same form as a request with a body.
#[track_caller]
pub fn answer(stream: &mut TcpStream) -> (String, String) {
    let mut bytes = Vec::new();
    let mut piece = [0; 4096];
    loop {
        let count = stream.read(&mut piece).expect("an answer in time");
        let text = String::from_utf8_lossy(&bytes).into_owned();
        assert_ne!(count, 0, "the connection ended in the answer: {text}");
        bytes.extend_from_slice(&piece[..count]);
        let text = String::from_utf8_lossy(&bytes);
        let (mut complete, rest) = requests(&text);
        if let Some(answer) = complete.pop() {
            assert!(complete.is_empty() && rest.is_empty(), "more came: {text}");
            return answer;
        }
    }
}

/// The head and the body of each complete request, and the text after the last one.
pub fn requests(text: &str) -> (Vec<(String, String)>, &str) {
    let (mut complete, mut rest) = (Vec::new(), text);
    while let Some((head, body, after)) = request(rest) {
        complete.push((head.to_owned(), body));
        rest = after;
    }
    (complete, rest)
}

fn request(text: &str) -> Option<(&str, String, &str)> {
    let (head, mut rest) = text.split_once("\r\n\r\n")?;
    let value = |name: &str| {
        head.lines().find_map(|line| {
            let (key, value) = line.split_once(':')?;
            key.eq_ignore_ascii_case(name).then(|| value.trim())
        })
    };
    if value("transfer-encoding").is_none() {
        let length = value("content-length").map_or(Some(0), |length| length.parse().ok())?;
        return Some((head, rest.get(..length)?.to_owned(), &rest[length..]));
    }
    let mut body = String::new();
    loop {
        let (line, after) = rest.split_once("\r\n")?;
        let size = usize::from_str_radix(line.split(';').next()?.trim(), 16).ok()?;
        if size == 0 {
            // Each trailer field has a line, and an empty line ends the request.
            let end = format!("\r\n{after}").find("\r\n\r\n")? + 2;
            return Some((head, body, &after[end..]));
        }
        body.push_str(after.get(..size)?);
        rest = after.get(size + 2..)?;
    }
}
