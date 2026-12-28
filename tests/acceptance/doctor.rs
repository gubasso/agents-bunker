//! The tests of `SPEC-doctor.md`.

use std::fs::{self, Permissions};
use std::io::{Read, Write};
use std::os::linux::net::SocketAddrExt;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{SocketAddr, UnixListener};
use std::path::Path;
use std::thread;

use serde_json::{Value, json};

use crate::support::agent::{Agent, BIN};
use crate::support::fixture::{Fixture, Outcome, host_with_other_etc, names_the_start};
use crate::support::forge::shipped_file;
use crate::support::service::{demo, demo_server, token_file};
use crate::support::storage::Storage;

/// Each check with its category and its kind.
const CHECKS: [(&str, &str, &str); 31] = [
    ("system-supported", "host", "hard"),
    ("setup-complete", "host", "hard"),
    ("protocols-file", "host", "soft"),
    ("config-valid", "config", "hard"),
    ("permissions-opened", "config", "note"),
    ("shipped-file-changed", "config", "soft"),
    ("jail-starts", "jail", "hard"),
    ("terminal-injection", "jail", "hard"),
    ("writable-paths", "jail", "hard"),
    ("write-patterns", "jail", "soft"),
    ("layout-holds", "jail", "hard"),
    ("no-credentials", "jail", "hard"),
    ("no-host-sockets", "jail", "hard"),
    ("desktop-closed", "jail", "hard"),
    ("gateway-running", "network", "hard"),
    ("local-address-only", "network", "hard"),
    ("certificate-trusted", "network", "hard"),
    ("services-answer", "network", "hard"),
    ("client-settings", "network", "hard"),
    ("permissions-match", "network", "hard"),
    ("token-present", "tokens", "hard"),
    ("token-files-private", "tokens", "hard"),
    ("token-renewal", "tokens", "hard"),
    ("token-expiry", "tokens", "soft"),
    ("storage-encrypted", "storage", "hard"),
    ("storage-answers", "storage", "hard"),
    ("secrets-private", "secrets", "hard"),
    ("secrets-hidden", "secrets", "hard"),
    ("secret-names", "secrets", "soft"),
    ("login-visible", "agents", "note"),
    ("skills-current", "agents", "soft"),
];

/// The checks that run while the configuration holds an error.
const WITHOUT_CONFIGURATION: [&str; 6] = [
    "config-valid",
    "system-supported",
    "protocols-file",
    "terminal-injection",
    "desktop-closed",
    "skills-current",
];

/// The report of a diagnosis, whatever its result is.
#[track_caller]
fn report(outcome: &Outcome) -> Value {
    let report = outcome.json();
    for check in report["checks"].as_array().expect("the checks") {
        let text = |key: &str| {
            check[key]
                .as_str()
                .unwrap_or_else(|| panic!("no {key}: {check}"))
        };
        assert!(
            CHECKS.contains(&(text("id"), text("category"), text("kind"))),
            "no such check: {check}"
        );
        assert_ne!(text("message"), "", "{check}");
        let next = check["remediation"]
            .as_str()
            .is_some_and(|next| !next.is_empty());
        assert_eq!(next, text("status") != "pass", "{check}");
        // A note only tells what it found.
        assert!(
            text("kind") != "note" || text("status") == "pass",
            "{check}"
        );
    }
    report
}

/// Runs the diagnosis on the host.
#[track_caller]
fn doctor(fx: &Fixture, args: &[&str]) -> Value {
    report(&fx.ab(&[&["doctor"], args, &["--json"]].concat()).go())
}

/// Runs the diagnosis in the jail.
#[track_caller]
fn doctor_in_the_jail(fx: &Fixture, folder: &Path, category: &str) -> Value {
    report(
        &fx.jail(folder, &format!("\"$AB\" doctor {category} --json"))
            .go(),
    )
}

/// The ids of the checks in a report.
fn ids(report: &Value) -> Vec<&str> {
    let checks = report["checks"].as_array().expect("the checks");
    checks
        .iter()
        .filter_map(|check| check["id"].as_str())
        .collect()
}

