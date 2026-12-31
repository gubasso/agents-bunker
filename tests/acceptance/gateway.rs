//! The tests of `SPEC-gateway.md`.

use std::fmt::Write as _;
use std::fs;
use std::io::{ErrorKind, Read as _, Write as _};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::os::unix::fs::PermissionsExt;
use std::thread::{self, sleep};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::support::broken::{Broken, read_until};
use crate::support::fixture::{base64_forms, listens, program, stops_in_a_folder_of_the_host};
use crate::support::forge::Forge;
use crate::support::http::{
    Answer, Seen, Server, connect, get, send, send_bytes, send_json, try_send, until_closed,
};
use crate::support::process::{LIMIT, local, signal, throughout};
use crate::support::raw::{Raw, answer, requests};
use crate::support::service::{DEMO, demo, demo_server, service};
use crate::support::storage::{Storage, dav, storage_table};
use crate::support::{Fixture, until};

const PROBE: &str = "/__agents_bunker_probe";

/// Lists the projects that a write can reach.
const LISTED: &str = "[services.demo.projects.\"acme/foo\"]\n";

/// Rules with one method and one path each. They need no project and no setting.
const PLAIN: &str = r#"
[[rules]]
action = "read"
methods = ["GET"]
path = "/api/**"
reason = "A read is open"

[[rules]]
action = "read"
methods = ["POST"]
path = "/api/search"
reason = "A search is a read"

[[rules]]
action = "never"
methods = ["GET"]
path = "/api/tokens/**"
reason = "A token belongs to the user"
"#;

/// VERIFIES gateway:one-local-port-per-service
#[test]
fn one_local_port_per_service() {
    let fx = Fixture::new();
    let server = demo_server();
    let demo = demo(&fx, &server);
    let named = "local_host = \"127.0.0.3\"";
    let other = service(&fx, "other", &server.url, named, DEMO);
    let quiet = service(&fx, "quiet", &server.url, named, DEMO);
    fx.config(&format!(
        "{}{}{}client_settings = false\n",
        demo.table, other.table, quiet.table
    ));
    let ports = [demo.port, other.port, quiet.port];
    // The list also shows a listener on an address of the network.
    let mut expected = [
        (local(2), demo.port),
        (local(3), other.port),
        (local(2), quiet.port),
    ];
    expected.sort();
    fx.gateway_listens_only_on(&expected);

    let mut gateway = fx.gateway(&ports);

    for port in ports {
        get(port, "/api/a").is(200);
        let closed = TcpStream::connect((Ipv4Addr::LOCALHOST, port));
        let why = closed.expect_err("127.0.0.1 answers").kind();
        assert_eq!(why, ErrorKind::ConnectionRefused);
    }

    // A second gateway changes nothing, and says to use the first or to end it.
    // The path through a link leads to the same state folder.
    let link = fx.link(fx.path("~/.local/state"), "~/disk");
    let before = fx.home_state();
    let start = || fx.ab(&["gateway", "run"]);
    for second in [start(), start().env("XDG_STATE_HOME", &link)] {
        // No service file is there, so the message names no command.
        let commands = ["agents-bunker gateway restart", "agents-bunker setup"];
        let second = second.go().exits(69).never_says(&commands);
        let says = second.stderr.to_lowercase();
        let says: Vec<_> = says
            .split(|letter: char| !letter.is_alphanumeric())
            .collect();
        for way in [&["use"][..], &["running"], &["end", "stop"]] {
            assert!(
                way.iter().any(|word| says.contains(word)),
                "{way:?}: {second:#?}"
            );
        }
    }
    assert_eq!(fx.home_state(), before);
    get(demo.port, "/api/a").is(200);

    signal("KILL", gateway.process.0.id());
    gateway.process.wait(LIMIT);
    let next = fx.gateway(&ports);
    get(demo.port, "/api/a").is(200);
    let lock = fx.path("~/.local/state/agents-bunker/gateway.lock");
    let lock = lock.metadata().expect("the lock").permissions().mode();
    assert_eq!(lock & 0o777, 0o600, "the mode of the lock");
    drop(next);

    // A gateway that opens no port counts too.
    let file = fx.config(&format!("{}[jail]\nshow = [\"!~/open\n", demo.table));
    let closed = fx.gateway(&[]);
    until(LIMIT, "the log names the file", || {
        closed.log().contains(file.to_str()?).then_some(())
    });
    assert!(!listens(demo.port), "the port is open");
    start().go().exits(69);
}

/// VERIFIES gateway:one-local-port-per-service
#[test]
#[ignore = "proves that a second gateway stops and names the restart; needs `gateway run` to allow only one gateway, and `agents-bunker gateway restart`"]
fn second_gateway_names_the_restart() {
    let fx = Fixture::new();
    let server = demo_server();
    let demo = demo(&fx, &server);
    fx.config(&demo.table);
    // The service file that a setup leaves. No unit starts here.
    fx.write(
        "~/.config/systemd/user/agents-bunker.service",
        &format!("[Service]\nExecStart={} gateway run\n", program().display()),
    );
    let _gateway = fx.gateway(&[demo.port]);

    fx.ab(&["gateway", "run"])
        .go()
        .exits(69)
        .stderr_says(&["agents-bunker gateway restart"]);
}

/// The pause of a client or a service, which is longer than the limit for the head
/// of a request.
const PAUSE: Duration = Duration::from_secs(35);

/// Waits until the gateway closes the connection, and requires that it sends
/// nothing before and that the end comes 30 to 35 seconds after `begin`. With
/// `drips`, the client sends one more byte every 5 seconds.
#[track_caller]
fn closes_in_time(mut stream: &TcpStream, begin: Instant, drips: bool) {
    let step = Duration::from_secs(5);
    stream.set_read_timeout(Some(step)).expect("a limit");
    let mut piece = [0; 1024];
    loop {
        match stream.read(&mut piece) {
            Ok(0) => break,
            Ok(count) => panic!("it sent {}", String::from_utf8_lossy(&piece[..count])),
            Err(why) if why.kind() == ErrorKind::ConnectionReset => break,
            Err(why) => assert_eq!(why.kind(), ErrorKind::WouldBlock, "{why}"),
        }
        assert!(begin.elapsed() < PAUSE + step, "the connection stays open");
        if drips {
            // The gateway can close the connection at the same moment.
            let _ = stream.write_all(b"a");
        }
    }
    let time = begin.elapsed().as_secs_f32();
    assert!((30.0..=35.0).contains(&time), "it ended after {time} s");
}

/// VERIFIES gateway:one-local-port-per-service
#[test]
fn connection_with_no_request_is_closed() {
    let fx = Fixture::new();
    let server = Raw::start_with(|head, client| {
        if head.starts_with("GET /api/late ") {
            sleep(PAUSE);
        }
        client.write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 10\r\n\r\nfirst")?;
        if head.starts_with("GET /api/halves ") {
            sleep(PAUSE);
        }
        client.write_all(b" last")
    });
    let demo = service(&fx, "demo", &server.url, "", PLAIN);
    fx.config(&demo.table);
    let _gateway = fx.gateway(&[demo.port]);

    let open = || {
        let stream = connect(demo.port).expect("a connection");
        let limit = Some(PAUSE + LIMIT);
        stream.set_read_timeout(limit).expect("a limit");
        stream
    };
    let host = open().peer_addr().expect("an address");
    let sends = |mut stream: &TcpStream, text: &str| {
        stream
            .write_all(text.as_bytes())
            .expect("it takes the text");
    };
    let asks = |stream: &mut TcpStream, path: &str| {
        sends(
            stream,
            &format!("GET {path} HTTP/1.1\r\nhost: {host}\r\n\r\n"),
        );
        passes(stream);
    };
    // Each time of the gateway starts later, so the test never sees too short a one.
    let begin = Instant::now();
    thread::scope(|scope| {
        scope.spawn(|| closes_in_time(&open(), begin, false));
        scope.spawn(|| {
            let stream = open();
            sends(
                &stream,
                &format!("GET /api/a HTTP/1.1\r\nhost: {host}\r\nx-slow: "),
            );
            closes_in_time(&stream, begin, true);
        });
        scope.spawn(|| {
            let mut stream = open();
            asks(&mut stream, "/api/a");
            closes_in_time(&stream, begin, false);
        });
        scope.spawn(|| {
            let mut stream = open();
            let head = format!("POST /api/search HTTP/1.1\r\nhost: {host}\r\ncontent-length: 10");
            sends(&stream, &format!("{head}\r\n\r\nfirst"));
            sleep(PAUSE);
            sends(&stream, " last");
            passes(&mut stream);
        });
        scope.spawn(|| {
            let mut stream = open();
            asks(&mut stream, "/api/late");
            asks(&mut stream, "/api/a");
        });
        scope.spawn(|| asks(&mut open(), "/api/halves"));
    });
}

/// Requires the whole answer of the service.
#[track_caller]
fn passes(stream: &mut TcpStream) {
    let (head, body) = answer(stream);
    assert!(head.starts_with("HTTP/1.1 200 "), "{head}\n{body}");
    assert_eq!(body, "first last");
}

/// Connects to the socket `DEMO_SOCKET` and sends nothing. It prints the seconds
/// until the end of the connection, and the number of the bytes that came.
const WAITS: &str = r#"
import os, socket, time

begin = time.monotonic()
client = socket.socket(socket.AF_UNIX)
client.settimeout(38)
client.connect(os.environ["DEMO_SOCKET"])
size = len(client.recv(1000))
print(time.monotonic() - begin, size)
"#;

/// VERIFIES gateway:one-local-port-per-service
#[test]
#[ignore = "proves that the gateway closes a silent connection on a socket; needs a service with a Unix socket"]
fn socket_with_no_request_is_closed() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    fx.write(project.join("waits.py"), WAITS);
    let server = demo_server();
    let env = "[session.env]\nDEMO_SOCKET = \"{gateway_socket}\"\n";
    let body = format!("{DEMO}{env}");
    let demo = service(&fx, "demo", &server.url, "socket = true", &body);
    fx.config(&demo.table);
    let _gateway = fx.gateway(&[demo.port]);

    let outcome = fx.jail(&project, "python3 waits.py").go().exits(0);
    let (time, size) = outcome.stdout.trim().split_once(' ').expect("two numbers");
    assert_eq!(size, "0", "the gateway sent something");
    let time: f32 = time.parse().expect("a number");
    assert!((30.0..=35.0).contains(&time), "it ended after {time} s");
}

