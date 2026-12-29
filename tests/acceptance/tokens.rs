//! The tests of `SPEC-tokens.md`.

use std::collections::BTreeSet;
use std::fs::{self, Permissions};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::Path;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use serde_json::Value;

use crate::support::Fixture;
use crate::support::fixture::{Outcome, RAN, RUNS};
use crate::support::forge::{Forge, carries};
use crate::support::http::{Answer, Seen, Server, get};
use crate::support::issuer::{APP, Issuer, moment_after};
use crate::support::process::{LIMIT, descendants, process_file, throughout, until};
use crate::support::service::{DEMO, demo_server, service, token_file};
use crate::support::ssh::make_key;
use crate::support::storage::{RCLONE, Storage};
use crate::support::terminal::Terminal;

/// The folder of the stored tokens.
const STORE: &str = "~/.local/state/agents-bunker/tokens";

/// A service of the issuer with the port and the name, which renews its token
/// by `method`.
fn renewed(fx: &Fixture, issuer: &Issuer, name: &str, method: &str, every: &str) -> u16 {
    let more = if method == "rotate" {
        format!("url = \"{}/rotate\"\n", issuer.server.url)
    } else {
        format!(
            "url = \"{}/exchange\"\nissuer = \"{{settings.app}}\"\n",
            issuer.server.url
        )
    };
    let body = format!(
        "[credential.renew]\nmethod = \"{method}\"\nevery = \"{every}\"\ntoken_field = \"token\"\nexpiry_field = \"expires_at\"\n{more}\n{DEMO}"
    );
    let head = if method == "rotate" {
        ""
    } else {
        "settings = [\"app\"]"
    };
    service(fx, name, &issuer.server.url, head, &body).port
}

/// The table of a service that signs its requests.
fn app_table(name: &str, port: u16, key: &str) -> String {
    format!(
        "[services.{name}]\nport = {port}\nsigning_key = {{ file = \"{key}\" }}\nsettings.app = \"{APP}\"\n"
    )
}

fn rotate_table(name: &str, port: u16) -> String {
    format!("[services.{name}]\nport = {port}\nrotate = true\n")
}

fn set_token(fx: &Fixture, more: &[&str], token: &str) -> Outcome {
    let args = [&["setup", "token", "demo"], more].concat();
    fx.ab(&args).stdin(&format!("{token}\n")).go()
}

/// Waits until a request passes with another token than `old`, because the first
/// renewal can end after the gateway listens.
fn wait_for_new_token(issuer: &Issuer, port: u16, old: &str) {
    until(LIMIT, "a new token is in use", || {
        let passed = get(port, "/api/a").status == 200;
        let seen = issuer.server.seen();
        let last = seen.iter().rfind(|seen| seen.method == "GET")?;
        (passed && !carries(last, old)).then_some(())
    });
}

fn mode(path: &Path) -> u32 {
    fs::metadata(path)
        .expect("the path exists")
        .permissions()
        .mode()
        & 0o777
}

/// The checks of `doctor tokens`.
fn checks(fx: &Fixture) -> Vec<Value> {
    let report = fx.ab(&["doctor", "tokens", "--json"]).go().json();
    report["checks"].as_array().expect("the checks").clone()
}

/// VERIFIES tokens:secret-has-a-source
#[test]
fn secret_has_a_source() {
    let fx = Fixture::new();
    let server = demo_server();
    let demo = service(&fx, "demo", &server.url, "", DEMO);
    let file = fx.path("secrets/demo");
    let show = format!("cat {}", file.display());
    // The first line is the secret.
    fx.write(&file, &format!("{}\nnot the token\n", demo.token));
    let source = |source: &str| {
        fx.config(&format!(
            "[services.demo]\nport = {}\ntoken = {{ {source} }}\n",
            demo.port
        ));
        fx.gateway(&[demo.port])
    };

    for text in [
        format!("file = \"{}\"", file.display()),
        format!("command = \"{show}\""),
        format!("command = \"printf %s \\\"$({show} | head -n 1)\\\"\""),
    ] {
        let _gateway = source(&text);
        server.forget();
        get(demo.port, "/api/a").is(200);
        let seen = server.seen();
        assert_eq!(
            seen[0].header("authorization"),
            format!("Bearer {}", demo.token),
            "{text}"
        );
    }

    server.forget();
    for text in [
        format!("command = \"read -r answer && {show}\""),
        format!("command = \"{show}; exit 1\""),
        // Longer than 30 seconds.
        format!("command = \"sleep 36; {show}\""),
    ] {
        let _gateway = source(&text);
        get(demo.port, "/api/a").is(503);
        assert_eq!(server.lines(), [""; 0], "{text}");
    }

    // The command gives a new token, and the service refuses the old one.
    let next = fx.secret("next");
    let valid = Arc::new(Mutex::new(demo.token));
    let current = Arc::clone(&valid);
    let strict = Server::start(move |seen| {
        let known = carries(seen, &current.lock().expect("the token"));
        Answer::text(if known { 200 } else { 401 }, "")
    });
    let port = service(&fx, "strict", &strict.url, "", DEMO).port;
    fx.config(&format!(
        "[services.strict]\nport = {port}\ntoken = {{ command = \"{show}\" }}\n"
    ));
    let _gateway = fx.gateway(&[port]);
    get(port, "/api/a").is(200);
    fx.write(&file, &format!("{next}\n"));
    *valid.lock().expect("the token") = next;
    get(port, "/api/a").is(401);
    get(port, "/api/a").is(200);

    // The password manager is locked until the user unlocks it.
    let unlocked = fx.path("unlocked");
    let _gateway = source(&format!(
        "command = \"test -e {} && {show}\"",
        unlocked.display()
    ));
    get(demo.port, "/api/a").is(503);
    fx.write(&unlocked, "");
    get(demo.port, "/api/a").is(200);
}