/// One check of a report.
#[track_caller]
fn find<'a>(report: &'a Value, id: &str) -> &'a Value {
    let checks = report["checks"].as_array().expect("the checks");
    checks
        .iter()
        .find(|check| check["id"] == id)
        .unwrap_or_else(|| panic!("no {id} in {report:#}"))
}

/// Requires the status of one check, and each text in its message or its next
/// step.
#[track_caller]
fn is(report: &Value, id: &str, status: &str, texts: &[&str]) {
    let check = find(report, id);
    assert_eq!(check["status"], status, "{check}");
    let all = format!("{} {}", check["message"], check["remediation"]);
    for text in texts {
        assert!(all.contains(text), "no {text:?} in {all}");
    }
}

fn set_mode(path: impl AsRef<Path>, mode: u32) {
    fs::set_permissions(path, Permissions::from_mode(mode)).expect("a mode");
}

/// VERIFIES doctor:check-names-its-next-step
#[test]
fn check_names_its_next_step() {
    let fx = Fixture::new();
    let server = demo_server();
    let demo = demo(&fx, &server);
    fx.config(&demo.table);

    let outcome = fx.ab(&["doctor"]).go().exits(78);
    let report = doctor(&fx, &[]);

    is(&report, "gateway-running", "fail", &[]);
    let next = find(&report, "gateway-running")["remediation"].as_str();
    assert!(next.is_some_and(names_the_start), "{next:?}");
    assert_eq!(report["status"], "fail");
    for check in report["checks"].as_array().expect("the checks") {
        let text = |key: &str| check[key].as_str().unwrap_or_default();
        let shown = outcome
            .stdout
            .lines()
            .any(|line| line.contains(text("id")) && line.contains(text("status")));
        assert!(shown, "no line for {check}: {}", outcome.stdout);
        for line in text("remediation").lines() {
            assert!(
                outcome.stdout.contains(line),
                "no {line:?}: {}",
                outcome.stdout
            );
        }
    }

    let _gateway = fx.gateway(&[demo.port]);
    is(&doctor(&fx, &["network"]), "gateway-running", "pass", &[]);
}

/// VERIFIES doctor:doctor-changes-nothing
#[test]
fn doctor_changes_nothing() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    let server = demo_server();
    let demo = demo(&fx, &server);
    fx.config(&format!(
        "[jail]\nwritable = [\"~/.missing\"]\n{}",
        demo.table
    ));
    let store = fx.mkdir("~/.local/state/agents-bunker/tokens");
    set_mode(&store, 0o755);
    fx.write("~/.config/project-env/github.com/acme/foo.env", "A=1\n");
    let before = fx.home_state();

    let tokens = doctor(&fx, &["tokens"]);
    let command = format!("chmod 700 {}", store.display());
    is(&tokens, "token-files-private", "fail", &[&command]);
    fx.ab(&["doctor", "tokens"])
        .go()
        .exits(78)
        .says(&[&command]);
    doctor(&fx, &[]);
    fx.config(&demo.table);
    let jail = report(&fx.jail(&project, "\"$AB\" doctor --json").go());
    assert_eq!(jail["scope"], "jail");
    fx.config(&format!(
        "[jail]\nwritable = [\"~/.missing\"]\n{}",
        demo.table
    ));

    let mut after = fx.home_state();
    let config = fx.path("~/.config/agents-bunker/config.toml");
    let mut before = before;
    // The test itself wrote this file again.
    assert!(before.remove(&config).is_some() && after.remove(&config).is_some());
    assert_eq!(after, before);
    assert_eq!(fx.service_changes(), [""; 0]);
}

/// VERIFIES doctor:category-runs-alone
#[test]
fn category_runs_alone() {
    let fx = Fixture::new();
    let server = demo_server();
    let demo = demo(&fx, &server);
    fx.config(&demo.table);

    fx.ab(&["doctor", "config"])
        .go()
        .exits(0)
        .says(&["config-valid"])
        .never_says(&["gateway-running", "services-answer"]);
    for category in ["host", "config", "jail", "network", "tokens", "secrets"] {
        let report = doctor(&fx, &[category]);
        assert_ne!(ids(&report), [""; 0], "{category}");
        for check in report["checks"].as_array().expect("the checks") {
            assert_eq!(check["category"], category, "{check}");
        }
    }
    fx.ab(&["doctor", "nope"]).go().exits(64);

    fx.config("nope = 1\n");
    let report = doctor(&fx, &["secrets"]);
    assert_eq!(ids(&report), ["config-valid"]);
    is(&report, "config-valid", "fail", &["nope"]);
}