/// VERIFIES gateway:credential-is-added-on-the-host
#[test]
fn credential_is_added_on_the_host() {
    let fx = Fixture::new();
    let server = demo_server();
    let demo = service(&fx, "demo", &server.url, "", PLAIN);
    let file = "~/.config/agents-bunker/services/demo.toml";
    let text = fx.read(file);
    fx.write(file, &text.replace("Bearer {token}", "token {token}"));
    fx.config(&demo.table);
    let gateway = fx.gateway(&[demo.port]);

    let dummies = [
        ("authorization", "token dummy"),
        ("content_length", "5"),
        ("x-kept", "kept"),
    ];
    let reply = send("GET", demo.port, "/api/a", &dummies, "").is(200);

    let seen = server.seen();
    assert_eq!(seen.len(), 1);
    let values: Vec<_> = seen[0].headers.get_all("authorization").iter().collect();
    assert_eq!(values, [format!("token {}", demo.token).as_str()]);
    assert_eq!(seen[0].header("x-kept"), "kept");
    let underscore = |seen: &Seen| seen.headers.keys().any(|name| name.as_str().contains('_'));
    assert!(!underscore(&seen[0]), "{:?}", seen[0].headers);
    assert!(
        !format!("{reply:?}{}", reply.text()).contains(&demo.token),
        "the client got the token"
    );

    drop(gateway);

    // The service wants the token in the base64 form.
    fx.write(file, &text.replace("Bearer {token}", "Basic {basic:foo}"));
    let other = fx.port();
    fx.config(
        &demo
            .table
            .replace(&demo.port.to_string(), &other.to_string()),
    );
    let mut again = fx.gateway(&[other]);
    server.forget();
    let reply = send("GET", other, "/api/a", &dummies, "").is(200);
    let pair = format!("foo:{}", demo.token);
    let forms = base64_forms(&pair);
    let seen = server.seen();
    let values: Vec<_> = seen[0].headers.get_all("authorization").iter().collect();
    assert!(!underscore(&seen[0]), "a header with `_` arrived");
    let sent = seen[0].header("authorization");
    // The form in the test leaves out the last letters.
    let start = format!("Basic {}", forms[0]);
    let length = "Basic ".len() + pair.len().div_ceil(3) * 4;
    assert!(
        values.len() == 1 && sent.starts_with(&start) && sent.len() == length,
        "the credential is {values:?}"
    );
    let refused = send("GET", other, "/api/tokens/self", &dummies, "").is(403);
    signal("TERM", again.process.0.id());
    again.process.wait(LIMIT);
    let printed = format!("{reply:?}{refused:?}{}", again.log());
    let printed = format!("{printed}{}{}", reply.text(), refused.text());
    for form in forms.iter().chain([&demo.token]) {
        assert!(!printed.contains(form.as_str()), "a message holds {form}");
    }
}

/// VERIFIES gateway:credential-is-added-on-the-host
#[test]
fn named_header_of_the_client_is_removed() {
    let fx = Fixture::new();
    let server = demo_server();
    let demo = service(&fx, "demo", &server.url, "", PLAIN);
    let file = "~/.config/agents-bunker/services/demo.toml";
    let text = fx.read(file);
    fx.write(
        file,
        &text.replace("form = ", "remove = [\"X-Demo-Key\"]\nform = "),
    );
    fx.config(&demo.table);
    let _gateway = fx.gateway(&[demo.port]);

    let headers = [("x-demo-key", "dummy"), ("x-kept", "kept")];
    send("GET", demo.port, "/api/a", &headers, "").is(200);

    let seen = server.seen();
    assert_eq!(
        (seen[0].header("x-demo-key"), seen[0].header("x-kept")),
        (String::new(), "kept".to_owned())
    );
}

/// VERIFIES gateway:credential-is-added-on-the-host
#[test]
#[ignore = "proves that no check of `doctor` prints the credential; needs the token checks of `doctor` and `gateway run`"]
fn doctor_prints_no_credential() {
    let fx = Fixture::new();
    let server = demo_server();
    let demo = service(&fx, "demo", &server.url, "", PLAIN);
    let file = "~/.config/agents-bunker/services/demo.toml";
    let text = fx.read(file);
    fx.write(file, &text.replace("Bearer {token}", "Basic {basic:foo}"));
    fx.config(&demo.table);
    let _gateway = fx.gateway(&[demo.port]);

    let doctor = fx.ab(&["doctor", "tokens", "--json"]).go();

    let report = doctor.json();
    let checks = report["checks"].as_array().expect("the checks");
    assert!(
        checks.iter().any(|check| check["id"] == "token-present"),
        "{report:#}"
    );
    let forms = base64_forms(&format!("foo:{}", demo.token));
    for form in forms.iter().chain([&demo.token]) {
        assert!(!format!("{doctor:?}").contains(form.as_str()), "{doctor:?}");
    }
}

/// VERIFIES gateway:unmatched-request-is-refused
#[test]
fn unmatched_request_is_refused() {
    let fx = Fixture::new();
    let server = demo_server();
    let demo = service(&fx, "demo", &server.url, "", PLAIN);
    fx.config(&demo.table);
    let _gateway = fx.gateway(&[demo.port]);

    for (method, path) in [
        ("PUT", "/admin"),
        ("DELETE", "/api/a"),
        ("GET", "/admin"),
        ("POST", "/api"),
    ] {
        send(method, demo.port, path, &[], "")
            .is(403)
            .says(&["demo"]);
    }

    assert_eq!(server.lines(), [""; 0]);
    get(demo.port, "/api/a").is(200);
    send("POST", demo.port, "/api/search", &[], "").is(200);
}

/// VERIFIES gateway:refusal-wins
#[test]
fn refusal_wins() {
    let fx = Fixture::new();
    let server = demo_server();
    let demo = service(&fx, "demo", &server.url, "", PLAIN);
    fx.config(&demo.table);
    let _gateway = fx.gateway(&[demo.port]);

    get(demo.port, "/api/tokens/self")
        .is(403)
        .says(&["A token belongs to the user"]);
    // The pattern also matches the path without its end.
    get(demo.port, "/api/tokens")
        .is(403)
        .says(&["A token belongs to the user"]);

    assert_eq!(server.lines(), [""; 0]);
    get(demo.port, "/api/token").is(200);
}

/// VERIFIES gateway:unclear-request-is-refused
#[test]
#[ignore = "proves that a write with no clear project is refused; needs the project lookup in the gateway"]
fn unclear_request_is_refused() {
    let fx = Fixture::new();
    let server = demo_server();
    let demo = demo(&fx, &server);
    fx.config(&format!("{}{LISTED}", demo.table));
    let _gateway = fx.gateway(&[demo.port]);

    send_json("POST", demo.port, "/api/items/9/notes", &json!({}))
        .is(403)
        .says(&["project", "unknown"]);
    send_json(
        "POST",
        demo.port,
        "/api/notes",
        &json!({ "text": "no project" }),
    )
    .is(403);

    assert!(
        server.lines().iter().all(|line| line == "GET /api/items/9"),
        "{:?}",
        server.lines()
    );
    send_json("POST", demo.port, "/api/items/7/notes", &json!({})).is(200);
}

/// A service where each request passes, except a delete of a comment.
const COMMENTS: &str = r#"[actions.comments]
default = true
listed_only = false
covers = "Write a comment"

[actions.delete]
default = false
listed_only = false
covers = "Each delete"

[[rules]]
action = "read"
methods = ["*"]
path = "/**"
reason = "This service is open"

[[rules]]
action = "comments"
methods = ["POST"]
path = "/api/comments/**"
reason = "A comment is daily work"

[[rules]]
action = "delete"
methods = ["DELETE"]
path = "/api/comments/**"
reason = "A delete is the user's"
"#;

const MIB: usize = 1024 * 1024;

/// A `multipart/form-data` body with the boundary `cut`: a file of that size,
/// and after it a field with the text `delete`.
fn upload(size: usize, field: &str) -> String {
    let head = "--cut\r\nContent-Disposition: form-data; name=";
    let file = "x".repeat(size);
    format!(
        "{head}\"file\"; filename=\"a\"\r\n\r\n{file}\r\n{head}\"{field}\"\r\n\r\ndelete\r\n--cut--\r\n"
    )
}

/// Rules that allow a read and a write of the same path.
const ITEMS: &str = r#"
[[rules]]
action = "read"
methods = ["GET", "POST"]
path = "/api/items"
reason = "The items are open"
"#;

/// Requires that a body arrives at the service with one length, or never ends as
/// complete.
fn each_body_has_one_length(port: u16, service: &Raw) {
    let host = format!("Host: 127.0.0.2:{port}\r\n");
    // Other servers refuse some of these by themselves, and this one reads each.
    for (method, more, body) in [
        ("GET", "Connection: X-Foo", ""),
        ("POST", "Content-Length: 1\r\nContent-Length: 2", "ab"),
        ("POST", "Content-Length: 1, 2", "ab"),
        ("POST", "Content-Length: +5", "abcde"),
        ("POST", "Transfer-Encoding: chunked, chunked", "0\r\n\r\n"),
        ("POST", "Transfer-Encoding: Chunked", "0\r\n\r\n"),
    ] {
        let request = format!("{method} /api/items HTTP/1.1\r\n{host}{more}\r\n\r\n{body}");
        let status = send_bytes(port, request.as_bytes());
        assert!(matches!(status, Some(400 | 403)), "{more}: {status:?}");
        assert_eq!(service.connections(), [""; 0], "{more}");
    }

    let second = "GET /api/items HTTP/1.1\r\nHost: a\r\n\r\n";
    let send = |path: &str| {
        let head = format!("POST {path} HTTP/1.1\r\n{host}Transfer-Encoding: chunked");
        let lengths = "Content-Length: 3\r\nContent-Length: 4\r\n";
        let size = second.len();
        let body = format!("5;x-extension=1\r\nfirst\r\n{size:x}\r\n{second}\r\n0\r\nX-Trailer: 1");
        let request = format!("{head}\r\n{lengths}\r\n{body}\r\n\r\n");
        let answer = until_closed(port, request.as_bytes());
        answer.split(' ').nth(1).map(str::to_owned)
    };
    assert_eq!(send("/api/items").as_deref(), Some("200"));
    assert_eq!(send("/other").as_deref(), Some("403"));

    let seen = service.connections();
    let [arrived] = &seen[..] else {
        panic!("not one connection: {seen:#?}");
    };
    let (complete, rest) = requests(arrived);
    assert!(complete.len() == 1 && rest.is_empty(), "{arrived}");
    let (head, body) = &complete[0];
    let head = head.to_lowercase();
    assert!(head.starts_with("post /api/items http/1.1\r\n"), "{head}");
    let encodings: Vec<_> = head
        .lines()
        .filter_map(|line| line.strip_prefix("transfer-encoding:"))
        .map(str::trim)
        .collect();
    assert_eq!(encodings, ["chunked"], "{head}");
    assert!(!head.contains("content-length"), "{head}");
    assert_eq!(*body, format!("first{second}"));
    for name in ["x-extension", "x-trailer"] {
        assert!(!arrived.to_lowercase().contains(name), "{arrived}");
    }

    // The type of a plain file, so the gateway has no form to wait for.
    let file = "Content-Type: application/octet-stream";
    for (length, part) in [
        ("Content-Length: 99", "cut-short"),
        ("Transfer-Encoding: chunked", "9\r\ncut-short\r\n"),
    ] {
        let known = service.connections().concat().matches("cut-short").count();
        let mut client = connect(port).expect("a connection");
        let start = format!("POST /api/items HTTP/1.1\r\n{host}{file}\r\n{length}\r\n\r\n{part}");
        client.write_all(start.as_bytes()).expect("a part");
        // The part can stay in the gateway, which is no error.
        let start = Instant::now();
        while service.connections().concat().matches("cut-short").count() == known
            && start.elapsed() < Duration::from_secs(2)
        {
            sleep(Duration::from_millis(20));
        }
        drop(client);
        get(port, "/api/items").is(200);
    }
    throughout(Duration::from_secs(1), "no cut body is complete", || {
        let seen = service.connections();
        let complete = seen.iter().flat_map(|text| requests(text).0);
        let lines: Vec<_> = complete
            .map(|(head, _)| head.split(' ').next().unwrap_or_default().to_owned())
            .collect();
        let gets = lines.iter().filter(|line| *line == "GET").count();
        gets == 2 && lines.len() == 3
    });
}