/// VERIFIES tokens:secret-file-is-hidden-in-the-jail
#[test]
fn secret_file_is_hidden_in_the_jail() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    let server = demo_server();
    // The file of the last service does not exist at the start.
    let tables = ["one", "two", "later"].map(|name| {
        let port = service(&fx, name, &server.url, "", DEMO).port;
        format!("[services.{name}]\nport = {port}\ntoken = {{ file = \"~/secrets/{name}\" }}\n")
    });
    fx.write("~/secrets/one", &format!("{}\n", fx.secret("one")));
    fx.write("~/secrets/real", &format!("{}\n", fx.secret("two")));
    fx.link("real", "~/secrets/two");
    fx.write("~/secrets/key", &format!("{}\n", fx.secret("key")));
    fx.write("~/secrets/open", "open\n");
    let third = "[services.three]\ntemplate = \"git\"\nurl = \"ssh://git@git.example\"\nkey = \"~/secrets/key\"\n";
    fx.config(&format!(
        "[jail]\nshow = [\"~/secrets/\", \"~/secrets/*\"]\n{}{third}",
        tables.concat()
    ));

    let outcome = fx
        .jail(
            &project,
            "cd ~/secrets; for name in one two real key open; do echo \"$name\"; grep -E 'plante[d]|open' $name; done; true",
        )
        .go()
        .exits(0);

    assert_eq!(outcome.stdout, "one\ntwo\nreal\nkey\nopen\nopen\n");
    assert_eq!(
        fx.can(
            &project,
            &["grep -q . ~/secrets/one", "grep -q . ~/secrets/open"]
        ),
        [false, true]
    );

    // During the session, a process of the host replaces each file, and creates
    // the one that did not exist.
    let mut session = fx.session(&project);
    let names = ["one", "real", "key", "later"];
    for name in names {
        fx.replace(
            format!("~/secrets/{name}"),
            &format!("{}\n", fx.secret(name)),
        );
    }
    fx.follow(&project, &mut session);
    for name in ["one", "two", "real", "key", "later"] {
        assert!(
            !session.can(&format!("grep -q . ~/secrets/{name}")),
            "the session shows the new {name}"
        );
    }
    assert!(session.can("grep -q open ~/secrets/open"));
    drop(session);

    // A command could move a file that stands in a folder of the host
    // that it can write.
    let other = fx.repository("~/Projects/bar");
    fx.write("~/work/token", &format!("{}\n", fx.secret("work")));
    fx.write(project.join("token"), &format!("{}\n", fx.secret("own")));
    let port = service(&fx, "one", &server.url, "", DEMO).port;
    let token =
        |file: &str| format!("[services.one]\nport = {port}\ntoken = {{ file = \"{file}\" }}\n");
    let key = "[services.three]\ntemplate = \"git\"\nurl = \"ssh://git@git.example\"\nkey = \"~/work/token\"\n";
    let work = "[jail]\nwrite = [\"~/work/\"]\n";
    for (config, folder) in [
        (format!("{work}{}", token("~/work/token")), "/work"),
        (format!("{work}{key}"), "/work"),
        (token("~/Projects/foo/token"), "/Projects/foo"),
    ] {
        fx.config(&config);
        let outcome = fx.jail(&project, RUNS).go().exits(78).never_says(&[RAN]);
        outcome.names_file_and_folder(folder, "token");
    }
    // The home folder of the jail and a hidden folder are no folders of the host,
    // so a secret there does not stop the start.
    let private = "[jail]\nwrite = [\"~/work/\"]\nshow = [\"!~/work/box/\"]\n";
    for (list, file) in [("", "~/token"), (private, "~/work/box/token")] {
        fx.write(file, &format!("{}\n", fx.secret("home")));
        fx.config(&format!("{list}{}", token(file)));
        let read = format!("{RUNS}; ! grep -q . {file} 2>/dev/null");
        let outcome = fx.jail(&project, &read).go().exits(0);
        assert_eq!(outcome.stdout.trim_end(), RAN, "{file}");
    }
    // Another project cannot write the folder.
    fx.config(&token("~/Projects/foo/token"));
    let read = ["grep -q . ~/Projects/foo/token"];
    assert_eq!(fx.can(&other, &read), [false]);
}