/// VERIFIES doctor:exit-code-follows-the-result
#[test]
fn exit_code_follows_the_result() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    let run = |flags: &[&str]| fx.ab(&[&["doctor", "secrets"], flags].concat()).go();
    let status = || doctor(&fx, &["secrets"])["status"].clone();

    run(&[]).exits(0);
    run(&["--strict"]).exits(0);
    assert_eq!(status(), "pass");

    fx.write(project.join(".env.local"), "A=1\n");
    run(&[]).exits(0);
    run(&["--strict"]).exits(1);
    assert_eq!(status(), "warn");

    let file = fx.write("~/.config/project-env/local/foo.env", "A=1\n");
    set_mode(&file, 0o644);
    run(&[]).exits(78);
    run(&["--strict"]).exits(78);
    assert_eq!(status(), "fail");

    // A note changes no result.
    let (_, token) = token_file(&fx, "github");
    fx.config(&format!(
        "[services.github]\ntoken = {token}\nallow.push = true\n"
    ));
    let report = doctor(&fx, &["config"]);
    assert_eq!(find(&report, "permissions-opened")["kind"], "note");
    assert_eq!(report["status"], "pass");
    fx.ab(&["doctor", "config", "--strict"]).go().exits(0);
}

/// VERIFIES doctor:side-is-found-by-itself
#[test]
fn side_is_found_by_itself() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    let side = |report: &Value| {
        let ids = ids(report);
        assert_ne!(
            ids.contains(&"jail-starts"),
            ids.contains(&"layout-holds"),
            "{ids:?}"
        );
        report["scope"].as_str().expect("a side").to_owned()
    };

    assert_eq!(side(&doctor(&fx, &["jail"])), "host");
    fx.ab(&["doctor", "secrets"]).go().exits(0).says(&["host"]);
    assert_eq!(side(&doctor_in_the_jail(&fx, &project, "jail")), "jail");

    // The sandbox of another tool, with the variable of the jail and with none.
    let other = || {
        ["bwrap", "--dev-bind", "/", "/", "--"]
            .map(str::to_owned)
            .to_vec()
    };
    for mark in ["", "1"] {
        let start = fx.ab(&["doctor", "jail", "--json"]).under(other());
        let start = if mark.is_empty() {
            start
        } else {
            start.env("AGENTS_BUNKER_JAIL", mark)
        };
        assert_eq!(side(&report(&start.go())), "host", "{mark:?}");
    }

    assert_eq!(side(&doctor(&fx, &["jail", "--scope", "jail"])), "jail");
    let command = "\"$AB\" doctor jail --scope host --json";
    assert_eq!(side(&report(&fx.jail(&project, command).go())), "host");
}

/// VERIFIES doctor:only-enabled-parts-are-checked
#[test]
fn only_enabled_parts_are_checked() {
    let fx = Fixture::new();
    // The host has no rclone and no agent.
    let path = fx.start(&["sh", "-c", "printf %s \"$PATH\""]).go().stdout;
    let folders: Vec<&str> = path
        .split(':')
        .filter(|folder| {
            ["rclone", "claude", "codex", "pi", "opencode"]
                .iter()
                .all(|name| !Path::new(folder).join(name).exists())
        })
        .collect();
    fx.set_env("PATH", folders.join(":"));
    let outcome = fx.ab(&["doctor"]).go();
    outcome
        .says(&["config-valid"])
        .never_says(&["rclone", "storage-encrypted", "storage-answers"]);
    let report = doctor(&fx, &[]);
    for check in report["checks"].as_array().expect("the checks") {
        for category in ["network", "tokens", "storage", "agents"] {
            assert_ne!(check["category"], category, "{check}");
        }
    }

    fx.set_env("PATH", path);
    let storage = Storage::new(&fx, "nextcloud");
    let server = demo_server();
    let demo = demo(&fx, &server);
    fx.config(&format!(
        "agents = [\"codex\"]\n{}{}",
        storage.table, demo.table
    ));
    let report = doctor(&fx, &[]);
    let ids = ids(&report);
    for id in [
        "storage-encrypted",
        "storage-answers",
        "token-present",
        "gateway-running",
        "local-address-only",
        "login-visible",
    ] {
        assert!(ids.contains(&id), "no {id} in {ids:?}");
    }
}