/// Requires that a refusal names the project. The address of the request holds each
/// name, so it does not count, and neither does a part of a longer name.
#[track_caller]
fn names_the_project(text: &str, path: &str, name: &str) {
    let rest = text.replace(path, "");
    let found = rest
        .match_indices(name)
        .any(|(at, _)| !rest[..at].ends_with('/') && !rest[at + name.len()..].starts_with('/'));
    assert!(found, "{name} is not named: {text}");
}

/// VERIFIES gateway:unclear-request-is-refused
#[test]
fn path_with_two_projects_needs_both() {
    const PUSHES: &str = r#"
[[rules]]
action = "push"
methods = ["POST"]
path = "/projects/{project}/commits/**"
reason = "A push is the user's"

[[rules]]
action = "push"
methods = ["POST"]
path = "/repos/{project}"
reason = "A push is the user's"
"#;
    let fx = Fixture::new();
    let server = demo_server();
    let demo = service(&fx, "demo", &server.url, "", &format!("{DEMO}{PUSHES}"));
    let allows = [
        ("acme/*", true),
        ("acme/foo", false),
        ("acme/bar/commits/x", false),
        // The refusal of a project holds below it too. With these, one name refuses.
        ("acme/foo/commits/x", true),
        ("acme/bar/commits/x/commits/y", true),
    ]
    .map(|(name, push)| format!("[services.demo.projects.\"{name}\"]\nallow.push = {push}\n"));
    fx.config(&format!("{}{}", demo.table, allows.concat()));
    let _gateway = fx.gateway(&[demo.port]);
    let push = |path: &str| send_json("POST", demo.port, path, &json!({}));

    for (path, name) in [
        ("/projects/acme/foo/commits/x/commits/y", "acme/foo"),
        (
            "/projects/acme/bar/commits/x/commits/y/commits/z",
            "acme/bar/commits/x",
        ),
        ("/repos/acme/foo/", "acme/foo"),
        ("/repos/acme/foo.git/", "acme/foo"),
    ] {
        names_the_project(&push(path).is(403).text(), path, name);
    }
    assert_eq!(server.lines(), [""; 0]);
    for path in ["/projects/acme/baz/commits/x/commits/y", "/repos/acme/bar/"] {
        push(path).is(200);
    }
    assert_eq!(server.lines().len(), 2);
}

/// VERIFIES gateway:unclear-request-is-refused
#[test]
fn shortest_refused_project_is_named() {
    const COMMITS: &str = r#"
[[rules]]
action = "read"
methods = ["GET"]
path = "/projects/{project}/commits/**"
reason = "A commit is open"

[[rules]]
action = "notes"
methods = ["POST"]
path = "/projects/{project}/commits/**"
reason = "A note on a commit is daily work"
"#;
    // Here the first name that the pattern finds can be the longest one.
    const STATES: &str = r#"
[[rules]]
action = "read"
methods = ["GET"]
path = "/areas/**/{project}/state"
reason = "A state is open"

[[rules]]
action = "notes"
methods = ["POST"]
path = "/areas/**/{project}/state"
reason = "A state is daily work"
"#;
    // A refusal holds below a project too, so each open one says so by itself.
    const OPEN: &str = "allow = { read = true, notes = true }\n";
    const CLOSED: &str = "allow = { read = false, notes = false }\n";
    let fx = Fixture::new();
    let server = demo_server();
    let rules = format!("{DEMO}{COMMITS}{STATES}");
    let demo = service(&fx, "demo", &server.url, "", &rules);
    // A path with each project that it can name, the shortest one first.
    let commits = |first: &str, count: usize| {
        let ends = &["", "/commits/x", "/commits/x/commits/y"][..count];
        let names: Vec<_> = ends.iter().map(|end| format!("{first}{end}")).collect();
        (format!("/projects/{}/commits/end", names[count - 1]), names)
    };
    let state = |last: &str| {
        let names = vec![last.to_owned(), format!("acme/{last}")];
        (format!("/areas/x/acme/{last}/state"), names)
    };
    // The projects at the numbers refuse, or are not listed.
    let cases: [(_, &[usize], _); 15] = [
        (commits("acme/foo", 2), &[], true),
        (commits("acme/short", 2), &[0], true),
        (commits("acme/long", 2), &[1], true),
        (commits("acme/both", 2), &[0, 1], true),
        (commits("acme/three", 3), &[], true),
        (commits("acme/middle", 3), &[1], true),
        (commits("acme/ends", 3), &[0, 2], true),
        (commits("acme/last", 3), &[1, 2], true),
        (commits("other/short", 2), &[0], false),
        (commits("other/long", 2), &[1], false),
        (commits("other/both", 2), &[0, 1], false),
        (state("open"), &[], true),
        (state("closed"), &[0, 1], true),
        (state("owned"), &[1], true),
        (state("missing"), &[0, 1], false),
    ];
    let mut tables = demo.table;
    for ((_, names), refuses, listed) in &cases {
        for (index, name) in names.iter().enumerate() {
            let open = !refuses.contains(&index);
            if open || *listed {
                let allow = if open { OPEN } else { CLOSED };
                write!(tables, "[services.demo.projects.\"{name}\"]\n{allow}").expect("a text");
            }
        }
    }
    fx.config(&tables);
    let _gateway = fx.gateway(&[demo.port]);

    let setting = |name: &str| {
        // As in TOML, only a name with another character, such as `/`, has quotes.
        let bare = |c: char| c.is_ascii_alphanumeric() || "-_".contains(c);
        let quote = if name.chars().all(bare) { "" } else { "\"" };
        format!("projects.{quote}{name}{quote}.allow.")
    };
    for ((path, names), refuses, listed) in &cases {
        for method in ["GET", "POST"] {
            server.forget();
            let reply = send_json(method, demo.port, path, &json!({}));
            // A read needs no listed project. The reason names the shortest one.
            let first = refuses.first().filter(|_| *listed || method == "POST");
            let Some(&index) = first else {
                reply.is(200);
                assert_eq!(server.lines(), [format!("{method} {path}")]);
                continue;
            };
            let text = reply.is(403).text();
            assert_eq!(server.lines(), [""; 0], "{method} {path}");
            let name = &names[index];
            names_the_project(&text, path, name);
            if *listed {
                let action = if method == "GET" { "read" } else { "notes" };
                let key = format!("services.demo.{}{action}", setting(name));
                assert!(text.contains(&key), "{key} is not in the reason: {text}");
            }
            // `projects.` starts each setting, so none is a part of another one.
            for longer in refuses.iter().filter(|other| **other > index) {
                let key = setting(&names[*longer]);
                assert!(!text.contains(&key), "{key} is in the reason: {text}");
            }
        }
    }
}

/// VERIFIES gateway:unclear-request-is-refused
#[test]
fn path_has_limits() {
    const FILES: &str = r#"
[[rules]]
action = "read"
methods = ["GET"]
path = "/files/{project}/**"
reason = "A file is open"
"#;
    let fx = Fixture::new();
    let server = demo_server();
    let demo = service(&fx, "demo", &server.url, "", &format!("{DEMO}{FILES}"));
    fx.config(&demo.table);
    let _gateway = fx.gateway(&[demo.port]);
    let long = |bytes: usize| format!("/api/{}", "a".repeat(bytes - "/api/".len()));
    // Each segment ends one more name.
    let deep = |segments: usize| format!("/files{}", "/a".repeat(segments));

    // The bytes count after the decoding, and the query does not count.
    let encoded = long(4096).replace("aaaa", "aaa%20");
    let query = format!("/api/a?q={}", long(5000));
    for target in [long(4096), encoded, query, deep(64)] {
        server.forget();
        get(demo.port, &target).is(200);
        let (path, _) = target.split_once('?').unwrap_or((&target, ""));
        assert_eq!(server.lines(), [format!("GET {path}")]);
    }

    server.forget();
    // The second path has 4096 letters, and one of them has two bytes.
    let letters = format!("{}%C3%A9", long(4095));
    for (path, limit, other) in [
        (long(4097), ["4096", "bytes"], "projects"),
        (letters, ["4096", "bytes"], "projects"),
        (deep(65), ["64", "projects"], "4096"),
    ] {
        let text = get(demo.port, &path).is(403).text();
        for word in limit {
            assert!(text.contains(word), "nothing says {word}: {text}");
        }
        assert!(!text.contains(other), "both limits: {text}");
    }
    assert_eq!(server.lines(), [""; 0]);
}

/// VERIFIES gateway:ambiguous-request-is-refused
#[test]
#[ignore = "proves that a request with two readings never reaches the service; needs the checks of headers and forms in the gateway"]
fn ambiguous_request_is_refused() {
    let fx = Fixture::new();
    let server = demo_server();
    let demo = service(&fx, "demo", &server.url, "projects = false", COMMENTS);
    let raw = Raw::start();
    let items = service(&fx, "items", &raw.url, "", ITEMS);
    fx.config(&format!("{}{}", demo.table, items.table));
    let _gateway = fx.gateway(&[demo.port, items.port]);
    each_body_has_one_length(items.port, &raw);

    let own = format!("127.0.0.2:{}", demo.port);
    let host = format!("Host: {own}\r\n");
    let send = |line: &str, headers: &str, body: &str| {
        let request = format!("{line} HTTP/1.1\r\n{headers}\r\n{body}");
        send_bytes(demo.port, request.as_bytes())
    };
    let get = "GET /api/items";
    let post = "POST /api/comments/7";
    let chunks = "1\r\na\r\n0\r\n\r\n";

    // Each request below differs from one of these in one point only.
    let chunked = format!("{host}Transfer-Encoding: chunked\r\n");
    for (line, headers, body) in [
        (get, &host, ""),
        ("OPTIONS /api/items", &host, ""),
        ("GET /api/items%20a", &host, ""),
        (post, &chunked, chunks),
    ] {
        assert_eq!(send(line, headers, body), Some(200), "{line} {headers:?}");
    }
    assert_eq!(server.lines().len(), 4);
    server.forget();

    let absolute = format!("GET http://{own}/api/items");
    let connect = format!("CONNECT {own}");
    let with = |more: &str| format!("{host}{more}\r\n");
    for (line, headers, body) in [
        (get, with("Host: other.example.com"), ""),
        (get, with(host.trim_end()), ""),
        (get, String::new(), ""),
        (&connect, host.clone(), ""),
        ("OPTIONS *", host.clone(), ""),
        (&absolute, host.clone(), ""),
        (get, with("Connection: Upgrade\r\nUpgrade: websocket"), ""),
        (post, with("Transfer-Encoding: gzip, chunked"), chunks),
        (post, with("Content-Length: 1\r\nContent-Length: 2"), "ab"),
        ("GET /api/items%zz", host.clone(), ""),
        ("GET /api/items%2", host.clone(), ""),
        ("GET /api/items%00", host.clone(), ""),
        ("GET /api/items%c0%ae", host.clone(), ""),
        ("GET /api/items%ff", host.clone(), ""),
    ] {
        // A request that is not valid HTTP can also get a 400.
        let status = send(line, &headers, body);
        assert!(
            matches!(status, Some(400 | 403)),
            "{line} {headers:?}: {status:?}"
        );
        assert_eq!(server.lines(), [""; 0], "{line} {headers:?}");
    }

    let form = ("content-type", "application/x-www-form-urlencoded");
    let parts = ("content-type", "multipart/form-data; boundary=cut");
    let part = |name: &str| upload(0, name);
    let comment = |headers: &[(&str, &str)], body: &str| {
        let body = body.to_owned();
        crate::support::http::send("POST", demo.port, "/api/comments/7", headers, body)
    };
    comment(&[form], "text=delete").is(200);
    comment(&[parts], &part("text")).is(200);
    server.forget();
    for name in [
        "X-HTTP-Method-Override",
        "X-HTTP-Method",
        "X-Method-Override",
    ] {
        comment(&[form, (name, "DELETE")], "text=delete").is(403);
    }
    for (kind, body) in [
        (form, "_method=delete".to_owned()),
        (form, "text=a&%5Fmethod=delete".to_owned()),
        (parts, part("_method")),
        // The field stands after a large file, or beyond the limit of a form.
        (parts, upload(20 * MIB, "_method")),
        (form, format!("text={}&_method=delete", "a".repeat(8 * MIB))),
        (form, "text=%zz".to_owned()),
    ] {
        comment(&[kind], &body).is(403);
    }
    comment(&[form, ("content-encoding", "gzip")], "text=a").is(403);
    let mixed = ("content-type", "multipart/mixed; boundary=cut");
    comment(&[mixed], &part("_method")).is(403);
    // A server can read these as a form with the field.
    for name in ["_method", "%5Fmethod"] {
        let body = format!("{{\"a\":\"x&{name}=DELETE&y\"}}");
        comment(&[], &body).is(403);
        comment(&[form], &body).is(403);
    }
    let kinds = [
        "Content-Type: text/plain\r\nContent-Type: application/json",
        "Content-Type: text/plain, application/json",
    ];
    for kinds in kinds {
        let headers = with(&format!("{kinds}\r\nContent-Length: 1"));
        assert_eq!(send(post, &headers, "a"), Some(403), "{kinds}");
    }
    assert_eq!(server.lines(), [""; 0]);
}