/// VERIFIES tokens:secret-file-is-hidden-in-the-jail
#[test]
fn list_that_names_a_secret_stops_the_start() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    let server = demo_server();
    let port = service(&fx, "one", &server.url, "", DEMO).port;
    let table = format!("[services.one]\nport = {port}\ntoken = {{ file = \"~/secrets/one\" }}\n");
    fx.write("~/secrets/one", &format!("{}\n", fx.secret("one")));
    for list in ["show", "write"] {
        fx.config(&format!("[jail]\n{list} = [\"~/secrets/one\"]\n{table}"));
        let outcome = fx.jail(&project, RUNS).go().exits(78).never_says(&[RAN]);
        outcome.stderr_says(&["/secrets/one", &format!("jail.{list}")]);
        // The same holds for a list of a tool file.
        fx.catalog(
            "tools/demo",
            &format!("description = \"A tool\"\nkind = \"tool\"\n{list} = [\"~/secrets/one\"]\n"),
        );
        fx.config(&format!("tools = [\"demo\"]\n{table}"));
        let outcome = fx.jail(&project, RUNS).go().exits(78).never_says(&[RAN]);
        outcome.stderr_says(&["/secrets/one", "demo", list]);
    }

    // The folder comes during the session, and the next start hides the file.
    fx.config(&format!(
        "[jail]\nshow = [\"~/secrets/\"]\n{}",
        table.replace("secrets/one", "secrets/later/one")
    ));
    let mut session = fx.session(&project);
    assert!(session.can("test -d ~/secrets"), "the session ended");
    drop(session);
    fx.write("~/secrets/later/one", &format!("{}\n", fx.secret("later")));
    let read = ["grep -q . ~/secrets/later/one", "test -d ~/secrets/later"];
    assert_eq!(fx.can(&project, &read), [false, true]);
}

/// VERIFIES jail:user-extends-the-layout
/// VERIFIES tokens:secret-file-is-hidden-in-the-jail
#[test]
fn line_with_a_wildcard_opens_no_secret() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    let server = demo_server();
    let port = service(&fx, "one", &server.url, "", DEMO).port;
    let table =
        format!("[services.one]\nport = {port}\ntoken = {{ file = \"~/secrets/in/one\" }}\n");
    fx.write("~/secrets/in/one", &format!("{}\n", fx.secret("one")));
    fx.write("~/secrets/in/open", "open\n");

    // The line matches the folder of the file.
    for line in ["~/secrets/*/", "~/secrets/**/", "~/secrets/i?/"] {
        fx.config(&format!("[jail]\nshow = [\"{line}\"]\n{table}"));
        let read = [
            "grep -q open ~/secrets/in/open",
            "grep -q . ~/secrets/in/one",
        ];
        assert_eq!(fx.can(&project, &read), [true, false], "show: {line}");

        // A command could move the file in a folder that it can write.
        fx.config(&format!("[jail]\nwrite = [\"{line}\"]\n{table}"));
        let outcome = fx.jail(&project, RUNS).go().exits(78).never_says(&[RAN]);
        outcome.names_file_and_folder("/secrets/in", "one");
    }
    // The line matches the file, and only a line with no wildcard names it.
    for line in ["~/secrets/in/*", "~/secrets/in/o*"] {
        for (list, writes) in [("show", false), ("write", true)] {
            fx.config(&format!("[jail]\n{list} = [\"{line}\"]\n{table}"));
            let commands = [
                "grep -q open ~/secrets/in/open",
                "grep -q . ~/secrets/in/one",
                "echo more >> ~/secrets/in/open",
            ];
            let can = fx.can(&project, &commands);
            assert_eq!(can, [true, false, writes], "{list}: {line}");
        }
    }
    // The line matches the file too, in a folder that the session can write.
    fx.config(&format!(
        "[jail]\nwrite = [\"~/secrets/in/\", \"~/secrets/in/*\"]\n{table}"
    ));
    let outcome = fx.jail(&project, RUNS).go().exits(78).never_says(&[RAN]);
    outcome.stderr_says(&["/secrets/in/one"]);
}

