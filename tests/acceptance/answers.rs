//! The tests of `SPEC-answers.md`.

use std::io::Write as _;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use serde_json::json;

use crate::support::broken::Broken;
use crate::support::forge::{Forge, carries};
use crate::support::http::{Answer, LATE, Seen, Server, connect, get, try_send, until_closed};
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
