//! The tests of `SPEC-answers.md`.

use std::fs;
use std::io::Write as _;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use serde_json::json;

use crate::support::broken::Broken;
use crate::support::fixture::Gateway;
use crate::support::forge::{Forge, carries};
use crate::support::http::{
    Answer, LATE, Seen, Server, connect, get, send, try_send, until_closed,
};
use crate::support::issuer::{APP, app_key};
use crate::support::process::{LIMIT, throughout};
use crate::support::secure::StorageHost;
use crate::support::service::{DEMO, service, token_file};
use crate::support::{Fixture, until};

/// VERIFIES answers:redirect-is-followed-on-the-host
#[test]
#[ignore = "proves that a storage host gets no token of the forge; needs redirects in the gateway and the shipped GitHub file for `gh`"]
fn redirect_is_followed_on_the_host() {
    let fx = Fixture::new();
    let content = "a release file\n".repeat(20_000);
    let storage = StorageHost::start(&fx, &content);
    let open = Server::start(|_| Answer::text(200, "a file with no protection"));
    let secure_file = format!("{}/file?signature=1", storage.url);
    // Another host than the `127.0.0.1` of the forge, on both addresses.
    let open_file = format!("http://localhost:{}/file", open.port);
    let silent_file = format!("https://localhost:{}/file", fx.port());

    let locations = [secure_file.clone(), open_file, silent_file];
    let github = Forge::github_with(&fx, move |seen| {
        let assets = "/repos/acme/foo/releases/assets";
        let asset = |id: u32, name: &str| {
            json!({ "id": id, "name": name, "size": 300_000, "state": "uploaded",
                    "url": format!("https://api.github.com{assets}/{id}") })
        };
        let to = |url: &str| Some(Answer::text(302, "").with("location", url));
        match seen.line().as_str() {
            "GET /repos/acme/foo/releases/tags/v1" => Some(Answer::json(
                200,
                &json!({ "id": 1, "tag_name": "v1", "name": "v1", "draft": false,
                         "assets": [asset(8, "file.tar")] }),
            )),
            line if line == format!("GET {assets}/8") => to(&locations[0]),
            line if line == format!("GET {assets}/9") => to(&locations[1]),
            line if line == format!("GET {assets}/10") => to(&locations[2]),
            _ => None,
        }
    });
    // A service whose credential has a header of its own, and one that follows
    // no redirect.
    let location = secure_file.clone();
    let plain = Server::start(move |_| Answer::text(302, "").with("location", &location));
    let keyed = service(&fx, "keyed", &plain.url, "follow_redirects = true", DEMO);
    let file = "~/.config/agents-bunker/services/keyed.toml";
    let text = fx.read(file).replace("\"Authorization\"", "\"X-Demo-Key\"");
    fx.write(file, &text);
    let still = service(&fx, "still", &plain.url, "", DEMO);
    fx.config(&format!("{}{}{}", github.table, keyed.table, still.table));
    let clone = github.clone(
        &fx,
        "acme/foo",
        "https://github.com/acme/foo.git",
        "~/Projects/foo",
    );
    let start = fx
        .ab(&["gateway", "run"])
        .env("SSL_CERT_FILE", &storage.authority);
    let _gateway = fx.gateway_with(start, &[github.port, keyed.port, still.port]);

    fx.jail(&clone, "gh release download v1 -R acme/foo")
        .go()
        .exits(0);
    assert!(
        fx.read(clone.join("file.tar")) == content,
        "the file is not whole"
    );

    let reply = get(keyed.port, "/api/file").is(200);
    assert!(reply.text() == content, "the file is not whole");
    let sent = plain.seen()[0].header("x-demo-key");
    assert_eq!(sent, format!("Bearer {}", keyed.token));

    let seen = storage.seen();
    assert_eq!(seen.len(), 2, "{seen:?}");
    for (path, headers) in seen {
        assert_eq!(path, "/file?signature=1");
        for text in [
            github.token.as_str(),
            &keyed.token,
            "authorization",
            "x-demo-key",
        ] {
            let found = headers.to_lowercase().contains(&text.to_lowercase());
            assert!(!found, "the storage host received {text}: {headers}");
        }
    }

    // One address is not `https`, and no host answers at the other one.
    for id in [9, 10] {
        let asset = format!("/api/v3/repos/acme/foo/releases/assets/{id}");
        get(github.port, &asset).is(502).says(&["github"]);
    }
    assert_eq!(open.lines(), [""; 0]);

    let reply = get(still.port, "/api/file").is(302);
    assert_eq!(reply.header("location"), secure_file);
}