/// VERIFIES tokens:secret-file-is-hidden-in-the-jail
#[test]
fn login_of_git_is_absent_or_stops_the_start() {
    let fx = Fixture::new();
    let dots = fx.repository("~/Projects/dotfiles");
    let project = fx.repository("~/Projects/foo");
    let login = || format!("https://ada:{}@example.com\n", fx.secret("git"));
    let git = "~/.config/git/credentials";
    let home = "~/.git-credentials";
    fx.write("~/.config/git/config", "[alias]\n\tst = status\n");
    let runs = || {
        let outcome = fx.jail(&project, RUNS).go().exits(0);
        assert_eq!(outcome.stdout.trim_end(), RAN);
    };
    let stops = |file: &str, folder: &str| {
        let outcome = fx.jail(&project, RUNS).go().exits(78).never_says(&[RAN]);
        outcome.stderr_says(&[&file[1..], folder, "move it out of this folder"]);
    };

    // The host replaces a file during the session, or creates it.
    for path in [git, home] {
        for exists in [true, false] {
            for config in ["", "[jail]\nshow = [\"~/.config/\"]\n"] {
                if path == git && exists && !config.is_empty() {
                    continue;
                }
                let _ = fs::remove_file(fx.path(path));
                let _ = fs::remove_file(fx.path(git));
                if exists {
                    fx.write(path, &login());
                }
                fx.config(config);
                let mut session = fx.session(&project);
                fx.replace(path, &login());
                fx.follow(&project, &mut session);
                let read = session.can(&format!("grep -q . {path}"));
                assert!(!read, "{path}, {exists}, {config:?}");
                assert!(session.can("grep -q status ~/.config/git/config"));
            }
        }
    }
    for path in [git, home] {
        let _ = fs::remove_file(fx.path(path));
    }
    runs_and_removes_nothing(&fx);

    // The session would see the file: through a link, also to nothing, and in a
    // folder that a list opens. An `!` line for the file changes nothing.
    fx.write(dots.join("login"), &login());
    for (path, open) in [(git, "~/.config"), (home, "~")] {
        for target in ["login", "none"] {
            fx.link(dots.join(target), path);
            for config in ["", &format!("[jail]\nshow = [\"!{path}\"]\n")] {
                fx.config(config);
                stops(path, "/Projects/dotfiles");
            }
        }
        fs::remove_file(fx.path(path)).expect("the link goes");
        fx.write(path, &login());
        fx.config("");
        runs();
        let folder = if open == "~" { "{home}" } else { open };
        fx.config(&format!("[jail]\nshow = [\"{folder}/\"]\n"));
        stops(path, "");
        // A list that names the file itself stands in the message too.
        fx.config(&format!("[jail]\nshow = [\"{path}\"]\n"));
        let outcome = fx.jail(&project, RUNS).go().exits(78).never_says(&[RAN]);
        outcome.stderr_says(&[&path[1..], "jail.show"]);
        fs::remove_file(fx.path(path)).expect("the login goes");
        // A missing file stops nothing.
        fx.config(&format!("[jail]\nshow = [\"{folder}/\"]\n"));
        runs();
        // A link to a place that the session does not see is allowed.
        fx.config("");
        fx.write("store/login", &login());
        fx.link(fx.path("store/login"), path);
        runs();
        let read = format!("grep -q . {path}");
        assert_eq!(fx.can(&project, &[&read]), [false], "{path}");
        fs::remove_file(fx.path(path)).expect("the link goes");
    }

    // The git folder is a link into a folder that the session sees.
    fs::rename(fx.path("~/.config/git"), dots.join("git")).expect("a moved folder");
    fx.link(dots.join("git"), "~/.config/git");
    runs();
    fx.write(dots.join("git/credentials"), &login());
    stops(git, "/Projects/dotfiles/git");
}

/// The git folder is a real folder in a repository that the session writes.
fn runs_and_removes_nothing(fx: &Fixture) {
    let project = fx.path("~/Projects/foo");
    let folder = fx.path("~/.config");
    fx.git(&folder, &["init", "-q"]);
    // The settings are a link to a place that no session can write.
    let config = folder.join("git/config");
    let settings = fx.read(&config);
    fs::remove_file(&config).expect("the file goes");
    fx.link(fx.write("store/config", &settings), &config);
    fx.write("~/.config/git/work.inc", "[alias]\n\tco = checkout\n");
    fx.config("[jail]\nwrite = [\"~/.config/\"]\n");
    let commit = |more: &str| {
        fx.config(&format!("[jail]\nwrite = [\"~/.config/\"]\n{more}"));
        fx.git(&folder, &["add", "."]);
        fx.git(&folder, &["commit", "-q", "-m", "settings"]);
        let status = fx.ab(&[
            "run",
            "--",
            "git",
            "-C",
            folder.to_str().unwrap(),
            "status",
            "--short",
        ]);
        status.dir(&project).go().exits(0).stdout
    };
    let deleted = |text: &str| {
        text.lines()
            .any(|line| line.trim_start().starts_with('D') && line.ends_with("git/work.inc"))
    };
    let first = commit("");
    assert!(deleted(&first), "{first}");
    let second = commit("show = [\"~/.config/git/work.inc\"]\n");
    assert!(!second.contains("work.inc"), "{second}");
    // The link stays the same link, so git sees no change of it.
    assert!(!format!("{first}{second}").contains("git/config"));
    fs::remove_file(&config).expect("the link goes");
    fx.write(&config, &settings);
    fs::remove_dir_all(folder.join(".git")).expect("no repository");
    fs::remove_file(folder.join("git/work.inc")).expect("the file goes");
    fx.config("");
}

