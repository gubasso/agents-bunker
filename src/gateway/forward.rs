//! The way of a request to its service, and of the answer back.

use std::time::Duration;
use std::{io, iter};

use http_body_util::{Either, Full};
use hyper::body::{Bytes, Incoming};
use hyper::client::conn::http1;
use hyper::header::{self, HeaderMap, HeaderName, HeaderValue};
use hyper::http::request::Parts;
use hyper::{Request, Response, StatusCode, Uri, Version};
use hyper_util::rt::TokioIo;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpStream;
use tokio::time::timeout;

use super::service::Served;
use crate::adapters::secret::of_any_file;
use crate::domain::decision::refusal;
use crate::domain::key::printable;
use crate::domain::request_path::CanonicalPath;

/// The longest wait for the connection to a service.
const CONNECT: Duration = Duration::from_secs(10);

/// Why no web page gets an answer of a service, and what works instead.
const PAGE: &str = "the gateway takes no request of a web page, so let a program on the host or in \
    the session send it, such as the server of the page";

/// The place of the token in the form of a credential.
const TOKEN: &str = "{token}";

/// An answer of the gateway itself: its status and its reason.
type Own = (StatusCode, String);

/// The body of an answer: a text of the gateway, or what the service sends.
pub type Answer = Either<Full<Bytes>, Incoming>;

/// Answers one request.
pub async fn answer(service: &Served, request: Request<Incoming>) -> Response<Answer> {
    let (status, why) = match pass(service, request).await {
        Ok(answer) => return answer,
        Err(own) => own,
    };
    let text = printable(&format!("agents-bunker: {why}")) + "\n";
    let mut answer = Response::new(Either::Left(text.into()));
    *answer.status_mut() = status;
    let kind = HeaderValue::from_static("text/plain; charset=utf-8");
    answer.headers_mut().insert(header::CONTENT_TYPE, kind);
    answer
}

/// Decides a request, and sends it to the service with the credential.
/// SATISFIES gateway:credential-is-added-on-the-host
/// SATISFIES answers:answer-carries-no-login
async fn pass(service: &Served, request: Request<Incoming>) -> Result<Response<Answer>, Own> {
    let (mut parts, body) = request.into_parts();
    let name = &service.name;
    parts.uri = decide(service, &mut parts).map_err(|why| {
        let why = format!("the gateway refused this request, not {name}: {why}");
        (StatusCode::FORBIDDEN, why)
    })?;

    remove_hop_by_hop(&mut parts.headers);
    for name in ["authorization", "proxy-authorization", "cookie", "cookie2"] {
        parts.headers.remove(name);
    }
    for name in &service.remove {
        parts.headers.remove(name);
    }
    parts.headers.insert(header::HOST, service.host.clone());
    let credential = credential(service).await.ok_or_else(|| {
        let next =
            format!("name a file that only the user can read, under `services.{name}.token`");
        let why = format!("the service {name} has no token yet: {next}");
        (StatusCode::SERVICE_UNAVAILABLE, why)
    })?;
    parts.headers.insert(&service.header, credential.0);

    let answer = send(service, Request::from_parts(parts, body)).await;
    let mut answer = answer.map_err(|error| {
        let tls = service.tls.as_ref();
        let why = tls.and_then(|tls| tls.distrust(name, &error));
        let why = why.unwrap_or_else(|| format!("the service {name} did not answer"));
        (StatusCode::BAD_GATEWAY, why)
    })?;
    remove_hop_by_hop(answer.headers_mut());
    // A cookie of a login and a renewed token work without the gateway, so past each rule.
    for name in ["transfer-encoding", "set-cookie", "set-cookie2"] {
        answer.headers_mut().remove(name);
    }
    for name in service.remove.iter().chain([&service.header]) {
        answer.headers_mut().remove(name);
    }
    Ok(answer.map(Either::Right))
}

/// The address of a request at the service, or why the gateway refuses it.
fn decide(service: &Served, parts: &mut Parts) -> Result<Uri, String> {
    // A service can read `_` as `-`.
    let names = parts.headers.keys().cloned();
    let names: Vec<_> = names.filter(|name| name.as_str().contains('_')).collect();
    for name in names {
        parts.headers.remove(name);
    }
    if let Some(why) = two_readings(parts) {
        return Err(why.to_owned());
    }
    let path = CanonicalPath::new(parts.uri.path())?;
    if let Some(why) = refusal(&service.rules, parts.method.as_str(), &path.matched) {
        return Err(why);
    }
    let start = service.url.path().trim_end_matches('/');
    let mut target = format!("{start}{}", path.sent);
    if let Some(query) = parts.uri.query() {
        target.extend(["?", query]);
    }
    target
        .parse()
        .map_err(|_| "its address is too long".to_owned())
}