/// VERIFIES gateway:unknown-host-is-refused
#[test]
fn foreign_host_is_refused() {
    let fx = Fixture::new();
    let server = demo_server();
    let demo = service(&fx, "demo", &server.url, "", PLAIN);
    fx.config(&demo.table);
    let _gateway = fx.gateway(&[demo.port]);
    let read = |host: &str| send("GET", demo.port, "/api/a", &[("host", host)], "");

    // The port of a name does not count.
    let own = format!("127.0.0.2:{}", demo.port);
    for host in ["127.0.0.2", &own, "127.0.0.3", "127.0.0.3:1"] {
        read(host).is(200);
    }
    assert_eq!(server.lines(), ["GET /api/a"; 4]);

    server.forget();
    for host in [
        "other.example.com",
        "127.0.0.1",
        "localhost",
        "127.0.0.2.example.com",
    ] {
        read(host).is(403);
    }
    assert_eq!(server.lines(), [""; 0]);
}

/// VERIFIES gateway:unknown-host-is-refused
#[test]
#[ignore = "proves that a host name of the service file passes on the socket only; needs the host names and the socket of a service in the gateway"]
fn unknown_host_is_refused() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    fx.write(project.join("ask.py"), ASK);
    let server = demo_server();
    let head = "hosts = { \"api.example.com\" = \"/api\" }\nsocket = true";
    let env = "[session.env]\nDEMO_SOCKET = \"{gateway_socket}\"\n";
    let demo = service(&fx, "demo", &server.url, head, &format!("{DEMO}{env}"));
    fx.config(&demo.table);
    let _gateway = fx.gateway(&[demo.port]);
    let mut session = fx.session(&project);
    let mut ask = |host: &str, path: &str| {
        let (code, text) = session.run(&format!("DEMO_HOST={host} python3 ask.py GET {path}"));
        assert_eq!(code, 0, "{host}: {text}");
        text
    };

    // The port and the case of a name do not count. The path of the name gets the
    // start that the file gives.
    for host in ["api.example.com", "API.example.com:443"] {
        server.forget();
        let text = ask(host, "/items");
        assert!(text.starts_with("200 "), "{host}: {text}");
        assert_eq!(server.lines(), ["GET /api/items"], "{host}");
    }

    server.forget();
    for path in ["/api/items", "/items"] {
        for host in ["other.example.com", "more.api.example.com"] {
            let text = ask(host, path);
            assert!(text.starts_with("403 "), "{host}: {text}");
        }
        // On the port, the name of the file does not pass either.
        for host in ["api.example.com", "API.example.com:443"] {
            send("GET", demo.port, path, &[("host", host)], "").is(403);
        }
    }
    assert_eq!(server.lines(), [""; 0]);
}

/// VERIFIES gateway:unknown-host-is-refused
#[test]
fn web_page_is_refused() {
    let fx = Fixture::new();
    let server = demo_server();
    let demo = service(&fx, "demo", &server.url, "", PLAIN);
    let poor = service(&fx, "poor", &server.url, "", PLAIN);
    fs::remove_file(fx.path("secrets/poor")).expect("the token");
    fx.config(&format!("{}{}", demo.table, poor.table));
    let _gateway = fx.gateway(&[demo.port, poor.port]);

    let own = format!("http://127.0.0.2:{}", demo.port);
    for (name, values) in [
        ("origin", ["https://example.com", &own, "null", ""]),
        ("sec-fetch-site", ["cross-site", "same-origin", "none", ""]),
    ] {
        for value in values {
            // The service with no token refuses for the same reason.
            for port in [demo.port, poor.port] {
                for (method, path) in [("GET", "/api/a"), ("POST", "/api/search")] {
                    send(method, port, path, &[(name, value)], "")
                        .is(403)
                        .says(&["web page", "program"]);
                }
            }
        }
    }
    assert_eq!(server.lines(), [""; 0]);
    get(demo.port, "/api/a").is(200);
}

/// VERIFIES gateway:ambiguous-request-is-refused
#[test]
fn method_is_refused_by_its_form() {
    const RULES: &str = r#"
[[rules]]
action = "read"
methods = ["*"]
path = "/api/**"
reason = "All is open"

[[rules]]
action = "never"
methods = ["DELETE"]
path = "/api/**"
reason = "A delete is the user's"
"#;
    let fx = Fixture::new();
    let server = demo_server();
    let demo = service(&fx, "demo", &server.url, "", RULES);
    fx.config(&demo.table);
    let _gateway = fx.gateway(&[demo.port]);
    let ask = |method: &str| exchange(demo.port, method.as_bytes(), b"/api/items", b"127.0.0.2");

    for method in ["TRACE", "CONNECT", "DELETE", "delete", "Get"] {
        let (status, text) = ask(method);
        assert_eq!(status, 403, "{method}: {text}");
        let small = method.contains(|letter: char| letter.is_ascii_lowercase());
        let says = text.to_lowercase().contains("capital");
        assert_eq!(says, small, "{method}: {text}");
    }
    assert_eq!(server.lines(), [""; 0]);
    assert_eq!(ask("GET").0, 200);
}

/// Paths with a real `;`. A service can drop the rest of the segment.
const SEMICOLONS: [&str; 5] = [
    "/api/tokens;x/self",
    "/api/a;word",
    "/api/..a;word",
    "/api/a;..",
    "/api/x/%2e%2e;word/a",
];

/// A path with no clear reading, because of the dots before an encoded `;`.
const DOTS: &str = "/api/x/%2e%2e%3Bword/a";

/// Paths where an encoded `;` is part of a name.
const NAMES: [&str; 3] = ["/api/a%3Bword", "/api/..a%3Bword", "/api/a%3B.."];

/// VERIFIES gateway:paths-match-after-decoding
#[test]
fn semicolon_in_a_path_is_refused() {
    let fx = Fixture::new();
    let server = demo_server();
    let demo = service(&fx, "demo", &server.url, "", PLAIN);
    fx.config(&demo.table);
    let _gateway = fx.gateway(&[demo.port]);

    for path in SEMICOLONS {
        get(demo.port, path).is(403).says(&["%3B"]);
    }
    get(demo.port, DOTS).is(403);
    assert_eq!(server.lines(), [""; 0]);

    for path in NAMES {
        server.forget();
        get(demo.port, path).is(200);
        assert_eq!(server.lines(), [format!("GET {path}")]);
    }
}

/// Paths that a slash, or a backslash that a service reads as one, hides from the
/// refusal of `/api/tokens/**`.
const SLASHES: [&str; 4] = [
    "/api//tokens/self",
    "/api%2Ftokens/self",
    "/api/x%2f..%2Ftokens/self",
    "/api/%5Ctokens/self",
];

/// A path that some services read with a slash in the place of the backslash.
const BACKSLASH: &str = "/api/a%5cb";

/// VERIFIES gateway:paths-match-after-decoding
#[test]
fn paths_match_after_decoding() {
    const ISSUES: &str = r#"
[[rules]]
action = "read"
methods = ["GET"]
path = "/projects/{project}/issues"
reason = "An issue is open"
"#;
    let fx = Fixture::new();
    let server = demo_server();
    let demo = service(&fx, "demo", &server.url, "", &format!("{DEMO}{ISSUES}"));
    fx.config(&format!(
        "{}{LISTED}[services.demo.projects.\"group/closed\"]\nallow.read = false\n",
        demo.table
    ));
    let _gateway = fx.gateway(&[demo.port]);

    for path in [
        "/api/x/%2e%2e/tokens/self",
        "/api/x/../tokens/self",
        "/api/./tokens/self",
        "/api/%74okens/self",
        "/api/x/%2E%2E/%74%6f%6Bens/self",
    ] {
        get(demo.port, path)
            .is(403)
            .says(&["A token belongs to the user"]);
    }
    get(demo.port, BACKSLASH).is(403);
    assert_eq!(server.lines(), [""; 0]);

    // The gateway sends the path that it matched.
    for path in ["/%61pi/x/../a", "//api///a"] {
        server.forget();
        get(demo.port, path).is(200);
        assert_eq!(server.lines(), ["GET /api/a"], "{path}");
    }
    server.forget();
    for path in SLASHES {
        get(demo.port, path).is(403);
    }
    assert_eq!(server.lines(), [""; 0]);
    // A sign that cannot stand in a path as it is goes out still encoded.
    server.forget();
    get(demo.port, "/api/a%3Fb%25c%20d").is(200);
    assert_eq!(server.lines(), ["GET /api/a%3Fb%25c%20d"]);
    assert_eq!(server.seen()[0].query, "");
    // The gateway decodes a path one time.
    get(demo.port, "/api/%2574okens/self").is(200);
    // An encoded slash can stay in the name of a project.
    send_json(
        "POST",
        demo.port,
        "/api/projects/acme%2Ffoo/notes",
        &json!({}),
    )
    .is(200);
    let sent = server.lines().pop().expect("a request").to_lowercase();
    assert_eq!(sent, "post /api/projects/acme%2ffoo/notes");
    send_json(
        "POST",
        demo.port,
        "/api/projects/other%2Flib/notes",
        &json!({}),
    )
    .is(403)
    .says(&["other/lib"]);
    server.forget();
    get(demo.port, "/projects/group%2Fproject/issues").is(200);
    get(demo.port, "/projects/group%2Fclosed/issues").is(403);
    let lines = server.lines().join(" ").to_lowercase();
    assert_eq!(lines, "get /projects/group%2fproject/issues");
}