/// VERIFIES tokens:service-with-no-token-says-so
#[test]
fn service_with_no_token_says_so() {
    let fx = Fixture::new();
    let gitlab = Forge::gitlab(&fx);
    let clone = gitlab.clone(
        &fx,
        "acme/foo",
        "https://gitlab.com/acme/foo.git",
        "~/Projects/foo",
    );
    let server = demo_server();
    let demo = service(&fx, "demo", &server.url, "", DEMO);
    fx.write("secrets/demo", "");
    fx.config(&format!(
        "{}{}",
        rotate_table("gitlab", gitlab.port),
        demo.table
    ));
    let _gateway = fx.gateway(&[gitlab.port, demo.port]);

    get(gitlab.port, "/api/v4/projects/acme%2Ffoo/issues")
        .is(503)
        .says(&["gitlab", "no token yet", "agents-bunker setup token gitlab"]);
    let list = fx.jail(&clone, "glab issue list").go();
    assert_ne!(list.code, 0, "{list:#?}");
    get(demo.port, "/api/a")
        .is(503)
        .says(&["demo", "no token yet"]);

    assert_eq!(gitlab.web.lines(), [""; 0]);
    assert_eq!(server.lines(), [""; 0]);

    // The diagnosis warns about the missing first token, and nothing fails.
    fx.config(&rotate_table("gitlab", gitlab.port));
    let checks = checks(&fx);
    let status = |id: &str| {
        let check = checks.iter().find(|check| check["id"] == id);
        check.map(|check| (check["status"].clone(), check.to_string()))
    };
    let (first, text) = status("first-token").expect("the check runs");
    assert_eq!(first, "warn", "{text}");
    assert!(text.contains("agents-bunker setup token gitlab"), "{text}");
    let present = status("token-present");
    assert!(
        present.is_none_or(|(status, _)| status == "pass"),
        "{checks:?}"
    );
    fx.ab(&["doctor", "tokens"]).go().exits(0);
}

/// VERIFIES tokens:plain-token-is-used-as-it-is
#[test]
fn plain_token_is_used_as_it_is() {
    let fx = Fixture::new();
    let issuer = Issuer::start(&fx, Duration::from_mins(10));
    let port = renewed(&fx, &issuer, "demo", "rotate", "1m");
    let (token, source) = token_file(&fx, "demo");
    issuer.accept(&token);
    let state = || {
        let about = fs::metadata(fx.path("secrets/demo")).expect("the file");
        (about.ino(), about.mtime_nsec(), fx.read("secrets/demo"))
    };
    let before = state();
    fx.config(&format!(
        "[services.demo]\nport = {port}\ntoken = {source}\n"
    ));

    // A renewal runs at each start of the gateway, where the user wants one.
    for _ in 0..2 {
        let _gateway = fx.gateway(&[port]);
        throughout(Duration::from_secs(1), "the token is in use", || {
            get(port, "/api/a").status == 200
        });
    }

    assert_eq!(issuer.requests(), 0);
    assert!(
        issuer
            .server
            .seen()
            .iter()
            .all(|seen| carries(seen, &token))
    );
    assert_eq!(state(), before);
    assert!(!fx.exists(format!("{STORE}/demo")));
}

/// VERIFIES tokens:first-token-is-set-once
#[test]
fn first_token_is_set_once() {
    let fx = Fixture::new();
    let issuer = Issuer::start(&fx, Duration::from_mins(10));
    let port = renewed(&fx, &issuer, "demo", "rotate", "7d");
    fx.config(&rotate_table("demo", port));
    let tokens = [1, 2, 3].map(|_| fx.secret("first"));
    for token in &tokens {
        issuer.accept(token);
    }
    // The setup gives the token of the user for the next one, and the gateway uses
    // only that one.
    let rotated = |token: &str| {
        let gave = |seen: &Seen| seen.path == "/rotate" && carries(seen, token);
        assert!(issuer.server.seen().iter().any(gave), "no rotation ran");
        issuer.server.forget();
        let _gateway = fx.gateway(&[port]);
        get(port, "/api/a").is(200);
        for seen in issuer.server.seen() {
            assert!(!carries(&seen, token), "the first token is still in use");
        }
    };

    set_token(&fx, &[], &tokens[0]).exits(0);
    let file = fx.read(format!("{STORE}/demo"));
    set_token(&fx, &[], &tokens[1])
        .exits(77)
        .stderr_says(&["--replace"]);
    assert_eq!(fx.read(format!("{STORE}/demo")), file);
    rotated(&tokens[0]);
    set_token(&fx, &["--replace"], &tokens[1]).exits(0);
    rotated(&tokens[1]);

    // The end of the test searches the output of the terminal for the token.
    let mut terminal = Terminal::start(&fx, &["setup", "token", "demo", "--replace"]);
    terminal.wait_for_no_echo();
    terminal.type_line(&tokens[2]);
    let (code, text) = terminal.end();
    assert_eq!(code, 0, "{text}");
    rotated(&tokens[2]);

    // The service refuses this one.
    let fx = Fixture::new();
    let issuer = Issuer::start(&fx, Duration::from_mins(10));
    let port = renewed(&fx, &issuer, "demo", "rotate", "7d");
    fx.config(&rotate_table("demo", port));
    let outcome = set_token(&fx, &[], &fx.secret("refused")).exits(69);
    outcome.stderr_says(&["demo", "refused", "token"]);
}