/// Why two servers can read the head of a request in two ways.
/// SATISFIES gateway:ambiguous-request-is-refused
fn two_readings(parts: &Parts) -> Option<&'static str> {
    let every = |name: &str| parts.headers.get_all(name).iter();
    let known = |value: &HeaderValue| {
        let value = value.as_bytes().to_ascii_lowercase();
        let mut names = value.split(|&sign| sign == b',').map(<[u8]>::trim_ascii);
        names.all(|name| [&b""[..], b"close", b"keep-alive", b"te"].contains(&name))
    };
    let is_local = |host: &HeaderValue| {
        let name = host.as_bytes().split(|&sign| sign == b':').next();
        [Some(&b"127.0.0.2"[..]), Some(b"127.0.0.3")].contains(&name)
    };
    let is_old = parts.version != Version::HTTP_11;
    let is_path = parts.uri.authority().is_none() && parts.uri.path().starts_with('/');
    // SATISFIES gateway:unknown-host-is-refused
    let is_here = every("host").all(is_local);
    // Only a browser sends these two on its own.
    let is_page = every("origin").chain(every("sec-fetch-site")).count() > 0;
    let is_known = every("connection").all(known);
    let is_chunked = every("transfer-encoding").all(|it| it == "chunked");
    let several = |name| every(name).count() > 1;
    let second = [
        "x-http-method-override",
        "x-http-method",
        "x-method-override",
    ];
    let has_second = second.iter().any(|name| parts.headers.contains_key(*name));
    let has_types = several("content-type") || every("content-type").any(has_two);
    let wrong = [
        (is_old, "it is in HTTP/1.0, and not in HTTP/1.1"),
        (!is_path, "its target is not a path"),
        (every("host").count() != 1, "it needs one `Host`"),
        (!is_here, "its `Host` is not the address of the gateway"),
        (is_page, PAGE),
        (every("upgrade").count() > 0, "it asks for an upgrade"),
        (!is_known, "its `Connection` names another header"),
        (
            !is_chunked || several("transfer-encoding"),
            "its transfer coding is not `chunked`",
        ),
        (has_second, "a header of it names a second method"),
        (has_types, "it has two content types"),
    ];
    wrong
        .iter()
        .find(|(is_wrong, _)| *is_wrong)
        .map(|(_, why)| *why)
}

/// Tells whether a comma of a content type can stand outside of quotes.
fn has_two(value: &HeaderValue) -> bool {
    let value = value.as_bytes();
    let parts: Vec<_> = value.split(|&sign| sign == b'"').collect();
    let is_open = value.contains(&b'\\') || parts.len().is_multiple_of(2);
    let mut outside = parts.iter().step_by(2);
    value.contains(&b',') && (is_open || outside.any(|part| part.contains(&b',')))
}

/// Removes what belongs only to one connection. The coding stays, because
/// without it hyper sends no body with a GET.
fn remove_hop_by_hop(headers: &mut HeaderMap) {
    let values = headers.get_all(header::CONNECTION).iter();
    let names = values.flat_map(|value| value.as_bytes().split(|&sign| sign == b','));
    let names = names.filter_map(|name| HeaderName::from_bytes(name.trim_ascii()).ok());
    let names: Vec<_> = names
        .filter(|name| name != header::TRANSFER_ENCODING)
        .collect();
    for name in names {
        headers.remove(name);
    }
    for name in [
        "connection",
        "keep-alive",
        "proxy-connection",
        "te",
        "trailer",
        "upgrade",
    ] {
        headers.remove(name);
    }
}

/// A credential in the form of its header. It has no `Debug` and no `Display`.
struct Credential(HeaderValue);

/// The credential of the service, which each request reads again.
/// SATISFIES gateway:new-credential-needs-no-restart
async fn credential(service: &Served) -> Option<Credential> {
    let file = service.secret.clone()?;
    let read = tokio::task::spawn_blocking(move || of_any_file(&file).ok());
    let token = read.await.ok()??.into_string().ok()?;
    let made = match service.form.split_once("{basic:") {
        Some((start, rest)) => {
            let (user, end) = rest.split_once('}')?;
            let pair = base64(format!("{user}:{token}").as_bytes());
            format!("{start}{pair}{end}")
        }
        None => service.form.replace(TOKEN, &token),
    };
    let mut value = HeaderValue::from_str(&made).ok()?;
    value.set_sensitive(true);
    Some(Credential(value))
}