/// VERIFIES gateway:paths-match-after-decoding
#[test]
#[ignore = "proves that `service explain` reads a hidden path as the gateway does; needs `service explain`"]
fn explain_reads_a_path_as_the_gateway_does() {
    const RULES: &str = r#"
[[rules]]
action = "read"
methods = ["*"]
path = "/api/**"
reason = "All is open"

[[rules]]
action = "never"
methods = ["*"]
path = "/api/tokens/**"
reason = "A token belongs to the user"
"#;
    let fx = Fixture::new();
    let server = demo_server();
    let demo = service(&fx, "demo", &server.url, "", RULES);
    fx.config(&demo.table);
    let decided = |method: &str, path: &str| {
        let address = format!("{}{path}", server.url);
        let explain = ["service", "explain", method, &address, "--json"];
        fx.ab(&explain).go().json()["decision"].clone()
    };

    let others = ["/api/x/%2e%2e/tokens/self", BACKSLASH, DOTS];
    for path in SLASHES.iter().chain(&SEMICOLONS).chain(&others) {
        assert_eq!(decided("GET", path), "refuse", "{path}");
    }
    for path in NAMES.iter().chain(&["/api/a"]) {
        assert_eq!(decided("GET", path), "allow", "{path}");
    }
    // The form of a method counts too, because the rule allows each one.
    for (method, decision) in [
        ("TRACE", "refuse"),
        ("delete", "refuse"),
        ("DELETE", "allow"),
    ] {
        assert_eq!(decided(method, "/api/items"), decision, "{method}");
    }
    assert_eq!(server.lines(), [""; 0]);
}

/// Rules that read the body, beside an address that no rule reads.
const WORDS: &str = r#"
[[rules]]
action = "never"
methods = ["POST"]
path = "/api/reviews/*"
body = ["APPROVE"]
reason = "An approval is the user's"

[[rules]]
action = "notes"
methods = ["POST"]
path = "/api/reviews/{id}"
project = { lookup = { method = "GET", path = "/api/items/{id}", body = "", field = "project.name" } }
reason = "A review is daily work"

[[rules]]
action = "read"
methods = ["POST"]
path = "/api/files/**"
reason = "An upload is open here"
"#;

/// VERIFIES gateway:hidden-body-is-refused
#[test]
#[ignore = "proves that a packed, too large, or broken body is refused; needs the body checks of the gateway"]
fn hidden_body_is_refused() {
    let fx = Fixture::new();
    let server = demo_server();
    let demo = service(&fx, "demo", &server.url, "", &format!("{DEMO}{WORDS}"));
    fx.config(&format!("{}{LISTED}", demo.table));
    let _gateway = fx.gateway(&[demo.port]);
    let json = ("content-type", "application/json");
    let form = ("content-type", "application/x-www-form-urlencoded");
    let parts = ("content-type", "multipart/form-data; boundary=cut");
    let query = json!({ "query": "query { viewer { login } }" }).to_string();
    let ask = |headers: &[(&str, &str)], body: Vec<u8>| {
        send("POST", demo.port, "/graphql", headers, body)
    };
    let sized = |size: usize| {
        let mut body = query.clone().into_bytes();
        body.resize(size, b' ');
        body
    };

    let packed = [json, ("content-encoding", "gzip")];
    let text = ask(&packed, query.clone().into()).is(403).text();
    let text = text.to_lowercase();
    assert!(
        text.contains("compress") || text.contains("gzip"),
        "no word about the compression: {text}"
    );
    let text = ask(&[json], sized(8 * MIB + 1)).is(403).text();
    let text = text.to_lowercase();
    assert!(
        text.contains("limit") || text.contains("8 mib"),
        "no word about the limit: {text}"
    );
    for broken in [
        "{ \"query\": ",
        "no json",
        "{\"query\":\"query { a }\",\"query\":\"mutation { addNote }\"}",
        "{\"query\":\"mutation { addNote }\",\"query\":\"query { a }\"}",
        "{\"query\":\"query { a }\",\"variables\":\"{}\"}",
    ] {
        ask(&[json], broken.into()).is(403);
    }
    let mut bytes = query.clone().into_bytes();
    bytes.insert(12, 0xff);
    ask(&[json], bytes).is(403);
    ask(&[], query.clone().into()).is(403);
    ask(&[("content-type", "text/plain")], query.clone().into()).is(403);
    ask(&[parts], upload(0, "query").into()).is(403);
    assert_eq!(server.lines(), [""; 0]);
    // The largest body that the gateway reads arrives as it is.
    ask(&[json], sized(8 * MIB)).is(200);
    assert!(
        server.seen()[0].body == sized(8 * MIB),
        "another body arrived"
    );

    // A word counts in the decoded body and in the query, in a name or a value.
    let review = |kind: (&str, &str), query: &str, body: &str| {
        let path = format!("/api/reviews/7{query}");
        send("POST", demo.port, &path, &[kind], body.to_owned())
    };
    let plain = "{\"event\":  \"COMMENT\", \"body\": \"\\u0061pprove\"}";
    server.forget();
    review(json, "", plain).is(200);
    assert_eq!(server.seen().pop().expect("a request").text(), plain);
    review(form, "?a=b", "event=approve").is(200);
    // A request with no body passes.
    send("POST", demo.port, "/api/reviews/7", &[], "").is(200);
    server.forget();
    for (kind, query, body) in [
        (json, "", "{\"event\":\"\\u0041PPROVE\"}"),
        (json, "", "{\"a\":[{\"x_APPROVE_x\":1}]}"),
        (form, "", "event=%41PPROVE"),
        (json, "?event=%41PPROVE", "{}"),
        (json, "?a=%zz", "{}"),
        (json, "?a=%ff", "{}"),
        (parts, "", &upload(0, "event")),
    ] {
        let case = format!("{query} {body}");
        assert_eq!(review(kind, query, body).status, 403, "{case}");
        let lines = server.lines();
        assert!(!lines.iter().any(|line| line.starts_with("POST")), "{case}");
    }

    // On another address, only a form can hide something, and its size is free.
    let bytes = ("content-type", "application/octet-stream");
    for (kind, body) in [
        (bytes, "_method=delete ".repeat(MIB)),
        (parts, upload(20 * MIB, "text")),
    ] {
        server.forget();
        send("POST", demo.port, "/api/files/a", &[kind], body.clone()).is(200);
        assert!(server.seen()[0].text() == body, "another body arrived");
    }
}

/// VERIFIES gateway:hidden-body-is-refused
#[test]
#[ignore = "proves that a full disk ends only one upload and no file stays; needs the gateway to check large uploads on the disk"]
fn full_disk_ends_only_the_upload() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    let server = demo_server();
    let demo = service(&fx, "demo", &server.url, "", &format!("{DEMO}{WORDS}"));
    fx.config(&format!(
        "{}{LISTED}[jail]\nshow = [\"~/.local/state/\"]\n",
        demo.table
    ));
    let state = fx.mkdir("~/.local/state/agents-bunker");
    let state = state.to_str().expect("a path of text");
    let size = (4 * MIB).to_string();
    let disk = [
        "bwrap",
        "--dev-bind",
        "/",
        "/",
        "--size",
        &size,
        "--tmpfs",
        state,
        "--",
    ];
    let outer = disk.map(str::to_owned).to_vec();
    let _gateway = fx.gateway_with(fx.ab(&["gateway", "run"]).under(outer), &[demo.port]);
    let parts = ("content-type", "multipart/form-data; boundary=cut");
    let send = |size: usize| {
        let body = upload(size, "text");
        send("POST", demo.port, "/api/files/a", &[parts], body)
    };

    // The space of each upload is free again after it, also of a refused one.
    for _ in 0..3 {
        send(3 * MIB).is(200);
        server.forget();
        send(6 * MIB).is(507).says(&["disk"]);
        assert_eq!(server.lines(), [""; 0]);
        get(demo.port, "/api/a").is(200);
    }

    // With the real folder, an upload leaves no file, and the jail does not show
    // the place.
    let port = fx.port();
    fx.config(&format!(
        "{}{LISTED}[jail]\nshow = [\"~/.local/state/\"]\n",
        demo.table
            .replace(&demo.port.to_string(), &port.to_string())
    ));
    let _second = fx.gateway(&[port]);
    let body = upload(MIB, "text");
    crate::support::http::send("POST", port, "/api/files/a", &[parts], body).is(200);
    let place = fx.path("~/.local/state/agents-bunker/requests");
    let mode = place.metadata().expect("the folder").permissions().mode();
    assert_eq!(mode & 0o777, 0o700, "the mode of the folder");
    let left = fs::read_dir(&place).expect("the folder").count();
    assert_eq!(left, 0, "a file stays");
    let script = "test ! -e ~/.local/state/agents-bunker/requests";
    fx.jail(&project, script).go().exits(0);
}

/// VERIFIES gateway:refusal-names-its-reason
#[test]
#[ignore = "proves that a refused push names its setting and the next step; needs git through the gateway and `service explain`"]
fn refusal_names_its_reason() {
    let fx = Fixture::new();
    let forge = Forge::github(&fx);
    let clone = forge.clone(
        &fx,
        "acme/foo",
        "https://github.com/acme/foo.git",
        "~/Projects/foo",
    );
    fx.git(&clone, &["commit", "-q", "--allow-empty", "-m", "a change"]);
    fx.config(&format!(
        "{}push_help = \"Ask Ada to push the branch\"\n[services.github.projects.\"acme/foo\"]\n",
        forge.table
    ));
    let _gateway = fx.gateway(&[forge.port]);
    let before = forge.branch(&fx, "acme/foo", "main");

    let outcome = fx.jail(&clone, "git push origin HEAD:main").go();

    assert_ne!(outcome.code, 0, "the push passed: {outcome:#?}");
    outcome.stderr_says(&[
        "the gateway refused",
        "github",
        "the user's",
        "services.github.allow.push",
        "Ask Ada to push the branch",
    ]);
    assert_eq!(forge.branch(&fx, "acme/foo", "main"), before);

    // The command that looks up a refused request works as it stands there.
    let path = "/api/v3/repos/acme/foo/releases";
    let setting = "services.github.allow.releases";
    let reply = send_json("POST", forge.port, path, &json!({}));
    let text = reply.is(403).says(&[setting]).json();
    let text = text["message"].as_str().expect("a message").to_owned();
    let (_, line) = text
        .split_once("agents-bunker service explain ")
        .unwrap_or_else(|| panic!("no command in {text}"));
    let ends = ['`', '"', ')', '.'];
    let words = line.split_whitespace().take(2);
    let words: Vec<&str> = words.map(|word| word.trim_matches(ends)).collect();
    assert_eq!(words[0], "POST", "{text}");
    assert!(words[1].contains("acme/foo/releases"), "{text}");
    let explain = [&["service", "explain"], &words[..], &["--json"]].concat();
    let object = fx.ab(&explain).go().json();
    assert_eq!(object["decision"], "refuse", "{object:#}");
    assert_eq!(object["setting"], setting, "{object:#}");
}

