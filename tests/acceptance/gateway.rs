//! The tests of `SPEC-gateway.md`.

use std::fmt::Write as _;
use std::fs;
use std::io::Write as _;
use std::net::{Ipv4Addr, TcpStream};
use std::os::unix::fs::PermissionsExt;
use std::time::Duration;

use serde_json::{Value, json};

use crate::support::broken::{Broken, read_until};
use crate::support::fixture::{base64_forms, listens, stops_in_a_folder_of_the_host};
use crate::support::forge::Forge;
use crate::support::http::{Answer, Server, get, send, send_bytes, send_json, try_send};
use crate::support::process::{LIMIT, listeners, loopback, signal, throughout};
use crate::support::service::{DEMO, demo, demo_server, service};
use crate::support::storage::{Storage, dav, storage_table};
use crate::support::{Fixture, until};

const PROBE: &str = "/__agents_bunker_probe";

/// Lists the projects that a write can reach.
const LISTED: &str = "[services.demo.projects.\"acme/foo\"]\n";

/// VERIFIES gateway:one-local-port-per-service
#[test]
#[ignore = "proves that each service has one local port, and that only one gateway runs; needs the gateway to serve several services and to refuse a second start"]
fn one_local_port_per_service() {
    let fx = Fixture::new();
    let server = demo_server();
    let demo = demo(&fx, &server);
    let other = service(&fx, "other", &server.url, "", DEMO);
    fx.config(&format!("{}{}", demo.table, other.table));

    let ports = [demo.port, other.port];
    let mut gateway = fx.gateway(&ports);

    get(demo.port, "/api/a").is(200);
    get(other.port, "/api/a").is(200);
    let mut expected = vec![(loopback(), demo.port), (loopback(), other.port)];
    expected.sort();
    assert_eq!(listeners(gateway.process.0.id()), expected);

    // A second gateway changes nothing, and says to use the first or to end it.
    // The path through a link leads to the same state folder.
    let link = fx.link(fx.path("~/.local/state"), "~/disk");
    let before = fx.home_state();
    let start = || fx.ab(&["gateway", "run"]);
    for second in [start(), start().env("XDG_STATE_HOME", &link)] {
        let second = second.go().exits(69);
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
    let _gateway = fx.gateway(&[demo.port]);

    fx.ab(&["gateway", "run"])
        .go()
        .exits(69)
        .stderr_says(&["agents-bunker gateway restart"]);
}

/// VERIFIES gateway:credential-is-added-on-the-host
#[test]
#[ignore = "proves that the service gets the real credential and the client never sees it; needs the gateway to add the credential"]
fn credential_is_added_on_the_host() {
    let fx = Fixture::new();
    let server = demo_server();
    let rules = DEMO.to_owned();
    let demo = service(&fx, "demo", &server.url, "", &rules);
    let file = "~/.config/agents-bunker/services/demo.toml";
    let text = fx
        .read(file)
        .replace("form = ", "remove = [\"X-Demo-Key\"]\nform = ");
    fx.write(file, &text);
    fx.config(&demo.table);
    let gateway = fx.gateway(&[demo.port]);

    let dummies = [
        ("authorization", "token dummy"),
        ("x-demo-key", "dummy"),
        ("x-kept", "kept"),
    ];
    let reply = send("GET", demo.port, "/api/a", &dummies, "").is(200);

    let seen = server.seen();
    assert_eq!(seen.len(), 1);
    let values: Vec<_> = seen[0].headers.get_all("authorization").iter().collect();
    assert_eq!(values, [format!("Bearer {}", demo.token).as_str()]);
    assert_eq!(
        (seen[0].header("x-demo-key"), seen[0].header("x-kept")),
        (String::new(), "kept".to_owned())
    );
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
    let sent = server.seen()[0].header("authorization");
    // The form in the test leaves out the last letters.
    let start = format!("Basic {}", forms[0]);
    let length = "Basic ".len() + pair.len().div_ceil(3) * 4;
    assert!(
        sent.starts_with(&start) && sent.len() == length,
        "the credential is {sent}"
    );
    let refused = send("GET", other, "/api/tokens/self", &dummies, "").is(403);
    let doctor = fx.ab(&["doctor", "tokens", "--json"]).go();
    signal("TERM", again.process.0.id());
    again.process.wait(LIMIT);
    let printed = format!("{reply:?}{refused:?}{doctor:?}{}", again.log());
    let printed = format!("{printed}{}{}", reply.text(), refused.text());
    for form in forms.iter().chain([&demo.token]) {
        assert!(!printed.contains(form.as_str()), "a message holds {form}");
    }
}

/// VERIFIES gateway:unmatched-request-is-refused
#[test]
#[ignore = "proves that a request that no rule allows never reaches the service; needs the rules of a service file in the gateway"]
fn unmatched_request_is_refused() {
    let fx = Fixture::new();
    let server = demo_server();
    let demo = demo(&fx, &server);
    fx.config(&format!("{}{LISTED}", demo.table));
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
}

/// VERIFIES gateway:refusal-wins
#[test]
#[ignore = "proves that a refusing rule wins over an allowing one; needs the rules of a service file in the gateway"]
fn refusal_wins() {
    let fx = Fixture::new();
    let server = demo_server();
    let demo = demo(&fx, &server);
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

/// VERIFIES gateway:ambiguous-request-is-refused
#[test]
#[ignore = "proves that a request with two readings never reaches the service; needs the checks of headers and forms in the gateway"]
fn ambiguous_request_is_refused() {
    let fx = Fixture::new();
    let server = demo_server();
    let demo = service(&fx, "demo", &server.url, "projects = false", COMMENTS);
    fx.config(&demo.table);
    let _gateway = fx.gateway(&[demo.port]);
    let own = format!("127.0.0.1:{}", demo.port);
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
        (
            post,
            with("Content-Length: 11\r\nTransfer-Encoding: chunked"),
            chunks,
        ),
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
#[ignore = "proves that a request for an unknown host name is refused; needs the host names of a service in the gateway"]
fn unknown_host_is_refused() {
    let fx = Fixture::new();
    let server = demo_server();
    let hosts = "hosts = { \"api.example.com\" = \"/api\" }";
    let demo = service(&fx, "demo", &server.url, hosts, DEMO);
    fx.config(&demo.table);
    let _gateway = fx.gateway(&[demo.port]);
    let read = |host: &str, path: &str| send("GET", demo.port, path, &[("host", host)], "");

    // The port and the case of a name do not count. The path of the other name
    // gets the start that the file gives.
    for (host, path) in [
        ("127.0.0.1", "/api/items"),
        ("LocalHost:1", "/api/items"),
        ("api.example.com", "/items"),
        ("API.example.com:443", "/items"),
    ] {
        server.forget();
        read(host, path).is(200);
        assert_eq!(server.lines(), ["GET /api/items"], "{host}");
    }

    server.forget();
    for host in [
        "other.example.com",
        "127.0.0.1.example.com",
        "more.api.example.com",
    ] {
        for path in ["/api/items", "/items"] {
            read(host, path).is(403);
        }
    }
    assert_eq!(server.lines(), [""; 0]);
}

/// VERIFIES gateway:paths-match-after-decoding
#[test]
#[ignore = "proves that an encoded or indirect path cannot avoid a rule; needs the path rules in the gateway and `service explain`"]
fn paths_match_after_decoding() {
    let fx = Fixture::new();
    let server = demo_server();
    let demo = demo(&fx, &server);
    fx.config(&format!("{}{LISTED}", demo.table));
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
    // A service can drop the part of a segment from the `;` on.
    let cut = [
        "/api/x/%2e%2e;word/tokens/self",
        "/api/x/..;/a",
        "/api/x/.%2e%3Bword/a",
        "/api/.;word/a",
        "/api/x%2f..;word%2Fa",
    ];
    for path in cut {
        get(demo.port, path).is(403);
    }
    assert_eq!(server.lines(), [""; 0]);

    let explained = |address: &str| {
        let explain = ["service", "explain", "GET", address, "--json"];
        fx.ab(&explain).go().json()["decision"].clone()
    };
    // The gateway sends the path that it matched, and `service explain` reads a
    // path in the same way.
    for path in ["/%61pi/x/../a", "//api///a"] {
        server.forget();
        get(demo.port, path).is(200);
        assert_eq!(server.lines(), ["GET /api/a"], "{path}");
    }
    server.forget();
    for path in [
        "/api//tokens/self",
        "/api%2Ftokens/self",
        "/api/x%2f..%2Ftokens/self",
    ] {
        get(demo.port, path).is(403);
        let address = format!("{}{path}", server.url);
        assert_eq!(explained(&address), "refuse", "{path}");
    }
    for path in cut {
        let address = format!("{}{path}", server.url);
        assert_eq!(explained(&address), "refuse", "{path}");
    }
    assert_eq!(server.lines(), [""; 0]);
    // Another segment with a `;` has one reading.
    for path in ["/api/a;word", "/api/..a;word", "/api/a;.."] {
        get(demo.port, path).is(200);
    }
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
#[ignore = "proves that a new token in the file works with no restart; needs the gateway to read a changed token"]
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
    let mut client = TcpStream::connect((Ipv4Addr::LOCALHOST, broken_port)).expect("a connection");
    client.set_read_timeout(Some(LIMIT)).expect("a limit");
    write!(
        client,
        "GET /api/long HTTP/1.1\r\nhost: 127.0.0.1:{broken_port}\r\nx-demo: marked-request-header\r\n\r\n"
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
    assert!(!log.is_empty(), "the gateway does not log its start");
    clean(&log, "the whole log");
    assert!(
        !log.contains("passed-with-no-record"),
        "the log holds a request that passed: {log}"
    );
}

/// VERIFIES gateway:gateway-has-no-remote-control
#[test]
#[ignore = "proves that no request and no command in the jail changes a permission; needs the gateway to answer requests"]
fn gateway_has_no_remote_control() {
    let fx = Fixture::new();
    let server = demo_server();
    let demo = demo(&fx, &server);
    let project = fx.repository("~/Projects/foo");
    let file = fx.config(&format!("{}{LISTED}", demo.table));
    let before = fx.read(&file);
    let gateway = fx.gateway(&[demo.port]);

    assert_eq!(listeners(gateway.process.0.id()), [(loopback(), demo.port)]);
    let change = json!({ "services": { "demo": { "allow": { "push": true } } }, "key": "services.demo.allow.push", "value": true });
    for method in ["POST", "PUT", "PATCH", "DELETE"] {
        for path in [
            PROBE,
            "/__agents_bunker_config",
            "/__agents_bunker",
            "/config",
            "/reload",
        ] {
            let reply = send_json(method, demo.port, path, &change);
            assert!(
                (400..500).contains(&reply.status),
                "{method} {path} gave {}",
                reply.status
            );
        }
    }
    // No signal and no command in the jail changes a setting either.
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
#[ignore = "proves that a service that does not answer gives 502 with its name; needs the gateway to forward requests"]
fn service_that_is_down_gives_502() {
    let fx = Fixture::new();
    let silent = Server::start(|_| Answer::HangUp);
    let hangs_up = service(&fx, "silent", &silent.url, "", DEMO);
    let down = service(
        &fx,
        "down",
        &format!("http://127.0.0.1:{}", fx.port()),
        "",
        DEMO,
    );
    fx.config(&format!("{}{}", down.table, hangs_up.table));
    let _gateway = fx.gateway(&[down.port, hangs_up.port]);

    get(down.port, "/api/a").is(502).says(&["down"]);
    get(hangs_up.port, "/api/a").is(502).says(&["silent"]);
    // The gateway itself still decides.
    get(down.port, "/admin").is(403);
}