/// VERIFIES doctor:host-can-start-the-jail
#[test]
fn host_can_start_the_jail() {
    let fx = Fixture::new();
    fx.repository("~/Projects/foo");

    let normal = doctor(&fx, &["jail"]);
    is(&normal, "jail-starts", "pass", &[]);
    // The test cannot change the kernel, so it compares the two answers.
    let setting = fs::read_to_string("/proc/sys/dev/tty/legacy_tiocsti").unwrap_or_default();
    if setting.trim() == "0" {
        is(&normal, "terminal-injection", "pass", &[]);
    } else {
        is(
            &normal,
            "terminal-injection",
            "fail",
            &["dev.tty.legacy_tiocsti"],
        );
    }

    // The kernel refuses each user namespace of a program under this one.
    let outer = [
        "bwrap",
        "--unshare-user",
        "--disable-userns",
        "--dev-bind",
        "/",
        "/",
        "--",
    ];
    let outcome = fx
        .ab(&["doctor", "jail", "--json"])
        .under(outer.map(str::to_owned).to_vec())
        .go()
        .exits(78);
    is(&report(&outcome), "jail-starts", "fail", &[]);
}

/// VERIFIES doctor:write-patterns-are-counted
#[test]
fn write_patterns_are_counted() {
    let fx = Fixture::new();
    for name in ["a.ws", "b.ws", "group/c.ws", "plain"] {
        fx.mkdir(format!("~/Projects/{name}"));
    }
    let run = |patterns: &str| {
        fx.config(&format!("[jail]\nwrite_projects = [{patterns}]\n"));
        let text = fx.ab(&["doctor", "jail"]).go().stdout;
        (text, doctor(&fx, &["jail"]))
    };
    // A line names the pattern and the number of its paths.
    let counts = |text: &str, pattern: &str, count: &str| {
        text.lines().any(|line| {
            line.split_once(pattern).is_some_and(|(before, after)| {
                format!("{before} {after}")
                    .split(|letter: char| !letter.is_ascii_alphanumeric())
                    .any(|word| word == count)
            })
        })
    };

    let (text, report) = run("\"~/Projects/**/*.ws\"");
    assert!(counts(&text, "~/Projects/**/*.ws", "3"), "{text}");
    is(&report, "write-patterns", "pass", &[]);

    let (text, report) = run("\"~/Projects/**/*.ws\", \"~/Projects/old.ws\"");
    assert!(counts(&text, "~/Projects/**/*.ws", "3"), "{text}");
    assert!(counts(&text, "~/Projects/old.ws", "0"), "{text}");
    is(&report, "write-patterns", "warn", &["~/Projects/old.ws"]);
}