/// A server whose answers name its own address, which it knows only after its
/// start.
fn server_with_address(answer: impl Fn(&str, &Seen) -> Answer + Send + Sync + 'static) -> Server {
    let address: Arc<OnceLock<String>> = Arc::default();
    let own = Arc::clone(&address);
    let server = Server::start(move |seen| answer(own.get().expect("the address"), seen));
    address.set(server.url.clone()).expect("one address");
    server
}

/// VERIFIES answers:next-page-stays-local
#[test]
#[ignore = "proves that the link to the next page points to the gateway; needs local page links and the shipped GitLab file"]
fn next_page_stays_local() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    let (token, source) = token_file(&fx, "gitlab");
    let server = server_with_address(move |own, seen| {
        let list = format!("{own}/api/v4/projects");
        if !carries(seen, &token) {
            return Answer::json(401, &json!({ "message": "no valid token" }));
        }
        if seen.query.contains("page=2") {
            return Answer::json(200, &json!([{ "id": 2, "name": "second-page" }]));
        }
        let link = format!(
            "<{list}?page=2>; rel=\"next\", <{list}?page=1>; rel=\"first\", <https://docs.example/api>; rel=\"help\""
        );
        let page = json!([{ "id": 1, "name": "first-page", "web_url": list }]);
        Answer::json(200, &page)
            .with("link", &link)
            .with("x-list", &list)
    });
    let port = fx.port();
    // The local path of this part differs from its path on the service.
    let second = server_with_address(|own, _| {
        Answer::text(200, "a page").with("link", &format!("<{own}/list?page=2>; rel=\"next\""))
    });
    let upstream = format!(
        "{DEMO}\n[[upstreams]]\npath = \"/api/v2/**\"\nurl = \"{}\"\nstrip = \"/api/v2\"\n\n[[upstreams]]\npath = \"/**\"\n",
        second.url
    );
    let closed = format!("http://127.0.0.1:{}", fx.port());
    let demo = service(&fx, "demo", &closed, "", &upstream);
    fx.config(&format!(
        "[services.gitlab]\nurl = \"{}\"\nport = {port}\ntoken = {source}\n{}",
        server.url, demo.table
    ));
    let _gateway = fx.gateway(&[port, demo.port]);

    fx.jail(&project, "glab api --paginate projects")
        .go()
        .exits(0)
        .says(&["first-page", "second-page"]);
    let pages: Vec<bool> = server
        .seen()
        .iter()
        .filter(|seen| seen.path == "/api/v4/projects")
        .map(|seen| seen.query.contains("page=2"))
        .collect();
    assert_eq!(pages, [false, true]);

    let reply = get(port, "/api/v4/projects").is(200);
    let local = format!("http://127.0.0.2:{port}/api/v4/projects");
    assert_eq!(
        reply.header("link"),
        format!(
            "<{local}?page=2>; rel=\"next\", <{local}?page=1>; rel=\"first\", <https://docs.example/api>; rel=\"help\""
        )
    );
    let list = format!("{}/api/v4/projects", server.url);
    assert_eq!(reply.header("x-list"), list);
    assert_eq!(reply.json()[0]["web_url"], list);

    let link = get(demo.port, "/api/v2/list").is(200).header("link");
    let start = format!("<http://127.0.0.2:{}", demo.port);
    let path = link
        .strip_prefix(&start)
        .and_then(|rest| rest.split_once('>'));
    let (path, _) = path.unwrap_or_else(|| panic!("no local address: {link}"));
    get(demo.port, path).is(200);
    let seen = second.seen();
    let end = seen.last().expect("a request");
    assert_eq!((end.path.as_str(), end.query.as_str()), ("/list", "page=2"));
}