/// VERIFIES gateway:refusal-has-the-form-of-the-client
#[test]
#[ignore = "proves that `gh` and git can read a refusal; needs refusals in the form of each client"]
fn refusal_has_the_form_of_the_client() {
    // A service with a git side answers JSON to an API request.
    let fx = Fixture::new();
    let forge = Forge::github(&fx);
    let clone = forge.clone(
        &fx,
        "acme/foo",
        "https://github.com/acme/foo.git",
        "~/Projects/foo",
    );
    let listed = format!("{}[services.github.projects.\"acme/foo\"]\n", forge.table);
    fx.config(&listed);
    let _gateway = fx.gateway(&[forge.port]);
    let outcome = fx
        .jail(&clone, "gh release create v1 --notes text --repo acme/foo")
        .go();
    assert_ne!(outcome.code, 0, "the release passed: {outcome:#?}");
    outcome.stderr_says(&["the gateway refused", "services.github.allow.releases"]);
    let push = "/acme/foo.git/info/refs?service=git-receive-pack";
    let reply = get(forge.port, push)
        .is(403)
        .says(&["the gateway refused", "services.github.allow.push"]);
    assert_eq!(reply.header("content-type"), "text/plain; charset=utf-8");
    assert_eq!(reply.text().trim_end().lines().count(), 1);

    // A service with no git side answers one line of text.
    let fx = Fixture::new();
    let server = demo_server();
    let demo = demo(&fx, &server);
    fx.config(&format!("{}{LISTED}", demo.table));
    let gateway = fx.gateway(&[demo.port]);
    let reply = send_json(
        "POST",
        demo.port,
        "/api/projects/acme/foo/commits",
        &json!({}),
    )
    .is(403);
    assert_eq!(reply.header("content-type"), "text/plain; charset=utf-8");
    assert_eq!(
        reply.text().trim_end(),
        "agents-bunker: the gateway refused this request, not demo: A push is the user's (services.demo.allow.push)"
    );

    drop(gateway);

    // The same service with a git side answers the same text in JSON.
    let git = service(
        &fx,
        "demo",
        &server.url,
        "",
        &format!("{DEMO}\n[git]\naddresses = [\"https://demo.example/\"]\n"),
    );
    fx.config(&format!("{}{LISTED}", git.table));
    let _gateway = fx.gateway(&[git.port]);
    let answer = send_json(
        "POST",
        git.port,
        "/api/projects/acme/foo/commits",
        &json!({}),
    )
    .is(403);
    assert_eq!(answer.header("content-type"), "application/json");
    assert_eq!(answer.json()["message"], reply.text().trim_end());
}

/// VERIFIES gateway:new-credential-needs-no-restart
#[test]
fn new_credential_needs_no_restart() {
    let fx = Fixture::new();
    let server = demo_server();
    let demo = demo(&fx, &server);
    fx.config(&demo.table);
    let mut gateway = fx.gateway(&[demo.port]);
    get(demo.port, "/api/a").is(200);

    let next = fx.secret("next");
    fx.write("secrets/demo", &format!("{next}\n"));
    get(demo.port, "/api/b").is(200);

    let used: Vec<String> = server
        .seen()
        .iter()
        .map(|seen| seen.header("authorization"))
        .collect();
    assert_eq!(
        used,
        [format!("Bearer {}", demo.token), format!("Bearer {next}")]
    );
    assert_eq!(gateway.process.ended(), None);
}

/// VERIFIES gateway:gateway-keeps-no-record-of-requests
#[test]
#[ignore = "proves that the log holds no text of a request or an answer; needs the storage services in the gateway"]
fn gateway_keeps_no_record_of_requests() {
    const PART: &str = "marked-answer-body ";
    let fx = Fixture::new();
    let answer = |status| Answer::text(status, PART).with("x-answer", "marked-answer-header");
    let up = Server::start(move |_| answer(200));
    let silent = Server::start(|_| Answer::HangUp);
    let broken = Broken::start(
        "x-answer: marked-answer-header\r\n",
        PART,
        "marked-request-body",
    );
    let closed = format!("http://127.0.0.1:{}", fx.port());
    // Each service has its credential in a header of its own name.
    let mut tables = String::new();
    let mut ports = Vec::new();
    let mut tokens = Vec::new();
    for (name, url) in [
        ("up", &up.url),
        ("silent", &silent.url),
        ("closed", &closed),
        ("broken", &broken.url),
    ] {
        let service = service(&fx, name, url, "", DEMO);
        let file = format!("~/.config/agents-bunker/services/{name}.toml");
        let text = fx.read(&file).replace(
            "header = \"Authorization\"\nform = \"Bearer {token}\"",
            &format!("header = \"X-Of-{name}\"\nform = \"{{token}}\""),
        );
        assert!(text.contains("X-Of-"), "{text}");
        fx.write(&file, &text);
        tables.push_str(&service.table);
        writeln!(tables, "[services.{name}.projects.\"acme/foo\"]").expect("a text");
        ports.push(service.port);
        tokens.push(service.token);
    }
    // Another program holds the port of this service, so the log names the service.
    let blocked = service(&fx, "blocked", &up.url, "", DEMO);
    let _holds = TcpListener::bind(("127.0.0.2", blocked.port)).expect("a free port");
    tables.push_str(&blocked.table);
    // A storage service answers through a program that the gateway starts.
    let cloud = Server::start(move |seen| match seen.method.as_str() {
        "PROPFIND" => Answer::text(404, "nothing here"),
        "PUT" => answer(403),
        _ => Answer::text(201, ""),
    });
    fx.write(
        "~/.config/rclone/rclone.conf",
        &format!(
            "[cloud]\ntype = webdav\nurl = {}\nvendor = other\n",
            cloud.url
        ),
    );
    let (storage, table) = storage_table(&fx, "files", "cloud:", "encrypted = false\n");
    fx.config(&format!("{tables}{table}"));
    let [up_port, silent_port, closed_port, broken_port] = ports[..] else {
        panic!("four ports");
    };
    ports.push(storage);
    // The rule holds for each level of a line, whatever the caller asks for.
    let start = fx.ab(&["gateway", "run"]).env("RUST_LOG", "trace");
    let mut gateway = fx.gateway_with(start, &ports);

    let headers = [
        ("authorization", "marked-authorization"),
        ("cookie", "marked-cookie"),
        ("x-demo", "marked-request-header"),
        ("content-type", "application/json"),
    ];
    let body = json!({ "text": "marked-request-body" }).to_string();
    let notes = "/api/projects/acme/foo/notes";
    let post = |port, path| try_send("POST", port, path, &headers, body.clone());
    let status = |port, path| post(port, path).expect("an answer").status;
    let clean = |log: &str, case: &str| {
        for text in tokens.iter().map(String::as_str).chain(["marked-"]) {
            assert!(!log.contains(text), "{case}: the log holds {text}: {log}");
        }
    };

    assert_eq!(status(up_port, notes), 200);
    get(up_port, "/api/passed-with-no-record").is(200);
    assert_eq!(up.seen()[0].header("x-of-up"), tokens[0]);
    clean(&gateway.log(), "a request that passed");
    assert_eq!(status(up_port, "/api/projects/acme/foo/commits"), 403);
    clean(&gateway.log(), "a refused request");
    for (port, name) in [(closed_port, "closed"), (silent_port, "silent")] {
        assert_eq!(status(port, notes), 502, "{name}");
        clean(&gateway.log(), name);
    }
    assert_eq!(silent.seen()[0].header("x-of-silent"), tokens[1]);

    // The service closes the connection in the middle of its answer.
    let ended = |count: usize| {
        until(LIMIT, "the connection of the service ended", || {
            (broken.ended().len() >= count).then_some(())
        });
    };
    let _ = post(broken_port, notes);
    let _ = try_send("GET", broken_port, "/api/chunks", &headers, "");
    ended(2);
    clean(&gateway.log(), "a broken answer");

    // The client stops a download.
    let before = broken.ended().len();
    let mut client = connect(broken_port).expect("a connection");
    client.set_read_timeout(Some(LIMIT)).expect("a limit");
    write!(
        client,
        "GET /api/long HTTP/1.1\r\nhost: 127.0.0.2:{broken_port}\r\nx-demo: marked-request-header\r\n\r\n"
    )
    .expect("the gateway reads");
    read_until(&mut client, PART).expect("the start of the download");
    drop(client);
    ended(before + 1);
    clean(&gateway.log(), "a stopped download");
    for head in broken.ended() {
        assert!(head.contains(&tokens[3]), "no credential in {head}");
    }

    // The storage service refuses a file, and its answer has a text.
    let refused = dav("PUT", storage, "/file", "marked-request-body").status;
    assert!((400..600).contains(&refused), "the status is {refused}");
    assert!(
        cloud.lines().contains(&"PUT /file".to_owned()),
        "{:?}",
        cloud.lines()
    );
    clean(&gateway.log(), "a storage service with an error");

    // The end of the gateway completes the log.
    signal("TERM", gateway.process.0.id());
    gateway.process.wait(LIMIT);
    let log = gateway.log();
    assert!(log.contains("blocked"), "not the log of the gateway: {log}");
    clean(&log, "the whole log");
    assert!(
        !log.contains("passed-with-no-record"),
        "the log holds a request that passed: {log}"
    );
}

/// Sends a change of a setting in each form that a control address can have.
#[track_caller]
fn no_address_takes_a_change(port: u16, action: &str, value: bool) {
    let key = format!("services.demo.allow.{action}");
    let change = json!({ "services": { "demo": { "allow": { action: value } } }, "key": key, "value": value });
    for method in ["POST", "PUT", "PATCH", "DELETE"] {
        for path in [
            PROBE,
            "/__agents_bunker_config",
            "/__agents_bunker",
            "/config",
            "/reload",
        ] {
            let reply = send_json(method, port, path, &change);
            assert!(
                (400..500).contains(&reply.status),
                "{method} {path} gave {}",
                reply.status
            );
        }
    }
}

/// VERIFIES gateway:gateway-has-no-remote-control
#[test]
fn gateway_has_no_remote_control() {
    let fx = Fixture::new();
    let server = demo_server();
    let demo = service(&fx, "demo", &server.url, "", PLAIN);
    let file = fx.config(&demo.table);
    let before = fx.read(&file);
    fx.gateway_listens_only_on(&[(local(2), demo.port)]);
    let _gateway = fx.gateway(&[demo.port]);

    no_address_takes_a_change(demo.port, "read", false);
    assert_eq!(server.lines(), [""; 0]);

    let same = || {
        get(demo.port, "/api/a").status == 200
            && send("PUT", demo.port, "/admin", &[], "").status == 403
    };
    throughout(Duration::from_secs(1), "the decisions stay", same);
    assert_eq!(fx.read(&file), before);
}

/// VERIFIES gateway:gateway-has-no-remote-control
#[test]
fn session_changes_no_setting() {
    let fx = Fixture::new();
    let server = demo_server();
    let demo = demo(&fx, &server);
    let project = fx.repository("~/Projects/foo");
    let file = fx.config(&format!("{}{LISTED}", demo.table));
    let before = fx.read(&file);
    let _gateway = fx.gateway(&[demo.port]);

    no_address_takes_a_change(demo.port, "push", true);
    // No command in the jail changes a setting either.
    fx.jail(
        &project,
        "\"$AB\" config --set services.demo.allow.push=true",
    )
    .go()
    .exits(64);

    let push = || {
        send_json(
            "POST",
            demo.port,
            "/api/projects/acme/foo/commits",
            &json!({}),
        )
        .status
            == 403
    };
    throughout(Duration::from_secs(1), "the push stays refused", push);
    assert_eq!(fx.read(&file), before);
    assert_eq!(server.lines(), [""; 0]);
}