/// VERIFIES doctor:jail-shows-no-secret
#[test]
fn jail_shows_no_secret() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    let list = shipped_file(&fx, "checks/credentials");
    let paths = |key: &str| -> Vec<String> {
        let entries = list[key].as_array().expect("a list");
        let text = |entry: &toml::Value, key: &str| entry[key].as_str().expect("a text").to_owned();
        entries
            .iter()
            .inspect(|entry| assert_ne!(text(entry, "reason"), "", "{entry}"))
            .map(|entry| text(entry, "path"))
            .collect()
    };
    let (credentials, sockets) = (paths("paths"), paths("sockets"));
    for name in ["/.ssh", "/.gnupg", "/gh/", "/.codex"] {
        assert!(
            credentials
                .iter()
                .any(|path| format!("{path}/").contains(name)),
            "{credentials:?}"
        );
    }
    assert!(
        sockets.iter().any(|path| path.contains("docker")),
        "{sockets:?}"
    );
    let jail = || doctor_in_the_jail(&fx, &project, "jail");

    let sealed = jail();
    for id in ["layout-holds", "no-credentials", "no-host-sockets"] {
        is(&sealed, id, "pass", &[]);
    }

    // The login of a tool is in a folder that a list opens.
    let login = credentials
        .iter()
        .find(|path| path.contains("/gh/"))
        .expect("the login of gh");
    fx.write(login, "a login\n");
    fx.config("[jail]\nread_only = [\"~/.config\"]\n");
    is(
        &jail(),
        "no-credentials",
        "fail",
        &[login.trim_start_matches('~')],
    );

    // The user adds a path and a socket.
    fx.write("~/.docs/key", "a key\n");
    let _socket = UnixListener::bind(fx.path("~/.docs/socket")).expect("a socket");
    let open = "[jail]\nread_only = [\"~/.docs\"]\n";
    fx.config(open);
    let report = jail();
    is(&report, "no-credentials", "pass", &[]);
    is(&report, "no-host-sockets", "pass", &[]);
    fx.config(&format!(
        "{open}[doctor]\ncredential_paths = [\"~/.docs/key\"]\nsocket_paths = [\"~/.docs/socket\"]\n"
    ));
    let report = jail();
    is(&report, "no-credentials", "fail", &["/.docs/key"]);
    is(&report, "no-host-sockets", "fail", &["/.docs/socket"]);

    // A login with a reason is an accepted risk.
    let codex = Agent::install(&fx, "codex");
    fx.config(&format!("agents = [\"codex\"]\n{BIN}"));
    fx.setup();
    for file in codex.login_files() {
        fx.write(&file, "a login\n");
        assert_eq!(
            fx.can(&project, &[&format!("grep -q login {file}")]),
            [true]
        );
    }
    is(&jail(), "no-credentials", "pass", &[]);
}

/// Starts an X server on an abstract socket, which each jail reaches with the
/// network of the host. It accepts each client, or none.
fn x_server(number: u32, open: bool) {
    let name = format!("/tmp/.X11-unix/X{number}");
    let address = SocketAddr::from_abstract_name(name).expect("a name");
    let listener = UnixListener::bind_addr(&address).expect("the display is free");
    thread::spawn(move || {
        while let Ok((mut client, _)) = listener.accept() {
            let mut hello = [0; 12];
            if client.read_exact(&mut hello).is_err() {
                continue;
            }
            // The first byte gives the byte order of the client.
            let number = |value: u16| {
                if hello[0] == b'B' {
                    value.to_be_bytes()
                } else {
                    value.to_le_bytes()
                }
            };
            let reason = b"No protocol specified\n\0\0";
            let mut answer = if open { vec![1, 0] } else { vec![0, 22] };
            answer.extend(number(11));
            answer.extend(number(0));
            if open {
                // A setup with no screen and no format: 32 bytes of numbers.
                answer.extend(number(8));
                answer.extend([0; 32]);
            } else {
                answer.extend(number(6));
                answer.extend(reason);
            }
            // The client can be gone.
            let _ = client.write_all(&answer);
        }
    });
}

/// VERIFIES doctor:desktop-refuses-the-jail
#[test]
fn desktop_refuses_the_jail() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    let display = u32::from(fx.port());
    let desktop = || {
        let report = doctor_in_the_jail(&fx, &project, "jail");
        find(&report, "desktop-closed").clone()
    };

    x_server(display, false);
    // Another X server of this host can be open, and only then can the check fail.
    let sockets = fs::read_to_string("/proc/net/unix").expect("the sockets");
    let ours = format!(".X11-unix/X{display}");
    let others = sockets
        .lines()
        .any(|line| line.contains(".X11-unix/X") && !line.ends_with(&ours));
    let before = desktop();
    assert!(others || before["status"] == "pass", "{before}");

    x_server(display + 1, true);
    let after = desktop();
    assert_eq!(after["status"], "fail", "{after}");
    let next = after["remediation"].as_str().expect("a correction");
    assert!(next.contains("xhost"), "{next}");
}