/// VERIFIES answers:broken-answer-stays-broken
#[test]
#[ignore = "proves that a cut answer never looks complete to the client; needs the gateway to pass long answers and follow redirects"]
fn broken_answer_stays_broken() {
    // Half of the body that the server announces, and the whole one.
    let half = "x".repeat(8192);
    let fx = Fixture::new();
    let broken = Broken::start("", &half, "");
    let whole = Broken::start("", &half.repeat(2), "");
    let storage = StorageHost::start(&fx, &half.repeat(100));
    let location = format!("{}/half", storage.url);
    let forge = Server::start(move |_| Answer::text(302, "").with("location", &location));
    let one = service(&fx, "one", &broken.url, "", DEMO);
    let two = service(&fx, "two", &whole.url, "", DEMO);
    let three = service(&fx, "three", &forge.url, "follow_redirects = true", DEMO);
    fx.config(&format!("{}{}{}", one.table, two.table, three.table));
    let start = fx
        .ab(&["gateway", "run"])
        .env("SSL_CERT_FILE", &storage.authority);
    let _gateway = fx.gateway_with(start, &[one.port, two.port, three.port]);

    let file = get(two.port, "/api/file").is(200);
    assert_eq!(file.body.len(), 16384);

    for (port, path, case) in [
        (one.port, "/api/file", "half of a known length"),
        (one.port, "/api/chunks", "half of a chunk"),
        // The one chunk is whole, and the last chunk is missing.
        (two.port, "/api/chunks", "no last chunk"),
        (
            three.port,
            "/api/file",
            "half of a file of the storage host",
        ),
    ] {
        match try_send("GET", port, path, &[], "") {
            Err(why) => assert_ne!(why, LATE, "{case}: the connection stays open"),
            Ok(reply) => panic!(
                "{case}: a complete answer with status {} and {} bytes",
                reply.status,
                reply.body.len()
            ),
        }
    }
    assert_eq!(storage.seen().len(), 1);

    // The service answered both requests above, and gets no other one.
    until(LIMIT, "both connections ended", || {
        (whole.ended().len() == 2).then_some(())
    });
    let old = format!(
        "GET /api/file HTTP/1.0\r\nHost: 127.0.0.2:{}\r\n\r\n",
        two.port
    );
    let answer = until_closed(two.port, old.as_bytes());
    let status = answer.split(' ').nth(1);
    assert!(
        status == Some("403") && answer.contains("HTTP/1.0"),
        "{answer}"
    );
    // The start of HTTP/2, its settings, and the same `GET`.
    let mut client = connect(two.port).expect("a connection");
    let http2 = b"PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n\0\0\0\x04\0\0\0\0\0\
        \0\0\x18\x01\x05\0\0\0\x01\x82\x86\x04\x09/api/file\x01\x09127.0.0.2";
    client.write_all(http2).expect("the gateway reads");
    throughout(
        Duration::from_secs(2),
        "nothing reaches the service",
        || whole.ended().len() == 2,
    );
}

/// A read of each file of a `StorageHost`.
const FILES: &str = r#"
[[rules]]
action = "read"
methods = ["GET"]
path = "/file/**"
reason = "A file is open"
"#;

/// VERIFIES answers:untrusted-server-gets-no-request
#[test]
fn server_with_an_own_authority_gets_the_request() {
    let fx = Fixture::new();
    let server = StorageHost::start(&fx, "from the service");
    let demo = service(&fx, "demo", &server.url, "", FILES);
    fx.config(&demo.table);
    // Each file of the folder counts, with any name.
    let folder = fx.mkdir("authorities");
    fs::copy(&server.authority, folder.join("own.pem")).expect("a copy");

    for (count, (variable, place)) in [
        ("SSL_CERT_FILE", &server.authority),
        ("SSL_CERT_DIR", &folder),
    ]
    .into_iter()
    .enumerate()
    {
        let start = fx.ab(&["gateway", "run"]).env(variable, place);
        let _gateway = fx.gateway_with(start, &[demo.port]);
        let dummy = [("authorization", "Bearer dummy")];
        let reply = send("GET", demo.port, "/file/one", &dummy, "").is(200);
        assert_eq!(reply.text(), "from the service");
        let seen = server.seen();
        assert_eq!(seen.len(), count + 1, "{variable}");
        let (path, headers) = &seen[count];
        assert_eq!(path, "/file/one");
        let credential = format!("Bearer {}", demo.token);
        assert!(headers.contains(&credential), "no credential");
        assert!(!headers.contains("dummy"), "the one of the client");
    }

    // With both variables, the authorities of both count.
    let other = StorageHost::start(&fx, "from the other service");
    let second = service(&fx, "second", &other.url, "", FILES);
    fx.config(&format!("{}{}", demo.table, second.table));
    let folder = fx.mkdir("other-authorities");
    fs::copy(&other.authority, folder.join("own.pem")).expect("a copy");
    let start = fx
        .ab(&["gateway", "run"])
        .env("SSL_CERT_FILE", &server.authority)
        .env("SSL_CERT_DIR", &folder);
    let _gateway = fx.gateway_with(start, &[demo.port, second.port]);
    for (port, text) in [
        (demo.port, "from the service"),
        (second.port, "from the other service"),
    ] {
        assert_eq!(get(port, "/file/one").is(200).text(), text);
    }
}

/// VERIFIES answers:untrusted-server-gets-no-request
#[test]
fn untrusted_server_gets_no_request() {
    let fx = Fixture::new();
    let (servers, _gateway) = untrusted_servers(&fx);
    for (port, name, server) in &servers {
        get(*port, "/file/one").is(502).says(&[name, "certificate"]);
        server.got_nothing();
    }
}

/// VERIFIES answers:untrusted-server-gets-no-request
#[test]
#[ignore = "proves that the test of a service names a certificate that nobody trusts; needs `service test`"]
fn service_test_names_an_untrusted_certificate() {
    let fx = Fixture::new();
    let (servers, _gateway) = untrusted_servers(&fx);
    for (_, name, server) in &servers {
        fx.ab(&["service", "test", name])
            .go()
            .exits(69)
            .says(&[name, "certificate"]);
        server.got_nothing();
    }
}