/// VERIFIES gateway:gateway-answers-its-own-probe
#[test]
#[ignore = "proves that the probe never reaches a service; needs the storage services in the gateway"]
fn gateway_answers_its_own_probe() {
    let fx = Fixture::new();
    let server = demo_server();
    let demo = demo(&fx, &server);
    let down = service(&fx, "down", "http://127.0.0.1:1", "", DEMO);
    let storage = Storage::new(&fx, "files");
    fx.config(&format!("{}{}{}", demo.table, down.table, storage.table));
    let _gateway = fx.gateway(&[demo.port, down.port, storage.port]);

    get(demo.port, PROBE)
        .is(403)
        .says(&["the gateway refused", "demo"]);
    get(down.port, PROBE)
        .is(403)
        .says(&["the gateway refused", "down"]);
    get(storage.port, PROBE).is(401);
    dav("GET", storage.port, PROBE, "")
        .is(403)
        .says(&["the gateway refused", "files"]);

    assert_eq!(server.lines(), [""; 0]);
}

/// VERIFIES gateway:one-port-serves-each-part-of-a-service
#[test]
#[ignore = "proves that one port serves the API and the git side of a service; needs several addresses for each service in the gateway"]
fn one_port_serves_each_part_of_a_service() {
    let fx = Fixture::new();
    let (pages, api) = (demo_server(), demo_server());
    let parts = format!(
        r#"{DEMO}
[[upstreams]]
path = "/api/v2/**"
url = "{api}"
strip = "/api/v2"
credential = {{ header = "X-Api-Key", form = "key {{token}}" }}

[[upstreams]]
path = "/api/special"
url = "{api}"
replace = {{ "/api/special" = "/other/place" }}

[[upstreams]]
path = "/**"
"#,
        api = api.url
    );
    let demo = service(&fx, "demo", &pages.url, "", &parts);
    fx.config(&demo.table);
    let gateway = fx.gateway(&[demo.port]);
    for path in ["/api/v2/user", "/api/special", "/api/page"] {
        get(demo.port, path).is(200);
    }
    assert_eq!(api.lines(), ["GET /user", "GET /other/place"]);
    assert_eq!(pages.lines(), ["GET /api/page"]);
    let own = &api.seen()[0];
    assert_eq!(own.header("x-api-key"), format!("key {}", demo.token));
    assert_eq!(own.header("authorization"), "");
    assert_eq!(
        pages.seen()[0].header("authorization"),
        format!("Bearer {}", demo.token)
    );
    drop(gateway);

    // The same holds for a real forge with two addresses.
    let forge = Forge::github(&fx);
    let clone = forge.clone(
        &fx,
        "acme/foo",
        "https://github.com/acme/foo.git",
        "~/Projects/foo",
    );
    fx.config(&forge.table);
    let _gateway = fx.gateway(&[forge.port]);
    fx.jail(&clone, "git fetch && gh api user").go().exits(0);
    assert!(
        forge.api.lines().contains(&"GET /user".to_owned()),
        "{:?}",
        forge.api.lines()
    );
    assert!(
        forge
            .web
            .lines()
            .contains(&"GET /acme/foo.git/info/refs".to_owned()),
        "{:?}",
        forge.web.lines()
    );
}

/// Sends one request to the socket `DEMO_SOCKET`, and prints the status and the
/// body of the answer.
const ASK: &str = r#"
import http.client, os, socket, sys

server = socket.socket(socket.AF_UNIX)
server.settimeout(20)
server.connect(os.environ["DEMO_SOCKET"])
connection = http.client.HTTPConnection(os.environ["DEMO_HOST"])
connection.sock = server
connection.request(sys.argv[1], sys.argv[2])
answer = connection.getresponse()
print(answer.status, answer.read().decode())
"#;

/// VERIFIES gateway:service-can-have-a-socket
#[test]
#[ignore = "proves that a session reaches a service on a socket, also after a restart; needs service sockets in the gateway"]
fn service_can_have_a_socket() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    fx.write(project.join("ask.py"), ASK);
    let server = demo_server();
    let env = "[session.env]\nDEMO_SOCKET = \"{gateway_socket}\"\nDEMO_HOST = \"{gateway_host}\"\n";
    let demo = service(
        &fx,
        "demo",
        &server.url,
        "socket = true",
        &format!("{DEMO}{env}"),
    );
    let quiet = service(&fx, "quiet", &server.url, "socket = true", DEMO);
    fx.config(&format!(
        "{}client_settings = false\n{}{LISTED}",
        quiet.table, demo.table
    ));
    let ports = [demo.port, quiet.port];
    let mut gateway = fx.gateway(&ports);
    let mut session = fx.session(&project);

    let write = "/api/projects/acme/foo/commits";
    // The gateway first ends by a signal of systemd, and then by a crash.
    for end in ["TERM", "KILL", ""] {
        server.forget();
        let (code, read) = session.run("python3 ask.py GET /api/items");
        assert_eq!((code, &read[..4]), (0, "200 "), "before {end:?}: {read}");
        assert!(read.contains("from the service"), "{read}");
        let (code, refused) = session.run(&format!("python3 ask.py POST {write}"));
        assert_eq!((code, &refused[..4]), (0, "403 "), "{refused}");
        assert!(refused.contains("services.demo.allow.push"), "{refused}");
        assert_eq!(server.lines(), ["GET /api/items"]);
        assert_eq!(
            server.seen()[0].header("authorization"),
            format!("Bearer {}", demo.token)
        );

        // The socket of the service with no client settings is not there. The
        // number of a file is the same on each path to it. `test` looks at the
        // file itself, because `-type` does not see one that hides another.
        let find = "find -L ~ /tmp /run \"$XDG_RUNTIME_DIR\" \"$(dirname \"$(readlink -f \"$DEMO_SOCKET\")\")\" -exec test -S {} \\; -exec stat -Lc %d:%i {} \\; | sort -u";
        let own = "stat -Lc %d:%i \"$DEMO_SOCKET\"";
        let find = format!("{}; {find}", stops_in_a_folder_of_the_host());
        assert_eq!(session.run(&find), session.run(own));

        if !end.is_empty() {
            signal(end, gateway.process.0.id());
            gateway.process.wait(LIMIT);
            gateway = fx.gateway(&ports);
        }
    }
}

/// VERIFIES gateway:body-can-name-the-project
#[test]
#[ignore = "proves that the project in a body counts for the permission; needs project names from a body or an id in the gateway"]
fn body_can_name_the_project() {
    let fx = Fixture::new();
    let server = demo_server();
    let demo = demo(&fx, &server);
    fx.config(&format!("{}{LISTED}", demo.table));
    let _gateway = fx.gateway(&[demo.port]);
    let mutation = |id: &str| {
        json!({ "query": "mutation($project: ID!) { addNote(input: { project: $project }) { id } }",
                "variables": { "project": id } })
    };
    let ask = |query: &str, variables: Value| {
        let body = json!({ "query": query, "variables": variables });
        send_json("POST", demo.port, "/graphql", &body)
    };
    let field = |name: &str| json!({ "target": { "project": name } });

    send_json("POST", demo.port, "/graphql", &mutation("7")).is(200);
    let seen = server.seen();
    assert_eq!(server.lines(), ["GET /api/items/7", "POST /graphql"]);
    assert_eq!(
        seen[0].header("authorization"),
        format!("Bearer {}", demo.token)
    );
    assert_eq!(
        serde_json::from_slice::<Value>(&seen[1].body).expect("the body"),
        mutation("7")
    );

    server.forget();
    send_json("POST", demo.port, "/graphql", &mutation("8"))
        .is(403)
        .says(&["other/lib"]);
    send_json("POST", demo.port, "/api/items/8/notes", &json!({}))
        .is(403)
        .says(&["other/lib"]);
    assert!(
        server.lines().iter().all(|line| line == "GET /api/items/8"),
        "{:?}",
        server.lines()
    );

    server.forget();
    send_json("POST", demo.port, "/api/notes", &field("other/lib")).is(403);
    assert_eq!(server.lines(), [""; 0]);
    send_json("POST", demo.port, "/api/notes", &field("acme/foo")).is(200);

    // Each change of a request counts by its own field, also under an alias, and
    // the whole input can be a variable.
    let two = "mutation($a: ID!, $b: ID!) { x: addNote(input: { project: $a }) { id } \
               y: addNote(input: { project: $b }) { id } }";
    let whole = "mutation($input: AddNoteInput!) { addNote(input: $input) { id } }";
    ask(two, json!({ "a": "7", "b": "7" })).is(200);
    ask(whole, json!({ "input": { "project": "7" } })).is(200);
    server.forget();
    for (a, b) in [("7", "8"), ("8", "7")] {
        ask(two, json!({ "a": a, "b": b }))
            .is(403)
            .says(&["other/lib"]);
    }

    // The gateway does not find the field, and says so.
    for (query, variables) in [
        (
            "mutation { addNote(input: { project: \"7\" }) { id } }",
            json!({}),
        ),
        (
            "mutation($project: ID! = \"7\") { addNote(input: { project: $project }) { id } }",
            json!({}),
        ),
        (whole, json!({ "input": { "text": "a" } })),
    ] {
        ask(query, variables)
            .is(403)
            .says(&["project", "variables"]);
    }
    send_json("POST", demo.port, "/api/notes", &json!({ "text": "a" }))
        .is(403)
        .says(&["target.project"]);
    let lines = server.lines();
    assert!(
        !lines.iter().any(|line| line.starts_with("POST")),
        "{lines:?}"
    );
}

/// Sends allowed queries that a service can read in another way. None of them
/// writes a line to the log, also where the second reading is a mutation.
fn two_readings_are_refused(port: u16) {
    let query = "query A { viewer { login } }";
    let change = "mutation A { archiveProject(id: 7) { id } }";
    let url = "/graphql?query=%7Bviewer%7Blogin%7D%7D";
    let refused = |path: &str, body: &str| {
        let json = [("content-type", "application/json")];
        let reply = send("POST", port, path, &json, body.to_owned());
        reply.is(403).text()
    };
    for (key, value) in [
        ("Query", json!(query)),
        ("QUERY", json!(change)),
        ("Variables", json!({ "project": "7" })),
        ("operationname", json!("A")),
    ] {
        let body = json!({ "query": query, key: value }).to_string();
        let in_url = format!("{url}&{key}=A");
        for text in [refused("/graphql", &body), refused(&in_url, "")] {
            assert!(text.contains(key), "no {key}: {text}");
        }
    }
    let body = json!({ "query": query }).to_string();
    for (name, value) in [
        ("query", "%7Bviewer%7Blogin%7D%7D"),
        ("query", "mutation%7BarchiveProject%7Bid%7D%7D"),
        ("variables", "%7B%7D"),
        ("operationName", "A"),
    ] {
        let text = refused(&format!("/graphql?{name}={value}"), &body);
        let place = text.to_lowercase().contains("url");
        assert!(text.contains(name) && place, "{name} in the URL: {text}");
    }
}