/// VERIFIES doctor:permissions-behave-as-configured
#[test]
fn permissions_behave_as_configured() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    let server = demo_server();
    let demo = demo(&fx, &server);
    let text = |push: bool| {
        format!(
            "{}[services.demo.projects.\"acme/foo\"]\nallow.push = {push}\n",
            demo.table
        )
    };
    let other = fx.write("other.toml", &format!("version = 1\n{}", text(true)));
    fx.config(&text(false));
    let network = || doctor_in_the_jail(&fx, &project, "network");

    is(&network(), "services-answer", "fail", &["demo"]);
    {
        let start = fx.ab(&["gateway"]).env("AGENTS_BUNKER_CONFIG_FILE", &other);
        let _gateway = fx.gateway_with(start, &[demo.port]);
        let report = network();
        is(&report, "permissions-match", "fail", &["push"]);
        is(&report, "services-answer", "pass", &[]);
    }
    let _gateway = fx.gateway(&[demo.port]);
    let report = network();
    is(&report, "permissions-match", "pass", &[]);
    is(&report, "services-answer", "pass", &[]);

    assert_eq!(server.lines(), [""; 0]);
}

/// VERIFIES doctor:config-shows-the-context
#[test]
fn config_shows_the_context() {
    let fx = Fixture::new();
    let (_, token) = token_file(&fx, "github");
    let file = fx.config(&format!(
        "[services.github]\ntoken = {token}\n[services.github.projects.\"acme/foo\"]\nallow.push = true\n"
    ));
    let context = ["--project", "acme/foo"];

    let outcome = fx
        .ab(&[&["doctor", "config"], &context[..]].concat())
        .go()
        .exits(0);
    let report = doctor(&fx, &[&["config"], &context[..]].concat());
    let list = fx
        .ab(&[&["config", "list"], &context[..]].concat())
        .go()
        .exits(0)
        .stdout;
    let object = fx
        .ab(&[&["config", "list", "--json"], &context[..]].concat())
        .go()
        .exits(0)
        .json();

    let lines: Vec<&str> = outcome.stdout.lines().collect();
    for line in list.lines() {
        assert!(lines.contains(&line), "no {line:?} in {}", outcome.stdout);
    }
    let place = format!("{}:5", file.display());
    let opened = lines
        .iter()
        .position(|line| line.contains("permissions-opened"))
        .expect("the check has a line");
    let rest = lines[opened..].join("\n");
    assert!(rest.contains("push") && rest.contains(&place), "{rest}");
    let message = find(&report, "permissions-opened")["message"].to_string();
    assert!(
        message.contains("push") && message.contains(&place),
        "{message}"
    );
    for key in ["context", "settings", "session_env"] {
        assert_eq!(report[key], object[key], "{key}");
    }
    assert_eq!(report["problems"], json!([]));
    outcome.says(&["acme/foo"]);

    // With no open permission, the output names none.
    let general = fx.ab(&["doctor", "config", "--general"]).go().exits(0);
    general.never_says(&["allow.push=true"]);
}

/// VERIFIES doctor:config-check-survives-a-broken-file
#[test]
fn config_check_survives_a_broken_file() {
    let fx = Fixture::new();
    let file = fx.config("one = 1\ntwo = 2\n\n[jail]\nprojects = [\"~/work\"]\nthree = 3\n");
    let outcome = fx.ab(&["doctor", "config"]).go().exits(78);
    let report = doctor(&fx, &["config"]);

    let problems = report["problems"].as_array().expect("the problems");
    assert_eq!(problems.len(), 3, "{problems:#?}");
    for (name, line) in [("one", 2), ("two", 3), ("three", 7)] {
        let problem = problems.iter().find(|problem| problem["line"] == line);
        let problem = problem.unwrap_or_else(|| panic!("nothing on line {line}: {problems:#?}"));
        assert_eq!(problem["origin"], file.to_str().unwrap());
        assert!(problem["message"].to_string().contains(name), "{problem}");
        assert_ne!(
            problem["next"].as_str().unwrap_or_default(),
            "",
            "{problem}"
        );
        assert!(outcome.stdout.contains(name), "{outcome:#?}");
    }
    outcome.says(&[
        "jail.projects=[\"~/work\"]",
        "no command",
        file.to_str().unwrap(),
    ]);

    // The other categories run what needs no configuration, and name the rest.
    let whole = doctor(&fx, &[]);
    for id in ids(&whole) {
        assert!(WITHOUT_CONFIGURATION.contains(&id), "{id} ran");
    }
    let skipped = whole["skipped"].as_array().expect("the list");
    let plain = fx.ab(&["doctor"]).go().exits(78).stdout;
    for id in ["setup-complete", "jail-starts", "secrets-private"] {
        assert!(skipped.contains(&json!(id)), "{skipped:?}");
        assert!(plain.contains(id), "{plain}");
    }

    // The program reads no value from a file that does not parse.
    fx.config("[jail]\nprojects = [\"~/work\"]\nhidden = [\"~/open\n");
    fx.ab(&["doctor", "config"])
        .go()
        .exits(78)
        .says(&["config.toml", "jail.projects=[\"~/Projects\"]"])
        .never_says(&["~/work"])
        .names_line(4);
}