/// Starts a gateway with two services whose certificates count for nothing. It
/// trusts the authority of the second server only, and the certificate of that one
/// is for another name.
fn untrusted_servers(fx: &Fixture) -> ([(u16, &'static str, StorageHost); 2], Gateway) {
    let unknown = StorageHost::start(fx, "a file");
    let renamed = StorageHost::with_name(fx, "a file", "other.example");
    let first = service(fx, "first", &unknown.url, "", FILES);
    let second = service(fx, "second", &renamed.url, "", FILES);
    // The request of `service test` is an allowed one too.
    for name in ["first", "second"] {
        let file = format!("~/.config/agents-bunker/services/{name}.toml");
        let text = fx.read(&file).replace("/api/ping", "/file/one");
        fx.write(&file, &text);
    }
    fx.config(&format!("{}{}", first.table, second.table));
    let start = fx
        .ab(&["gateway", "run"])
        .env("SSL_CERT_FILE", &renamed.authority);
    let gateway = fx.gateway_with(start, &[first.port, second.port]);
    let servers = [
        (first.port, "first", unknown),
        (second.port, "second", renamed),
    ];
    (servers, gateway)
}

/// VERIFIES answers:untrusted-server-gets-no-request
#[test]
#[ignore = "proves that a renewal sends no secret to a server that nobody trusts; needs the renewal of tokens"]
fn renewal_sends_no_secret_to_an_untrusted_server() {
    let fx = Fixture::new();
    let server = StorageHost::start(&fx, "{}");
    let body = format!(
        "[credential.renew]\nmethod = \"signed-exchange\"\nurl = \"{}/file/token\"\nissuer = \"{{settings.app}}\"\nevery = \"45m\"\ntoken_field = \"token\"\n{FILES}",
        server.url
    );
    let port = service(&fx, "signs", &server.url, "settings = [\"app\"]", &body).port;
    let (key, _) = app_key(&fx);
    fx.config(&format!(
        "[services.signs]\nport = {port}\nsigning_key = {{ file = \"{key}\" }}\nsettings.app = \"{APP}\"\n"
    ));

    // The request that the key signs is the secret. It goes out at the start.
    let _gateway = fx.gateway(&[port]);
    server.got_nothing();
    // The service has no token then.
    get(port, "/file/one").is(503);
    server.got_nothing();
}

/// VERIFIES answers:answer-carries-no-login
#[test]
fn answer_carries_no_login() {
    const LOGINS: [(&str, &str); 5] = [
        ("Set-Cookie", "session=one; Path=/"),
        ("Set-Cookie", "again=two; Path=/"),
        ("Set-Cookie2", "old=three; Path=/"),
        ("X-Token", "a new token"),
        ("X-Renewed", "a newer token"),
    ];
    const KEPT: [(&str, &str); 2] = [("X-Other", "stays"), ("Authentication-Info", "stays")];
    let fx = Fixture::new();
    let server = Server::start(|_| {
        let answer = Answer::text(200, "a file");
        let headers = LOGINS.iter().chain(&KEPT);
        headers.fold(answer, |answer, (name, value)| answer.with(name, value))
    });
    // The second service takes its own credential in a cookie.
    let [token, cookie] = [
        ("token", "header = \"X-Token\"\nremove = [\"X-Renewed\"]"),
        ("cookie", "header = \"Cookie\""),
    ]
    .map(|(name, header)| {
        let service = service(&fx, name, &server.url, "", FILES);
        let file = format!("~/.config/agents-bunker/services/{name}.toml");
        let text = fx.read(&file);
        fx.write(&file, &text.replace("header = \"Authorization\"", header));
        service
    });
    fx.config(&format!("{}{}", token.table, cookie.table));
    let _gateway = fx.gateway(&[token.port, cookie.port]);
    let read = |port: u16| send("GET", port, "/file/one", &[("Cookie", "a=b")], "").is(200);

    for _ in 0..2 {
        let reply = read(token.port);
        for (name, _) in LOGINS {
            assert_eq!(reply.header(name), "", "{name}");
        }
        for (name, value) in KEPT {
            assert_eq!(reply.header(name), value, "{name}");
        }
    }
    read(cookie.port);
    let seen = server.seen();
    assert_eq!(seen.len(), 3);
    for seen in &seen[..2] {
        assert_eq!(seen.header("cookie"), "");
        assert_eq!(seen.header("x-token"), format!("Bearer {}", token.token));
    }
    assert_eq!(seen[2].header("cookie"), format!("Bearer {}", cookie.token));
}
