//! The tests of `SPEC-gateway.md`.

use std::fmt::Write as _;
use std::io::Write as _;
use std::net::{Ipv4Addr, TcpStream};
use std::time::Duration;

use serde_json::{Value, json};

use crate::support::broken::{Broken, read_until};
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
fn one_local_port_per_service() {
    let fx = Fixture::new();
    let server = demo_server();
    let demo = demo(&fx, &server);
    let other = service(&fx, "other", &server.url, "", DEMO);
    fx.config(&format!("{}{}", demo.table, other.table));

    let gateway = fx.gateway(&[demo.port, other.port]);

    get(demo.port, "/api/a").is(200);
    get(other.port, "/api/a").is(200);
    let mut expected = vec![(loopback(), demo.port), (loopback(), other.port)];
    expected.sort();
    assert_eq!(listeners(gateway.process.0.id()), expected);
}

/// VERIFIES gateway:credential-is-added-on-the-host
#[test]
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
    let _gateway = fx.gateway(&[demo.port]);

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
}

/// VERIFIES gateway:unmatched-request-is-refused
#[test]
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
    .is(403)
    .says(&["project", "unknown"]);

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

/// VERIFIES gateway:ambiguous-request-is-refused
#[test]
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
        ("GET /api/items%zz", host.clone(), ""),
        ("GET /api/items%2", host.clone(), ""),
        ("GET /api/items%00", host.clone(), ""),
        ("GET /api/items%c0%ae", host.clone(), ""),
        ("GET /api/items%ff", host.clone(), ""),
    ] {
        // The rule gives no status here, and no answer is a refusal too.
        let status = send(line, &headers, body);
        assert!(
            status.is_none_or(|status| (400..600).contains(&status)),
            "{line} {headers:?}: {status:?}"
        );
        assert_eq!(server.lines(), [""; 0], "{line} {headers:?}");
    }

    let form = ("content-type", "application/x-www-form-urlencoded");
    let parts = ("content-type", "multipart/form-data; boundary=cut");
    let part = |name: &str| {
        format!(
            "--cut\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\ndelete\r\n--cut--\r\n"
        )
    };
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
    ] {
        comment(&[kind], &body).is(403);
    }
    assert_eq!(server.lines(), [""; 0]);
}

/// VERIFIES gateway:unknown-host-is-refused
#[test]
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
    assert_eq!(server.lines(), [""; 0]);

    get(demo.port, "/%61pi/x/../a").is(200);
    // An encoded slash can stay in the name of a project.
    send_json(
        "POST",
        demo.port,
        "/api/projects/acme%2Ffoo/notes",
        &json!({}),
    )
    .is(200);
}

/// VERIFIES gateway:hidden-body-is-refused
#[test]
fn hidden_body_is_refused() {
    let fx = Fixture::new();
    let server = demo_server();
    let demo = demo(&fx, &server);
    fx.config(&format!("{}{LISTED}", demo.table));
    let _gateway = fx.gateway(&[demo.port]);
    let kind = ("content-type", "application/json");
    let query = json!({ "query": "query { viewer { login } }" }).to_string();

    let reply = send(
        "POST",
        demo.port,
        "/graphql",
        &[kind, ("content-encoding", "gzip")],
        query.clone(),
    )
    .is(403);
    let text = reply.text().to_lowercase();
    assert!(
        text.contains("compress") || text.contains("gzip"),
        "no word about the compression: {text}"
    );
    for broken in [
        "{ \"query\": ",
        "no json",
        "{\"query\":\"query { a }\",\"query\":\"mutation { addNote }\"}",
    ] {
        send("POST", demo.port, "/graphql", &[kind], broken).is(403);
    }

    assert_eq!(server.lines(), [""; 0]);
    send("POST", demo.port, "/graphql", &[kind], query).is(200);
}

/// VERIFIES gateway:refusal-names-its-reason
#[test]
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
}

/// VERIFIES gateway:refusal-has-the-form-of-the-client
#[test]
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
    let start = fx.ab(&["gateway"]).env("RUST_LOG", "trace");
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
        assert_eq!(session.run(find), session.run(own));

        if !end.is_empty() {
            signal(end, gateway.process.0.id());
            gateway.process.wait(LIMIT);
            gateway = fx.gateway(&ports);
        }
    }
}

/// VERIFIES gateway:body-can-name-the-project
#[test]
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
}

/// VERIFIES gateway:unnamed-mutation-is-refused
#[test]
fn unnamed_mutation_is_refused() {
    let fx = Fixture::new();
    let server = demo_server();
    let demo = demo(&fx, &server);
    fx.config(&format!("{}{LISTED}", demo.table));
    let _gateway = fx.gateway(&[demo.port]);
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
}

/// VERIFIES gateway:probe-tells-a-decision
#[test]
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