/// VERIFIES doctor:secrets-folder-is-private
#[test]
fn secrets_folder_is_private() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    let folder = fx.mkdir("~/.config/project-env/github.com/acme");
    // The guard searches each output for the value.
    let file = fx.write(
        folder.join("foo.env"),
        &format!("API_KEY={}\n", fx.secret("personal")),
    );
    for path in ["~/.config/project-env", "~/.config/project-env/github.com"] {
        set_mode(fx.path(path), 0o700);
    }
    set_mode(&folder, 0o700);
    set_mode(&file, 0o600);
    is(&doctor(&fx, &["secrets"]), "secrets-private", "pass", &[]);
    let jail = doctor_in_the_jail(&fx, &project, "secrets");
    is(&jail, "secrets-hidden", "pass", &[]);

    set_mode(&file, 0o644);
    let command = format!("chmod 600 {}", file.display());
    fx.ab(&["doctor", "secrets"])
        .go()
        .exits(78)
        .says(&[&command]);
    is(
        &doctor(&fx, &["secrets"]),
        "secrets-private",
        "fail",
        &[&command],
    );
    set_mode(&file, 0o600);

    fx.git(fx.path("~/.config/project-env"), &["init", "--quiet"]);
    is(
        &doctor(&fx, &["secrets"]),
        "secrets-private",
        "fail",
        &["project-env"],
    );
    fx.ab(&["doctor", "secrets"]).go().exits(78);
}

/// VERIFIES doctor:secret-names-in-projects-warn
#[test]
fn secret_names_in_projects_warn() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    fx.write(project.join("deep/other.key"), "a key\n");
    is(&doctor(&fx, &["secrets"]), "secret-names", "pass", &[]);

    let file = project.join(".env.local");
    fx.write(&file, &format!("A={}\n", fx.secret("local")));
    fx.ab(&["doctor", "secrets"]).go().exits(0).says(&[
        file.to_str().unwrap(),
        "agent",
        "project-env",
    ]);
    is(
        &doctor(&fx, &["secrets"]),
        "secret-names",
        "warn",
        &["/foo/.env.local"],
    );

    fx.config("[doctor]\nsecret_names = [\"*.key\"]\n");
    let report = doctor(&fx, &["secrets"]);
    is(&report, "secret-names", "warn", &["/foo/deep/other.key"]);
    assert!(!report.to_string().contains(".env.local"), "{report}");
}

/// VERIFIES doctor:protocols-file-is-checked
#[test]
fn protocols_file_is_checked() {
    let fx = Fixture::new();
    let run = |without: &[&str], extra: &[&str]| {
        report(
            &fx.ab(&["doctor", "host", "--json"])
                .under(host_with_other_etc(without, extra))
                .go(),
        )
    };
    let file = fx.write("protocols", "tcp 6 TCP\n");
    let file = file.to_str().unwrap();

    let missing = run(&["/etc/protocols"], &[]);
    is(&missing, "protocols-file", "warn", &["/etc/protocols"]);
    let next = find(&missing, "protocols-file")["remediation"].to_string();
    assert!(next.contains("/etc/protocols"), "{next}");
    let copies = ["cp ", "copy", "install "];
    assert!(copies.iter().any(|word| next.contains(word)), "{next}");
    let message = find(&missing, "protocols-file")["message"].to_string();
    let mut words = message.split(|sign: char| !sign.is_alphanumeric());
    assert!(words.any(|word| word == "Nix"), "{message}");
    let there = run(&["/etc/protocols"], &["--ro-bind", file, "/etc/protocols"]);
    is(&there, "protocols-file", "pass", &[]);
}