/// VERIFIES tokens:token-writes-are-atomic
#[test]
fn token_writes_are_atomic() {
    let fx = Fixture::new();
    let issuer = Issuer::start(&fx, Duration::from_mins(10));
    let port = renewed(&fx, &issuer, "demo", "rotate", "7d");
    fx.config(&rotate_table("demo", port));
    let tokens = [1, 2, 3].map(|_| fx.secret("first"));
    for token in &tokens {
        issuer.accept(token);
    }
    let file = fx.path(format!("{STORE}/demo"));
    let store = |script: &str, token: &str| {
        fx.start(&["sh", "-c", script])
            .stdin(&format!("{token}\n"))
            .go()
    };

    // The modes do not depend on the caller.
    store("umask 0; \"$AB\" setup token demo", &tokens[0]).exits(0);
    assert_eq!((mode(&file), mode(file.parent().unwrap())), (0o600, 0o700));
    let inode = |path: &Path| fs::metadata(path).expect("the file").ino();
    let first = inode(&file);
    // An open file shows a write in place.
    let mut open = fs::File::open(&file).expect("the file");
    let before = fs::read(&file).expect("the file");
    store("umask 0; \"$AB\" setup token demo --replace", &tokens[1]).exits(0);
    let mut old = Vec::new();
    std::io::Read::read_to_end(&mut open, &mut old).expect("the old file");
    assert_eq!(old, before);
    assert_ne!(inode(&file), first);
    assert_eq!(mode(&file), 0o600);

    // No file can grow, as on a full disk.
    let kept = fs::read(&file).expect("the file");
    let full = "ulimit -f 0; trap '' XFSZ; \"$AB\" setup token demo --replace";
    let outcome = store(full, &tokens[2]);
    assert!(
        ![0, 64, 126, 127].contains(&outcome.code) && !outcome.stderr.is_empty(),
        "the write did not fail: {outcome:#?}"
    );
    assert_eq!(fs::read(&file).expect("the file"), kept);
    issuer.server.forget();
    let _gateway = fx.gateway(&[port]);
    get(port, "/api/a").is(200);
    let lost = |seen: &Seen| carries(seen, &tokens[2]);
    assert!(!issuer.server.seen().iter().any(lost));
}

/// VERIFIES tokens:credential-is-in-no-process-list
#[test]
fn credential_is_in_no_process_list() {
    let fx = Fixture::new();
    let issuer = Issuer::start(&fx, Duration::from_mins(10));
    let app = renewed(&fx, &issuer, "app", "signed-exchange", "45m");
    let demo = renewed(&fx, &issuer, "demo", "rotate", "7d");
    let plain = renewed(&fx, &issuer, "plain", "rotate", "7d");
    let key = issuer.app_key(&fx);
    let (token, source) = token_file(&fx, "plain");
    issuer.accept(&token);
    fx.config(&format!(
        "{}{}[services.plain]\nport = {plain}\ntoken = {source}\n",
        app_table("app", app, &key),
        rotate_table("demo", demo)
    ));

    // Another process lists the processes for the whole time of the test: those
    // of the program, and each process that one of them started.
    let stop = Arc::new(AtomicBool::new(false));
    let watch = {
        let stop = Arc::clone(&stop);
        let own = process_file(std::process::id(), "environ");
        thread::spawn(move || {
            let mut lists = BTreeSet::new();
            while !stop.load(Ordering::Relaxed) {
                for pid in descendants() {
                    let [line, environment] =
                        ["cmdline", "environ"].map(|name| process_file(pid, name));
                    // Before it starts its program, a child is a copy of the test.
                    if environment != own {
                        lists.insert(format!("{line}{environment}"));
                    }
                }
            }
            lists.into_iter().collect::<Vec<_>>().join("\n")
        })
    };
    let first = fx.secret("first");
    issuer.accept(&first);
    set_token(&fx, &[], &first).exits(0);
    let before = issuer.requests();
    {
        let _gateway = fx.gateway(&[app, demo, plain]);
        wait_for_new_token(&issuer, app, &first);
        wait_for_new_token(&issuer, demo, &first);
        get(plain, "/api/a").is(200);
        until(LIMIT, "both renewals ran", || {
            (issuer.requests() == before + 2).then_some(())
        });
    }
    stop.store(true, Ordering::Relaxed);
    let lists = watch.join().expect("the lists");

    // The program printed nothing here, and the guard reads each output.
    assert!(lists.contains("gateway\n"), "no list shows the gateway");
    let lists = fx.write("lists", &lists);
    fx.start(&["cat", lists.to_str().unwrap()]).go().exits(0);
}

