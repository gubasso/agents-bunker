//! HTTP: a small client, and a server that records each request and answers by
//! a function of the test.

use std::convert::Infallible;
use std::future::poll_fn;
use std::io::{Read as _, Write as _};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::pin::{Pin, pin};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::thread;

use hyper::body::{Body, Bytes, Frame, Incoming};
use hyper::header::{HeaderMap, HeaderName, HeaderValue};
use hyper::service::service_fn;
use hyper::{Request, Response, StatusCode};
use hyper_util::rt::TokioIo;
use serde_json::Value;
use tokio::runtime::Builder;

use super::process::LIMIT;

/// A body that is whole in memory.
struct Whole(Option<Bytes>);

impl Body for Whole {
    type Data = Bytes;
    type Error = Infallible;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        _: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, Infallible>>> {
        Poll::Ready(
            self.0
                .take()
                .filter(|bytes| !bytes.is_empty())
                .map(|bytes| Ok(Frame::data(bytes))),
        )
    }
}

/// Reads a body to its end, or to the first frame after `limit` bytes.
async fn collect(body: Incoming, limit: usize) -> hyper::Result<Vec<u8>> {
    let mut body = pin!(body);
    let mut bytes = Vec::new();
    while let Some(frame) = poll_fn(|context| body.as_mut().poll_frame(context)).await {
        if let Ok(data) = frame?.into_data() {
            bytes.extend_from_slice(&data);
        }
        if bytes.len() > limit {
            break;
        }
    }
    Ok(bytes)
}

fn header_map(headers: &[(&str, &str)]) -> HeaderMap {
    headers
        .iter()
        .map(|(name, value)| {
            let name = HeaderName::from_bytes(name.as_bytes()).expect("a header name");
            (name, HeaderValue::from_str(value).expect("a header value"))
        })
        .collect()
}

fn header_text(headers: &HeaderMap, name: &str) -> String {
    headers.get(name).map_or_else(String::new, |value| {
        String::from_utf8_lossy(value.as_bytes()).into_owned()
    })
}

/// The answer to a request of a test.
#[derive(Debug)]
pub struct Reply {
    pub status: u16,
    headers: HeaderMap,
    pub body: Vec<u8>,
}

impl Reply {
    pub fn header(&self, name: &str) -> String {
        header_text(&self.headers, name)
    }

    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }

    #[track_caller]
    pub fn json(&self) -> Value {
        serde_json::from_slice(&self.body)
            .unwrap_or_else(|why| panic!("no JSON: {why}: {}", self.text()))
    }

    /// Requires a status.
    #[track_caller]
    pub fn is(self, status: u16) -> Self {
        assert_eq!(self.status, status, "the status is wrong: {}", self.text());
        self
    }

    /// Requires each text in the body or a header, without regard to case.
    #[track_caller]
    pub fn says(self, texts: &[&str]) -> Self {
        let all = format!("{:?}\n{}", self.headers, self.text()).to_lowercase();
        for text in texts {
            assert!(
                all.contains(&text.to_lowercase()),
                "the answer does not say {text:?}: {all}"
            );
        }
        self
    }
}

/// The local addresses of the gateway. A service file picks one of them.
pub const GATEWAY: [Ipv4Addr; 2] = [Ipv4Addr::new(127, 0, 0, 2), Ipv4Addr::new(127, 0, 0, 3)];

/// Opens a connection to the port of a service, on the address where the gateway
/// listens. `gateway::one_local_port_per_service` proves which one that is.
pub fn connect(port: u16) -> std::io::Result<TcpStream> {
    TcpStream::connect(&GATEWAY.map(|address| SocketAddr::from((address, port)))[..])
}

/// The error of a request that got no whole answer before the limit.
pub const LATE: &str = "no answer in time";