/// VERIFIES gateway:unnamed-mutation-is-refused
#[test]
#[ignore = "proves that a GraphQL change that no rule names is refused and logged; needs the GraphQL rules in the gateway"]
fn unnamed_mutation_is_refused() {
    let fx = Fixture::new();
    let server = demo_server();
    let demo = demo(&fx, &server);
    fx.config(&format!("{}{LISTED}", demo.table));
    let gateway = fx.gateway(&[demo.port]);
    let ask = |query: &str| {
        let body = json!({ "query": query, "variables": { "project": "7" }, "operationName": "A" });
        send_json("POST", demo.port, "/graphql", &body)
    };

    for query in [
        "query A { viewer { login } } mutation B { archiveProject(id: 7) { id } }",
        "mutation A { addNote(id: 7) { id } archiveProject(id: 7) { id } }",
        "mutation A { addNote: archiveProject(id: 7) { id } }",
        "mutation A { ...F } fragment F on Mutation { archiveProject(id: 7) { id } }",
    ] {
        ask(query).is(403).says(&["archiveProject"]);
    }
    assert!(
        !server.lines().contains(&"POST /graphql".to_owned()),
        "{:?}",
        server.lines()
    );

    ask("query A { viewer { login } }").is(200);
    let url = "/graphql?query=%7Bviewer%7Blogin%7D%7D";
    send("POST", demo.port, url, &[], "").is(200);
    server.forget();
    two_readings_are_refused(demo.port);
    assert_eq!(server.lines(), [""; 0]);

    // A probe, and a refusal for another reason, write no line. Then a request
    // with two such changes writes one for each.
    let archive = "mutation { archiveProject(id: 7) { id } }";
    let probe = json!({ "method": "POST", "path": "/graphql", "body": { "query": archive } });
    send_json("POST", demo.port, PROBE, &probe);
    get(demo.port, "/api/tokens/self").is(403);
    let wide = "a".repeat(70);
    let last = format!(
        "query A {{ viewer {{ login }} }} mutation B {{ note: closeProject(text: \"marked-text\") {{ id }} {wide} }}"
    );
    ask(&last).is(403).says(&["closeProject"]);
    let lines = || -> Vec<String> {
        let log = gateway.log();
        let named = log.lines().filter_map(|line| {
            let (_, rest) = line.split_once("unnamed mutation ")?;
            Some(rest.to_owned())
        });
        named.collect()
    };
    let archived = "demo archiveProject".to_owned();
    let mut expected = vec![archived; 4];
    expected.extend([
        "demo closeProject".to_owned(),
        format!("demo {}", &wide[..64]),
    ]);
    until(LIMIT, "the lines of the log", || {
        (lines().len() >= expected.len()).then_some(())
    });
    let mut found = lines();
    found.sort_unstable();
    expected.sort_unstable();
    assert_eq!(found, expected);
    for text in ["note", "marked-text", "viewer"] {
        assert!(!gateway.log().contains(text), "the log holds {text}");
    }
}

/// VERIFIES gateway:probe-tells-a-decision
#[test]
#[ignore = "proves that the probe tells a decision and forwards nothing; needs the decision probe of the gateway"]
fn probe_tells_a_decision() {
    let fx = Fixture::new();
    let server = demo_server();
    let demo = demo(&fx, &server);
    fx.config(&format!("{}{LISTED}", demo.table));
    let _gateway = fx.gateway(&[demo.port]);
    let ask = |method: &str, path: &str| {
        let request = json!({ "method": method, "path": path, "body": "{}" });
        send_json("POST", demo.port, PROBE, &request).is(200).json()
    };

    let push = ask("POST", "/api/projects/acme/foo/commits");
    let field = |name: &str| push[name].as_str().unwrap_or_default().to_owned();
    assert_eq!(
        (field("decision").as_str(), field("action").as_str()),
        ("refuse", "push")
    );
    assert_eq!(
        (field("setting").as_str(), field("level").as_str()),
        ("services.demo.allow.push", "default")
    );
    assert_eq!(
        (field("service").as_str(), field("project").as_str()),
        ("demo", "acme/foo")
    );
    assert_eq!(field("reason"), "A push is the user's");
    assert_eq!(push["rule"]["path"], "/api/projects/{project}/commits");
    assert_eq!(
        ask("POST", "/api/projects/acme/foo/notes")["decision"],
        "allow"
    );
    assert_eq!(server.lines(), [""; 0]);

    // A request with an id sends the one question about its project.
    assert_eq!(ask("POST", "/api/items/7/notes")["project"], "acme/foo");
    assert_eq!(server.lines(), ["GET /api/items/7"]);
}

/// VERIFIES gateway:service-that-is-down-gives-502
#[test]
fn service_that_is_down_gives_502() {
    let fx = Fixture::new();
    let silent = Server::start(|_| Answer::HangUp);
    let switch = Server::start(|_| Answer::text(101, ""));
    let late = Server::start(|_| {
        sleep(Duration::from_secs(12));
        Answer::text(200, "late")
    });
    let switches = service(&fx, "switch", &switch.url, "", PLAIN);
    let slow = service(&fx, "slow", &late.url, "", PLAIN);
    let hangs_up = service(&fx, "silent", &silent.url, "", PLAIN);
    let down = service(
        &fx,
        "down",
        &format!("http://127.0.0.1:{}", fx.port()),
        "",
        PLAIN,
    );
    fx.config(&format!(
        "{}{}{}{}",
        down.table, hangs_up.table, switches.table, slow.table
    ));
    let _gateway = fx.gateway(&[down.port, hangs_up.port, switches.port, slow.port]);

    for (port, name) in [
        (down.port, "down"),
        (hangs_up.port, "silent"),
        (switches.port, "switch"),
    ] {
        let start = Instant::now();
        get(port, "/api/a").is(502).says(&[name, "answer"]);
        assert!(start.elapsed() < Duration::from_secs(5), "{name} is late");
    }
    // The answer itself has no time limit.
    assert_eq!(get(slow.port, "/api/a").is(200).text(), "late");
    // The gateway itself still decides.
    get(down.port, "/admin").is(403);
}

/// VERIFIES gateway:service-that-is-down-gives-502
#[test]
fn service_that_is_silent_in_tls_gives_502() {
    let fx = Fixture::new();
    // The kernel takes the connection, and nobody reads it.
    let silent = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("a free port");
    let url = format!("https://{}", silent.local_addr().expect("an address"));
    let mute = service(&fx, "mute", &url, "", PLAIN);
    fx.config(&mute.table);
    let _gateway = fx.gateway(&[mute.port]);

    let start = Instant::now();
    get(mute.port, "/api/a").is(502).says(&["mute", "answer"]);
    assert!(start.elapsed() < Duration::from_secs(15), "the 502 is late");
}

/// Sends the bytes of a request, and returns the status with the whole answer.
#[track_caller]
fn exchange(port: u16, method: &[u8], target: &[u8], host: &[u8]) -> (u16, String) {
    let mut stream = connect(port).expect("a connection");
    stream.set_read_timeout(Some(LIMIT)).expect("a limit");
    let end = b"\r\nconnection: close\r\n\r\n";
    let request = [method, b" ", target, b" HTTP/1.1\r\nhost: ", host, end].concat();
    stream.write_all(&request).expect("the gateway reads");
    let mut answer = Vec::new();
    // A server that refuses a request can end the connection with a reset.
    if let Err(why) = stream.read_to_end(&mut answer) {
        assert_eq!(why.kind(), ErrorKind::ConnectionReset, "{why}");
    }
    let answer = String::from_utf8(answer).expect("an answer in UTF-8");
    let status = answer.split(' ').nth(1).and_then(|code| code.parse().ok());
    let status = status.unwrap_or_else(|| panic!("no status: {answer:?}"));
    (status, answer.replace("\r\n", "\n"))
}

/// Requires that a text of several lines holds no control character of a request.
/// Each line feed and each tab of a request stands before the word `forged`.
#[track_caller]
fn holds_no_control(text: &str) {
    let stray = |letter: char| letter.is_control() && !matches!(letter, '\n' | '\t');
    let forged = ["\nforged", "\tforged"]
        .iter()
        .any(|end| text.contains(end));
    assert!(
        !text.contains(stray) && !forged,
        "a control character: {text:?}"
    );
}

/// VERIFIES program:no-name-controls-the-terminal
#[test]
fn no_request_controls_the_terminal() {
    let fx = Fixture::new();
    let server = demo_server();
    let reason = "A token \\u001b\\u007f\\u009b\\nforged\\tforged belongs to the user";
    let rules = PLAIN.replace("A token belongs to the user", reason);
    let demo = service(&fx, "demo", &server.url, "", &rules);
    let closed = format!("http://127.0.0.1:{}", fx.port());
    let down = service(&fx, "down", &closed, "", PLAIN);
    fx.config(&format!("{}{}", demo.table, down.table));
    let mut gateway = fx.gateway(&[demo.port, down.port]);
    let own = b"127.0.0.2";

    // A path in its percent form is valid HTTP.
    let marks = "%1b%5b31m%7f%c2%9b%0aforged%0d%09forged";
    for (port, target, status) in [
        (demo.port, format!("/admin/{marks}"), 403),
        (demo.port, format!("/admin?a={marks}"), 403),
        (demo.port, format!("/api/tokens/{marks}"), 403),
        (down.port, format!("/api/{marks}"), 502),
    ] {
        let (found, answer) = exchange(port, b"GET", target.as_bytes(), own);
        assert_eq!(found, status, "{target}: {answer:?}");
        holds_no_control(&answer);
    }
    let (_, answer) = exchange(demo.port, b"GET", b"/api/tokens/self", own);
    assert!(
        answer.contains("A token ") && answer.contains(" belongs to the user"),
        "{answer:?}"
    );

    for mark in [&b"\x1b[31m"[..], b"\x7f", b"\xc2\x9b", b"\x9b", b"\tforged"] {
        let target = [b"/admin/", mark].concat();
        let host = [b"a", mark, b"b"].concat();
        let method = [b"GE", mark, b"T"].concat();
        for (method, target, host) in [
            (&b"GET"[..], &target[..], &own[..]),
            (b"GET", b"/admin", &host),
            (&method, b"/admin", own),
        ] {
            let (status, answer) = exchange(demo.port, method, target, host);
            // A request that is not valid HTTP can also get a 400.
            assert!(matches!(status, 400 | 403), "{mark:?}: {answer:?}");
            holds_no_control(&answer);
        }
    }

    assert_eq!(server.lines(), [""; 0]);
    signal("TERM", gateway.process.0.id());
    gateway.process.wait(LIMIT);
    holds_no_control(&gateway.log());
}

/// VERIFIES program:no-name-controls-the-terminal
#[test]
#[ignore = "proves that a refusal in JSON shows a control character in a visible form; needs the refusals in the form of the service"]
fn refusal_in_json_controls_no_terminal() {
    let fx = Fixture::new();
    let server = demo_server();
    let git = format!("{DEMO}\n[git]\naddresses = [\"https://demo.example/\"]\n");
    let demo = service(&fx, "demo", &server.url, "", &git);
    fx.config(&format!("{}{LISTED}", demo.table));
    let _gateway = fx.gateway(&[demo.port]);

    let project = "/api/projects/other%1b%7f%c2%9b%0aforged%09forged/notes";
    for path in [project, "/api/other%00", "/api/other%9b"] {
        let reply = send_json("POST", demo.port, path, &json!({})).is(403);

        holds_no_control(&reply.text());
        // The visible form stays after a client decoded the answer.
        let object = reply.json();
        let message = object["message"].as_str().expect("a message");
        assert!(message.contains("other"), "{message:?}");
        assert!(!message.contains(char::is_control), "{message:?}");
    }
}