/// The base64 form of a text.
fn base64(text: &[u8]) -> String {
    const SIGNS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut made = String::new();
    for three in text.chunks(3) {
        let byte = |index| u32::from(three.get(index).copied().unwrap_or_default());
        let bits = byte(0) << 16 | byte(1) << 8 | byte(2);
        for index in 0..=three.len() {
            made.push(char::from(SIGNS[(bits >> (18 - 6 * index) & 63) as usize]));
        }
        made.extend(iter::repeat_n('=', 3 - three.len()));
    }
    made
}

/// A connection to a service, with TLS or without.
trait Stream: AsyncRead + AsyncWrite + Send + Unpin {}
impl<T: AsyncRead + AsyncWrite + Send + Unpin> Stream for T {}

/// Sends one request over a connection of its own, so what a broken one leaves
/// there reaches no other request.
/// SATISFIES gateway:service-that-is-down-gives-502
async fn send(service: &Served, request: Request<Incoming>) -> io::Result<Response<Incoming>> {
    let host = service.url.host().unwrap_or_default();
    let usual = if service.tls.is_some() { 443 } else { 80 };
    let port = service.url.port_u16().unwrap_or(usual);
    let connect = async {
        let stream = TcpStream::connect(format!("{host}:{port}")).await?;
        Ok::<Box<dyn Stream>, io::Error>(match &service.tls {
            Some(tls) => Box::new(tls.connect(host, stream).await?),
            None => Box::new(stream),
        })
    };
    let stream = timeout(CONNECT, connect).await??;
    let opened = http1::handshake(TokioIo::new(stream)).await;
    let (mut sender, connection) = opened.map_err(io::Error::other)?;
    // It ends when the answer is sent, or when nobody reads it any more.
    tokio::spawn(connection);
    let answer = sender.send_request(request).await;
    let answer = answer.map_err(io::Error::other)?;
    // Nobody asked for another protocol.
    if answer.status() == StatusCode::SWITCHING_PROTOCOLS {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(answer)
}

#[cfg(test)]
mod tests {
    use std::fmt::Debug;
    use std::fs;
    use std::os::unix::fs::PermissionsExt as _;
    use std::path::Path;
    use std::sync::{Arc, Mutex};

    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
    use tokio::net::TcpListener;
    use tokio::runtime::Builder;

    use super::*;
    use crate::domain::decision::{Pattern, Permission, Rule};

    /// The heads and the bodies that a stand-in server got, and its address.
    struct Server(Arc<Mutex<Vec<String>>>, u16);

    impl Server {
        /// Each request to it ends with an empty line, or with the last chunk.
        async fn start(answer: &'static str) -> Self {
            let listener = TcpListener::bind("127.0.0.1:0").await.expect("a port");
            let address = listener.local_addr().expect("an address");
            let seen: Arc<Mutex<Vec<String>>> = Arc::default();
            let into = Arc::clone(&seen);
            tokio::spawn(async move {
                loop {
                    let (mut stream, _) = listener.accept().await.expect("a connection");
                    let mut text = String::new();
                    let is_whole = |text: &str| {
                        let is_chunked = text.contains("transfer-encoding");
                        text.ends_with(if is_chunked {
                            "\r\n0\r\n\r\n"
                        } else {
                            "\r\n\r\n"
                        })
                    };
                    while !is_whole(&text) {
                        let mut part = [0; 4096];
                        let length = stream.read(&mut part).await.expect("bytes");
                        assert!(length > 0, "an early end: {text}");
                        text.push_str(str::from_utf8(&part[..length]).expect("text"));
                    }
                    into.lock().expect("the list").push(text);
                    stream
                        .write_all(answer.as_bytes())
                        .await
                        .expect("an answer");
                }
            });
            Self(seen, address.port())
        }

        fn seen(&self) -> Vec<String> {
            std::mem::take(&mut self.0.lock().expect("the list"))
        }
    }

    const DONE: &str = "HTTP/1.1 200 OK\r\ncontent-length: 4\r\nkeep-alive: a\r\n\r\ndone";

    fn served(port: u16, secret: &Path) -> Served {
        let rule = |path: &str, refusal: Option<&str>| Rule {
            methods: vec!["*".to_owned()],
            path: Pattern::new(path).expect("a pattern"),
            reason: refusal.unwrap_or_default().to_owned(),
            permission: refusal.is_none().then(|| Permission {
                setting: String::new(),
                list: String::new(),
                listed_only: false,
                default: true,
                user: None,
                projects: Vec::new(),
            }),
        };
        Served {
            name: "demo".to_owned(),
            local: "127.0.0.2:0".parse().expect("an address"),
            url: format!("http://127.0.0.1:{port}/start/")
                .parse()
                .expect("an address"),
            tls: None,
            host: format!("127.0.0.1:{port}").parse().expect("a value"),
            header: header::AUTHORIZATION,
            form: "Bearer {token}".to_owned(),
            remove: vec![HeaderName::from_static("x-demo-key")],
            secret: Some(secret.to_owned()),
            rules: vec![
                rule("/api/**", None),
                rule("/api/tokens/**", Some("a token\u{1b}[31m\n is the user's")),
            ],
        }
    }

    /// A folder with a token that only the user can read.
    fn token() -> (tempfile::TempDir, std::path::PathBuf) {
        let folder = tempfile::tempdir().expect("a folder");
        let file = folder.path().join("token");
        fs::write(&file, "made-up\n").expect("a file");
        fs::set_permissions(&file, fs::Permissions::from_mode(0o600)).expect("a mode");
        (folder, file)
    }

    /// Runs one trial of the gateway.
    fn run(trial: impl Future<Output = ()>) {
        let runtime = Builder::new_current_thread().enable_all().build();
        let trial = async { timeout(Duration::from_secs(20), trial).await };
        let end = runtime.expect("a runtime").block_on(trial);
        end.expect("an end in time");
    }

    /// Sends the raw bytes to a gateway, and reads until it closes the connection.
    async fn exchange(service: Served, raw: &str) -> String {
        let listener = TcpListener::bind(service.local).await.expect("a port");
        let address = listener.local_addr().expect("an address");
        let gateway = tokio::spawn(crate::gateway::serve(
            listener,
            service,
            Duration::from_millis(200),
        ));
        let mut stream = TcpStream::connect(address).await.expect("a connection");
        stream.write_all(raw.as_bytes()).await.expect("a request");
        let mut answer = String::new();
        stream.read_to_string(&mut answer).await.expect("an answer");
        gateway.abort();
        answer
    }

    #[test]
    fn a_long_query_passes_with_the_longest_path() {
        run(async {
            let server = Server::start(DONE).await;
            let (_folder, token) = token();
            let path = format!("/api/{}", "a".repeat(4091));
            for (target, expected) in [
                (format!("{path}?{}", "b".repeat(9000)), "200"),
                (format!("{path}a"), "403"),
            ] {
                let raw = format!("GET {target} HTTP/1.1\r\nHost: 127.0.0.2\r\n\r\n");
                let answer = exchange(served(server.1, &token), &raw).await;
                assert_eq!(answer.get(9..12), Some(expected), "{answer}");
            }
            assert_eq!(server.seen().len(), 1);
        });
    }

    /// VERIFIES answers:answer-carries-no-login
    #[test]
    fn no_renewed_token_reaches_the_client() {
        const ANSWER: &str = "HTTP/1.1 200 OK\r\nauthorization: Bearer new-1\r\n\
            X-Demo-Key: new-2\r\nx-demo-key: new-3\r\nAuthentication-Info: kept\r\n\
            Trailer: Authorization, X-Demo-Key\r\nTransfer-Encoding: chunked\r\n\r\n\
            4\r\ndone\r\n0\r\nAuthorization: Bearer new-4\r\nX-Demo-Key: new-5\r\n\r\n";
        run(async {
            let server = Server::start(ANSWER).await;
            let (_folder, token) = token();
            let raw = "GET /api/a HTTP/1.1\r\nHost: 127.0.0.2\r\nTE: trailers\r\n\
                Connection: TE\r\n\r\n";
            let answer = exchange(served(server.1, &token), raw).await.to_lowercase();
            assert!(answer.starts_with("http/1.1 200 "), "{answer}");
            assert!(answer.contains("authentication-info: kept"), "{answer}");
            assert!(!answer.contains("new-"), "{answer}");
        });
    }

    /// The cookie of the client goes, and the one of the credential takes its place.
    /// VERIFIES gateway:credential-is-added-on-the-host
    #[test]
    fn a_credential_can_be_a_cookie() {
        run(async {
            let server = Server::start(DONE).await;
            let (_folder, token) = token();
            let mut service = served(server.1, &token);
            service.header = header::COOKIE;
            service.form = format!("session={TOKEN}");
            let raw = "GET /api/a HTTP/1.1\r\nHost: 127.0.0.2\r\nCookie: own=1\r\n\r\n";
            let answer = exchange(service, raw).await;
            assert_eq!(answer.get(9..12), Some("200"), "{answer}");
            let seen = server.seen().concat();
            assert!(seen.contains("cookie: session=made-up\r\n"), "{seen}");
            assert!(!seen.contains("own=1"), "{seen}");
        });
    }

    /// VERIFIES answers:answer-carries-no-login
    #[test]
    fn no_cookie_reaches_the_client() {
        const ANSWER: &str = "HTTP/1.1 103 Early Hints\r\nSet-Cookie: early=1\r\n\r\n\
            HTTP/1.1 200 OK\r\nSet-Cookie: a=1\r\nset-cookie: b=2\r\nSet-Cookie2: c=3\r\n\
            Trailer: Set-Cookie, X-Sum\r\nX-Kept: yes\r\nTransfer-Encoding: chunked\r\n\r\n\
            4\r\ndone\r\n0\r\nSet-Cookie: late=1\r\nX-Sum: 1\r\n\r\n";
        run(async {
            let server = Server::start(ANSWER).await;
            let (_folder, token) = token();
            let raw = "GET /api/a HTTP/1.1\r\nHost: 127.0.0.2\r\nTE: trailers\r\n\
                Connection: TE\r\nCookie: d=4\r\nCookie2: e=5\r\n\r\n";
            let answer = exchange(served(server.1, &token), raw).await.to_lowercase();
            assert!(answer.starts_with("http/1.1 200 "), "{answer}");
            assert!(
                answer.contains("x-kept: yes") && answer.contains("done"),
                "{answer}"
            );
            assert!(!answer.contains("cookie"), "{answer}");
            let seen = server.seen().concat().to_lowercase();
            assert!(!seen.contains("cookie"), "{seen}");
        });
    }

    /// VERIFIES gateway:ambiguous-request-is-refused
    /// VERIFIES gateway:unknown-host-is-refused
    /// VERIFIES gateway:unmatched-request-is-refused
    /// VERIFIES gateway:refusal-wins
    #[test]
    #[expect(clippy::too_many_lines, reason = "the table holds each reading")]
    fn a_request_with_two_readings_goes_nowhere() {
        const OWN: &str = "Host: 127.0.0.2\r\n";
        run(async {
            let server = Server::start(DONE).await;
            let (_folder, token) = token();
            for (line, headers, expected) in [
                ("GET /api/a HTTP/1.1", OWN, "200"),
                ("GET /api/a HTTP/1.1", "Host: 127.0.0.2:20001\r\n", "200"),
                ("GET /api/a HTTP/1.1", "Host: 127.0.0.3:1\r\n", "200"),
                ("GET /api/a HTTP/1.1", "Host: evil.example\r\n", "403"),
                ("GET /api/a HTTP/1.1", "Host: 127.0.0.1\r\n", "403"),
                (
                    "GET /api/a HTTP/1.1",
                    "Host: 127.0.0.2.evil.example\r\n",
                    "403",
                ),
                ("GET /api/a HTTP/1.1", "Host:\r\n", "403"),
                ("GET /api/a HTTP/1.1", "", "403"),
                ("GET /api/a HTTP/1.1", &OWN.repeat(2), "403"),
                ("GET /api/a HTTP/1.0", OWN, "403"),
                ("GET http://127.0.0.2/api/a HTTP/1.1", OWN, "403"),
                ("OPTIONS * HTTP/1.1", OWN, "403"),
                ("CONNECT 127.0.0.2:1 HTTP/1.1", OWN, "403"),
                ("CONNECT /api/a HTTP/1.1", OWN, "403"),
                ("TRACE /api/a HTTP/1.1", OWN, "403"),
                ("delete /api/a HTTP/1.1", OWN, "403"),
                ("PuT /api/a HTTP/1.1", OWN, "403"),
                ("GET /api/a;b HTTP/1.1", OWN, "403"),
                ("GET /api/a%3bb HTTP/1.1", OWN, "200"),
                (
                    "GET /api/a HTTP/1.1",
                    &format!("{OWN}Upgrade: foo\r\n"),
                    "403",
                ),
                (
                    "GET /api/a HTTP/1.1",
                    &format!("{OWN}Connection: X-Foo\r\n"),
                    "403",
                ),
                (
                    "GET /api/a HTTP/1.1",
                    &format!("{OWN}Connection: Keep-Alive, TE\r\n"),
                    "200",
                ),
                (
                    "POST /api/a HTTP/1.1",
                    &format!("{OWN}X-HTTP-Method: DELETE\r\n"),
                    "403",
                ),
                (
                    "POST /api/a HTTP/1.1",
                    &format!("{OWN}X-HTTP-Method-Override: DELETE\r\n"),
                    "403",
                ),
                (
                    "POST /api/a HTTP/1.1",
                    &format!("{OWN}X-Method-Override: DELETE\r\n"),
                    "403",
                ),
                (
                    "POST /api/a HTTP/1.1",
                    &format!("{OWN}{}", "Content-Type: a/b\r\n".repeat(2)),
                    "403",
                ),
                (
                    "POST /api/a HTTP/1.1",
                    &format!("{OWN}Content-Type: a/b, c/d\r\n"),
                    "403",
                ),
                (
                    "POST /api/a HTTP/1.1",
                    &format!("{OWN}Content-Type: a/b; c=\"d,e\"\r\n"),
                    "200",
                ),
                (
                    "POST /api/a HTTP/1.1",
                    &format!("{OWN}Transfer-Encoding: Chunked\r\n"),
                    "403",
                ),
                (
                    "POST /api/a HTTP/1.1",
                    &format!("{OWN}Transfer-Encoding: chunked, chunked\r\n"),
                    "403",
                ),
                (
                    "POST /api/a HTTP/1.1",
                    &format!("{OWN}Content-Length: 1\r\nContent-Length: 2\r\n"),
                    "400",
                ),
                (
                    "POST /api/a HTTP/1.1",
                    &format!("{OWN}Content-Length: 1, 2\r\n"),
                    "400",
                ),
                (
                    "POST /api/a HTTP/1.1",
                    &format!("{OWN}Content-Length: +5\r\n"),
                    "400",
                ),
                ("GET /other HTTP/1.1", OWN, "403"),
                ("GET /api/%2e%2e/a HTTP/1.1", OWN, "403"),
                ("GET /api/%5ca HTTP/1.1", OWN, "403"),
                ("GET /api//tokens HTTP/1.1", OWN, "403"),
                ("GET /api/%74okens/self HTTP/1.1", OWN, "403"),
            ] {
                let close = if headers.contains("Connection") {
                    ""
                } else {
                    "Connection: close\r\n"
                };
                let raw = format!("{line}\r\n{headers}{close}\r\n");
                let (raw, last) = match close {
                    // The second request ends the connection.
                    "" => (
                        format!("{raw}GET / HTTP/1.1\r\n{OWN}Connection: close\r\n\r\n"),
                        true,
                    ),
                    _ => (raw, false),
                };
                let answer = exchange(served(server.1, &token), &raw).await;
                assert_eq!(&answer[9..12], expected, "{raw}{answer}");
                assert_eq!(
                    answer.matches("\r\ndate: ").count(),
                    1 + usize::from(last),
                    "{answer}"
                );
                assert_eq!(server.seen().len(), usize::from(expected == "200"), "{raw}");
                if line.contains("tokens") {
                    let reason = "not demo: a token\\u001b[31m\\u000a is the user's\n";
                    assert!(answer.ends_with(reason), "{answer}");
                }
                if line.ends_with("1.0") {
                    assert!(answer.contains("HTTP/1.0"), "{answer}");
                }
            }
        });
    }

    /// VERIFIES gateway:credential-is-added-on-the-host
    /// VERIFIES gateway:paths-match-after-decoding
    #[test]
    #[expect(
        clippy::literal_string_with_formatting_args,
        reason = "the forms of a service file have the same signs"
    )]
    fn only_the_gateway_adds_a_credential() {
        run(async {
            let server = Server::start(DONE).await;
            let (_folder, token) = token();
            let raw = "GET /api/x/../g%2fp?a=%2e%2e HTTP/1.1\r\nHost: 127.0.0.2\r\n\
                Authorization: dummy\r\nProxy-Authorization: dummy\r\nCookie: dummy\r\n\
                X-Demo-Key: dummy\r\nX_Demo: dummy\r\nTE: trailers\r\nKeep-Alive: 1\r\n\
                X-Kept: kept\r\nConnection: close\r\n\r\n";
            for (form, value) in [
                ("Bearer {token}", "Bearer made-up"),
                ("Basic {basic:foo}", "Basic Zm9vOm1hZGUtdXA="),
            ] {
                let mut service = served(server.1, &token);
                service.form = form.to_owned();
                let answer = exchange(service, raw).await;
                assert!(answer.ends_with("\r\n\r\ndone"), "{answer}");
                assert!(!answer.contains("keep-alive") && !answer.contains("made-up"));
                let seen = server.seen().concat();
                let mut lines: Vec<_> = seen.trim_end().split("\r\n").collect();
                lines[1..].sort_unstable();
                let host = format!("host: 127.0.0.1:{}", server.1);
                let value = format!("authorization: {value}");
                let first = "GET /start/api/g%2Fp?a=%2e%2e HTTP/1.1";
                assert_eq!(lines, [first, &value, &host, "x-kept: kept"]);
            }
        });
    }

    /// VERIFIES gateway:ambiguous-request-is-refused
    #[test]
    fn a_chunked_request_with_a_length_ends_its_connection() {
        run(async {
            let server = Server::start(DONE).await;
            let (_folder, token) = token();
            let next = "GET /api/next HTTP/1.1\r\nHost: 127.0.0.2\r\n\r\n";
            for (path, status) in [("/api/a", "200"), ("/other", "403")] {
                let raw = format!(
                    "POST {path} HTTP/1.1\r\nHost: 127.0.0.2\r\nTransfer-Encoding: chunked\r\n\
                    Content-Length: 3\r\nContent-Length: 4\r\n\r\n\
                    5;a=b\r\nhello\r\n0\r\nX-End: a\r\n\r\n{next}"
                );
                let answer = exchange(served(server.1, &token), &raw).await;
                assert_eq!(&answer[9..12], status, "{answer}");
                assert_eq!(answer.matches("\r\ndate: ").count(), 1, "{answer}");
                let seen = server.seen();
                assert_eq!(seen.len(), usize::from(status == "200"), "{seen:?}");
                for seen in seen {
                    assert!(!seen.contains("content-length"), "{seen}");
                    assert!(seen.ends_with("\r\n\r\n5\r\nhello\r\n0\r\n\r\n"), "{seen}");
                }
            }
        });
    }

    /// VERIFIES gateway:service-that-is-down-gives-502
    /// VERIFIES tokens:service-with-no-token-says-so
    #[test]
    fn a_missing_answer_and_a_missing_token_are_named() {
        const SWITCH: &str = "HTTP/1.1 101 Switching Protocols\r\nupgrade: a\r\n\r\n";
        run(async {
            let raw = "GET /api/a HTTP/1.1\r\nHost: 127.0.0.2\r\nConnection: close\r\n\r\n";
            let switch = Server::start(SWITCH).await;
            let (folder, token) = token();
            // Nothing listens on this port any more.
            let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("a port");
            let closed = listener.local_addr().expect("an address").port();
            drop(listener);
            let none = "no token yet: name a file that only the user can read, under `services.demo.token`";
            let [empty, long] = ["", &"a".repeat(8193)].map(|text| {
                let file = folder.path().join(text.len().to_string());
                fs::write(&file, text).expect("a file");
                file
            });
            // Another user can read the token, and the service still gets it.
            fs::set_permissions(&token, fs::Permissions::from_mode(0o644)).expect("a mode");
            for (port, secret, expected, named) in [
                (switch.1, &token, "502", "the service demo did not answer"),
                (closed, &token, "502", "the service demo did not answer"),
                (switch.1, &folder.path().join("none"), "503", none),
                (switch.1, &empty, "503", none),
                (switch.1, &long, "503", none),
                (switch.1, &folder.path().to_owned(), "503", none),
            ] {
                let answer = exchange(served(port, secret), raw).await;
                assert_eq!(&answer[9..12], expected, "{answer}");
                assert!(answer.contains(named), "{answer}");
                assert!(!answer.contains("made-up"), "{answer}");
            }
            assert_eq!(switch.seen().len(), 1);
        });
    }

    #[test]
    fn a_connection_with_no_whole_head_ends_with_no_answer() {
        run(async {
            let (_folder, token) = token();
            for raw in ["", "GET /api/a HTTP/1.1\r\nHost: 127"] {
                assert_eq!(exchange(served(1, &token), raw).await, "", "{raw}");
            }
            let whole = "GET /other HTTP/1.1\r\nHost: 127.0.0.2\r\n\r\n";
            for next in ["", "GET /"] {
                let answer = exchange(served(1, &token), &format!("{whole}{next}")).await;
                assert_eq!(answer.matches("\r\ndate: ").count(), 1, "{answer}");
            }
        });
    }

    /// VERIFIES gateway:paths-match-after-decoding
    #[test]
    fn a_sign_that_needs_an_escape_arrives_with_it() {
        run(async {
            let server = Server::start(DONE).await;
            let (_folder, token) = token();
            for path in [
                "/api/a%3Fb%25c%20d",
                "/api/a%23b",
                "/api/a%0Ab%0Dc",
                "/api/a%0D%0AX-Forged:%20a",
                "/api/a%3Bb",
            ] {
                let raw =
                    format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.2\r\nConnection: close\r\n\r\n");
                exchange(served(server.1, &token), &raw).await;
                let seen = server.seen().concat();
                let mut lines: Vec<_> = seen.trim_end().split(['\r', '\n']).collect();
                lines.retain(|line| !line.is_empty());
                assert_eq!(lines[0], format!("GET /start{path} HTTP/1.1"));
                // The other two lines are the `Host` and the credential.
                assert_eq!(lines.len(), 3, "{seen}");
            }
        });
    }

    /// The refusal comes before the gateway reads the token.
    /// VERIFIES gateway:ambiguous-request-is-refused
    #[test]
    fn a_request_of_a_web_page_is_refused_before_the_token() {
        run(async {
            let server = Server::start(DONE).await;
            let (folder, _token) = token();
            for (host, more) in [
                ("127.0.0.2", "Origin: http://a.example"),
                ("127.0.0.2", "Origin: null"),
                ("127.0.0.2", "Origin:"),
                ("127.0.0.2", "Sec-Fetch-Site: cross-site"),
                ("127.0.0.2", "sec-fetch-site: none"),
                ("127.0.0.2", "Sec-Fetch-Site:"),
                ("a.example", "X-Kept: a"),
            ] {
                let raw = format!(
                    "GET /api/a HTTP/1.1\r\nHost: {host}\r\n{more}\r\nConnection: close\r\n\r\n"
                );
                let service = served(server.1, &folder.path().join("none"));
                let answer = exchange(service, &raw).await;
                assert_eq!(&answer[9..12], "403", "{raw}{answer}");
                assert_eq!(answer.contains(PAGE), host == "127.0.0.2", "{answer}");
            }
            assert_eq!(server.seen(), [""; 0]);
        });
    }

    /// A call of `is_closed` compiles only where the type has no `Debug`.
    trait Closed<Mark> {
        fn is_closed(&self) -> bool {
            true
        }
    }
    impl<T> Closed<()> for T {}
    impl<T: Debug> Closed<u8> for T {}

    /// VERIFIES gateway:credential-is-added-on-the-host
    #[test]
    fn a_credential_does_not_print() {
        run(async {
            let (_folder, token) = token();
            let secret = credential(&served(1, &token)).await.expect("a token");
            assert!(secret.is_closed());
            assert_eq!(secret.0, "Bearer made-up");
            assert!(!format!("{:?}", secret.0).contains("made-up"));
        });
    }

    #[test]
    fn a_text_has_its_base64_form() {
        for (text, form) in [
            ("", ""),
            ("f", "Zg=="),
            ("ab", "YWI="),
            ("foo", "Zm9v"),
            ("foob", "Zm9vYg=="),
            ("\u{fb}\u{ff}~?", "w7vDv34/"),
        ] {
            assert_eq!(base64(text.as_bytes()), form, "{text}");
        }
    }

    /// VERIFIES gateway:ambiguous-request-is-refused
    #[test]
    fn a_comma_outside_of_quotes_is_a_second_content_type() {
        for (value, expected) in [
            ("a/b", false),
            ("a/b; c=\"d, e\"", false),
            ("a/b; c=\"d\\\"\"", false),
            ("a/b,", true),
            ("a/b; c=\"d\", e/f", true),
            ("a/b; c=\"d\\\"\", e/f", true),
            ("a/b; c=\"d, e/f", true),
        ] {
            assert_eq!(
                has_two(&HeaderValue::from_static(value)),
                expected,
                "{value}"
            );
        }
    }
}