/// VERIFIES tokens:token-state-is-visible
#[test]
fn secret_file_of_others_is_named() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    let server = demo_server();
    let port = service(&fx, "demo", &server.url, "", DEMO).port;
    let storage = Storage::new(&fx, "vault");
    let target = fx.write("store/demo", &fx.secret("demo"));
    let link = fx.link(&target, "store/link");
    let key = make_key(&fx, "store/key", "");
    let rclone = fx.path(RCLONE);
    let table = |file: &Path| {
        format!(
            "[services.demo]\nport = {port}\ntoken = {{ file = \"{}\" }}\n\
             [services.work]\ntemplate = \"git\"\nurl = \"ssh://git@git.example\"\nkey = \"{}\"\n{}",
            file.display(),
            key.display(),
            storage.table
        )
    };
    let private = |path: &Path, bits: u32| {
        fs::set_permissions(path, Permissions::from_mode(bits)).expect("a mode");
    };
    let status = |id: &str| {
        let checks = checks(&fx);
        let check = checks.iter().find(|check| check["id"] == id);
        let check = check.unwrap_or_else(|| panic!("no {id}: {checks:?}"));
        (check["status"].clone(), check.to_string())
    };
    fx.config(&table(&link));
    // The name of a file and the names under which the output can show it.
    let files = [
        (&target, vec!["store/demo", "store/link"]),
        (&key, vec!["store/key"]),
        (&rclone, vec!["rclone.conf"]),
    ];
    for (file, _) in &files {
        private(file, 0o600);
    }
    assert_eq!(status("secret-files-private").0, "pass");
    for (file, names) in &files {
        for bits in [0o640, 0o604] {
            private(file, bits);
            let (state, text) = status("secret-files-private");
            assert_eq!(state, "fail", "{text}");
            assert!(text.contains("chmod go="), "{text}");
            for (_, others) in &files {
                let named = others.iter().any(|name| text.contains(name));
                assert_eq!(named, others == names, "{others:?} in {text}");
            }
            fx.ab(&["doctor", "tokens"])
                .go()
                .exits(78)
                .says(&["chmod go="]);
            // A session starts all the same.
            fx.jail(&project, RUNS).go().exits(0).says(&[RAN]);
        }
        private(file, 0o600);
    }

    // A file that is missing or that the program cannot read.
    assert_eq!(status("token-present").0, "pass");
    fx.config(&table(&fx.path("store/none")));
    let (state, text) = status("token-present");
    assert_eq!(state, "fail", "{text}");
    assert!(text.contains("store/none"), "{text}");
    fx.config(&table(&link));
    for (file, names) in &files[..2] {
        private(file, 0o000);
        let (state, text) = status("token-present");
        assert_eq!(state, "fail", "{text}");
        assert!(names.iter().any(|name| text.contains(name)), "{text}");
        private(file, 0o600);
    }
}