/// Sends one request to the gateway, and returns the whole answer or the error of
/// the connection. The path goes out as it is.
pub fn try_send(
    method: &str,
    port: u16,
    path: &str,
    headers: &[(&str, &str)],
    body: impl Into<Bytes>,
) -> Result<Reply, String> {
    let mut request = Request::builder()
        .method(method)
        .uri(path)
        .body(Whole(Some(body.into())))
        .expect("a request");
    *request.headers_mut() = header_map(headers);
    let stream = connect(port).map_err(|why| why.to_string())?;
    let host = stream.peer_addr().expect("an address").to_string();
    let host = HeaderValue::from_str(&host).expect("a host");
    request.headers_mut().entry("host").or_insert(host);
    stream.set_nonblocking(true).expect("a connection");
    let runtime = Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("a runtime");
    runtime.block_on(async {
        let work = async {
            let stream = tokio::net::TcpStream::from_std(stream).expect("a connection");
            let (mut sender, connection) =
                hyper::client::conn::http1::handshake(TokioIo::new(stream))
                    .await
                    .map_err(|why| why.to_string())?;
            tokio::spawn(connection);
            let answer = sender
                .send_request(request)
                .await
                .map_err(|why| why.to_string())?;
            let (parts, body) = answer.into_parts();
            let body = collect(body, usize::MAX)
                .await
                .map_err(|why| why.to_string())?;
            Ok(Reply {
                status: parts.status.as_u16(),
                headers: parts.headers,
                body,
            })
        };
        tokio::time::timeout(LIMIT * 2, work)
            .await
            .map_err(|_| LATE.to_owned())?
    })
}

/// Sends the bytes of a request to the gateway as they are, and returns the status
/// of the answer, or nothing when the connection ends with no answer.
#[track_caller]
pub fn send_bytes(port: u16, request: &[u8]) -> Option<u16> {
    let mut stream = connect(port).expect("a connection");
    stream.set_read_timeout(Some(LIMIT)).expect("a limit");
    // The server can close the connection before it read the whole request.
    let _ = stream.write_all(request);
    let mut answer = Vec::new();
    let mut piece = [0; 1024];
    while !answer.windows(4).any(|end| end == b"\r\n\r\n") {
        match stream.read(&mut piece) {
            Ok(0) => return None,
            Ok(count) => answer.extend_from_slice(&piece[..count]),
            Err(why) if why.kind() == std::io::ErrorKind::ConnectionReset => return None,
            Err(why) => panic!("{LATE}: {why}: {}", String::from_utf8_lossy(request)),
        }
    }
    let text = String::from_utf8_lossy(&answer);
    let status = text.split(' ').nth(1).and_then(|code| code.parse().ok());
    Some(status.unwrap_or_else(|| panic!("no status: {text}")))
}

/// Sends the bytes to the gateway as they are, and returns all that comes back
/// until the gateway closes the connection. The client itself does not close it.
#[track_caller]
pub fn until_closed(port: u16, request: &[u8]) -> String {
    let mut stream = connect(port).expect("a connection");
    stream.set_read_timeout(Some(LIMIT)).expect("a limit");
    let _ = stream.write_all(request);
    let mut answer = Vec::new();
    let end = stream.read_to_end(&mut answer);
    let answer = String::from_utf8_lossy(&answer).into_owned();
    if let Err(why) = end {
        let reset = why.kind() == std::io::ErrorKind::ConnectionReset;
        assert!(reset, "the connection stays open: {why}: {answer}");
    }
    answer
}

/// Sends one request that must get an answer.
#[track_caller]
pub fn send(
    method: &str,
    port: u16,
    path: &str,
    headers: &[(&str, &str)],
    body: impl Into<Bytes>,
) -> Reply {
    try_send(method, port, path, headers, body)
        .unwrap_or_else(|why| panic!("{method} {path} on port {port}: {why}"))
}

/// Sends a `GET` with no header.
#[track_caller]
pub fn get(port: u16, path: &str) -> Reply {
    send("GET", port, path, &[], "")
}

/// Sends a JSON body.
#[track_caller]
pub fn send_json(method: &str, port: u16, path: &str, body: &Value) -> Reply {
    send(
        method,
        port,
        path,
        &[("content-type", "application/json")],
        body.to_string(),
    )
}

/// A request that a fake server received.
#[derive(Clone, Debug)]
pub struct Seen {
    pub method: String,
    pub path: String,
    pub query: String,
    pub headers: HeaderMap,
    pub body: Vec<u8>,
}

impl Seen {
    pub fn header(&self, name: &str) -> String {
        header_text(&self.headers, name)
    }

    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }

    /// The method and the path, for a comparison.
    pub fn line(&self) -> String {
        format!("{} {}", self.method, self.path)
    }
}