/// VERIFIES tokens:token-state-is-visible
#[test]
fn token_state_is_visible() {
    let fx = Fixture::new();
    let issuer = Issuer::start(&fx, Duration::from_hours(1));
    let app = renewed(&fx, &issuer, "signed", "signed-exchange", "45m");
    let demo = renewed(&fx, &issuer, "demo", "rotate", "7d");
    let plain = renewed(&fx, &issuer, "plain", "rotate", "7d");
    let key = issuer.app_key(&fx);
    let (token, source) = token_file(&fx, "plain");
    issuer.accept(&token);
    let day = |days: u32| {
        let ago = format!("-{days} days");
        let output = Command::new("date")
            .args(["-d", &ago, "+%Y-%m-%d"])
            .output();
        String::from_utf8(output.expect("date starts").stdout).expect("a day")
    };
    let configure = |days: u32| {
        fx.config(&format!(
            "{}key_created = {}\n{}[services.plain]\nport = {plain}\ntoken = {source}\n",
            app_table("signed", app, &key),
            day(days).trim(),
            rotate_table("demo", demo)
        ));
    };
    configure(400);
    let first = fx.secret("first");
    issuer.accept(&first);
    set_token(&fx, &[], &first).exits(0);
    let before = moment_after(Duration::from_hours(1));
    let _gateway = fx.gateway(&[app, demo, plain]);
    wait_for_new_token(&issuer, app, &first);
    wait_for_new_token(&issuer, demo, &first);
    let after = moment_after(Duration::from_hours(1));

    let text = fx.ab(&["doctor", "tokens"]).go().exits(0).stdout;
    let has = |words: &[&str]| {
        assert!(
            text.lines()
                .any(|line| words.iter().all(|word| line.contains(word))),
            "no line says {words:?}: {text}"
        );
    };
    has(&["signed", &key]);
    let words = |line: &str| {
        line.split(|letter: char| !letter.is_ascii_alphanumeric())
            .any(|word| word == "app")
    };
    assert!(
        text.lines()
            .any(|line| line.contains("signed") && words(line)),
        "no line names the kind: {text}"
    );
    has(&["plain", fx.path("secrets/plain").to_str().unwrap()]);
    // The two moments can be on two days.
    for name in ["signed", "demo"] {
        assert!(
            text.lines().any(|line| line.contains(name)
                && (line.contains(&before[..10]) || line.contains(&after[..10]))),
            "no expiry date of {name}: {text}"
        );
    }

    let expiry = || {
        let checks = checks(&fx);
        let check = checks.iter().find(|check| check["id"] == "token-expiry");
        let check = check.expect("the check runs");
        (check["status"].clone(), check["message"].to_string())
    };
    let (status, message) = expiry();
    assert_eq!(status, "warn", "{message}");
    assert!(message.contains("signed"), "{message}");
    configure(300);
    assert_eq!(expiry().0, "pass");
}

/// VERIFIES tokens:short-lived-token-is-renewed
#[test]
fn short_lived_token_is_renewed() {
    let fx = Fixture::new();
    // A token ends soon after the time of its renewal.
    let issuer = Issuer::start(&fx, Duration::from_secs(66));
    let app = renewed(&fx, &issuer, "app", "signed-exchange", "1m");
    let demo = renewed(&fx, &issuer, "demo", "rotate", "1m");
    let key = issuer.app_key(&fx);
    fx.config(&format!(
        "{}{}",
        app_table("app", app, &key),
        rotate_table("demo", demo)
    ));
    let first = fx.secret("first");
    issuer.accept(&first);
    set_token(&fx, &[], &first).exits(0);
    let before = issuer.requests();

    {
        let _gateway = fx.gateway(&[app, demo]);
        wait_for_new_token(&issuer, app, &first);
        throughout(Duration::from_secs(72), "each request passes", || {
            [app, demo]
                .iter()
                .all(|&port| get(port, "/api/a").status == 200)
        });
        // One renewal at the start, and one after a minute.
        assert_eq!(issuer.requests(), before + 4);
    }

    // The next start renews both, and no request waits for a minute.
    let _gateway = fx.gateway(&[app, demo]);
    until(LIMIT, "each token is new", || {
        (issuer.requests() == before + 6).then_some(())
    });
    get(app, "/api/a").is(200);
    get(demo, "/api/a").is(200);
}

/// VERIFIES tokens:failed-renewal-keeps-the-token
#[test]
fn failed_renewal_keeps_the_token() {
    let fx = Fixture::new();
    let lifetime = Duration::from_secs(45);
    let issuer = Issuer::start(&fx, lifetime);
    let port = renewed(&fx, &issuer, "demo", "rotate", "1m");
    fx.config(&rotate_table("demo", port));
    let first = fx.secret("first");
    issuer.accept(&first);
    set_token(&fx, &[], &first).exits(0);
    let stored = || fx.read(format!("{STORE}/demo"));
    let before = stored();
    let renewals = issuer.requests() + 1;
    let expiry = moment_after(lifetime);
    {
        let _gateway = fx.gateway(&[port]);
        wait_for_new_token(&issuer, port, &first);
        until(LIMIT, "the new token is stored", || {
            (stored() != before).then_some(())
        });
    }
    assert_eq!(issuer.requests(), renewals);

    // The renewal at the next start fails.
    issuer.broken(true);
    let _gateway = fx.gateway(&[port]);
    until(LIMIT, "a renewal fails", || {
        (issuer.requests() > renewals).then_some(())
    });
    get(port, "/api/a").is(200);
    until(LIMIT, "the diagnosis warns", || {
        checks(&fx)
            .iter()
            .any(|check| {
                check["status"] != "pass" && check["message"].to_string().contains(&expiry[..10])
            })
            .then_some(())
    });
    get(port, "/api/a").is(200);

    // The program tries again before the token ends.
    let failed = issuer.requests();
    issuer.broken(false);
    throughout(lifetime, "each request passes", || {
        get(port, "/api/a").status == 200
    });
    assert!(issuer.requests() > failed, "no other renewal ran");
}