/// The answer of a fake server.
pub enum Answer {
    Send(u16, Vec<(String, String)>, Vec<u8>),
    /// Closes the connection with no answer.
    HangUp,
}

impl Answer {
    pub fn json(status: u16, value: &Value) -> Self {
        let kind = ("content-type".to_owned(), "application/json".to_owned());
        Self::Send(status, vec![kind], value.to_string().into_bytes())
    }

    pub fn text(status: u16, text: &str) -> Self {
        Self::Send(status, Vec::new(), text.as_bytes().to_vec())
    }

    pub fn with(self, name: &str, value: &str) -> Self {
        match self {
            Self::Send(status, mut headers, body) => {
                headers.push((name.to_owned(), value.to_owned()));
                Self::Send(status, headers, body)
            }
            Self::HangUp => Self::HangUp,
        }
    }
}

/// A server on a free port of `127.0.0.1`. It ends with the test.
#[derive(Clone)]
pub struct Server {
    pub port: u16,
    pub url: String,
    seen: Arc<Mutex<Vec<Seen>>>,
}

impl Server {
    pub fn start(answer: impl Fn(&Seen) -> Answer + Send + Sync + 'static) -> Self {
        Self::start_with_limit(usize::MAX, answer)
    }

    /// Starts a server that hands over a body when it holds more than `limit`
    /// bytes, before the rest arrived.
    pub fn start_with_limit(
        limit: usize,
        answer: impl Fn(&Seen) -> Answer + Send + Sync + 'static,
    ) -> Self {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("a free port");
        listener.set_nonblocking(true).expect("a listener");
        let port = listener.local_addr().expect("an address").port();
        let seen: Arc<Mutex<Vec<Seen>>> = Arc::default();
        let (record, answer) = (Arc::clone(&seen), Arc::new(answer));
        thread::spawn(move || {
            let runtime = Builder::new_multi_thread()
                .worker_threads(2)
                .enable_all()
                .build()
                .expect("a runtime");
            runtime.block_on(async move {
                let listener = tokio::net::TcpListener::from_std(listener).expect("a listener");
                while let Ok((stream, _)) = listener.accept().await {
                    let (record, answer) = (Arc::clone(&record), Arc::clone(&answer));
                    let service = service_fn(move |request: Request<Incoming>| {
                        let (record, answer) = (Arc::clone(&record), Arc::clone(&answer));
                        async move {
                            let (parts, body) = request.into_parts();
                            let body = collect(body, limit).await.map_err(std::io::Error::other)?;
                            let seen = Seen {
                                method: parts.method.to_string(),
                                path: parts.uri.path().to_owned(),
                                query: parts.uri.query().unwrap_or_default().to_owned(),
                                headers: parts.headers,
                                body,
                            };
                            record.lock().expect("the record").push(seen.clone());
                            // An answer can run a program, such as git.
                            let answer = tokio::task::spawn_blocking(move || answer(&seen)).await;
                            respond(answer.map_err(std::io::Error::other)?)
                        }
                    });
                    tokio::spawn(
                        hyper::server::conn::http1::Builder::new()
                            .serve_connection(TokioIo::new(stream), service),
                    );
                }
            });
        });
        Self {
            port,
            url: format!("http://127.0.0.1:{port}"),
            seen,
        }
    }

    /// The requests so far.
    pub fn seen(&self) -> Vec<Seen> {
        self.seen.lock().expect("the record").clone()
    }

    /// The method and the path of each request so far.
    pub fn lines(&self) -> Vec<String> {
        self.seen().iter().map(Seen::line).collect()
    }

    pub fn forget(&self) {
        self.seen.lock().expect("the record").clear();
    }
}

fn respond(answer: Answer) -> std::io::Result<Response<Whole>> {
    match answer {
        Answer::Send(status, headers, body) => {
            let mut response = Response::new(Whole(Some(body.into())));
            *response.status_mut() = StatusCode::from_u16(status).expect("a status");
            for (name, value) in headers {
                let name = HeaderName::from_bytes(name.as_bytes()).expect("a header name");
                response
                    .headers_mut()
                    .append(name, HeaderValue::from_str(&value).expect("a header value"));
            }
            Ok(response)
        }
        Answer::HangUp => Err(std::io::Error::other("the server hangs up")),
    }
}
