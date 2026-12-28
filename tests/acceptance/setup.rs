//! The tests of `SPEC-setup.md`.

use std::ffi::OsStr;
use std::fs;
use std::net::{Ipv4Addr, TcpListener};
use std::time::Duration;

use serde_json::Value;

use crate::support::Fixture;
use crate::support::agent::Agent;
use crate::support::fixture::{Change, changes, host_with_other_etc, listens, program};
use crate::support::http::get;
use crate::support::issuer::Issuer;
use crate::support::process::{LIMIT, signal, until};
use crate::support::service::{demo, demo_server};
use crate::support::storage::Storage;
use crate::support::terminal::Terminal;

const CONFIG: &str = "~/.config/agents-bunker/config.toml";
const UNIT: &str = "~/.config/systemd/user/agents-bunker.service";
const STATE: &str = "~/.local/state/agents-bunker";
const SERVICE: &str = "agents-bunker.service";

/// The time that a start of the service takes at most.
const RESTART: Duration = Duration::from_secs(10);

/// A home folder where the user wrote no configuration.
fn fresh() -> Fixture {
    let fx = Fixture::new();
    fs::remove_dir_all(fx.path("~/.config/agents-bunker")).expect("the folder");
    fx
}

/// The state of each service of `agents-bunker status`.
fn states(fx: &Fixture) -> Vec<(String, u64, String)> {
    let object = fx.ab(&["status", "--json"]).go().exits(0).json();
    assert_eq!(object["scope"], "host");
    let text = |value: &Value| value.as_str().expect("a text").to_owned();
    object["gateways"]
        .as_array()
        .expect("the services")
        .iter()
        .map(|entry| {
            let port = entry["port"].as_u64().expect("a port");
            (text(&entry["name"]), port, text(&entry["state"]))
        })
        .collect()
}

/// VERIFIES setup:setup-makes-a-host-ready
#[test]
fn setup_makes_a_host_ready() {
    let fx = Fixture::on_this_host();
    let server = demo_server();
    let demo = demo(&fx, &server);
    let cache = fx.path("~/.cache/agents-bunker-test/new");
    let _ = fs::remove_dir_all(&cache);
    fx.config(&format!(
        "[jail]\nwritable = [\"{}\"]\n{}",
        cache.display(),
        demo.table
    ));

    let mut terminal = Terminal::start(&fx, &["setup"]);
    terminal.wait_for(SERVICE);
    terminal.type_line("y");
    let (code, text) = terminal.end();

    assert_eq!(code, 0, "{text}");
    assert!(cache.is_dir(), "{text}");
    until(RESTART, "the gateway runs", || {
        (states(&fx)
            == [(
                "demo".to_owned(),
                u64::from(demo.port),
                "listening".to_owned(),
            )])
        .then_some(())
    });
    fx.ab(&["service", "test", "demo"]).go().exits(0);
    fx.ab(&["doctor", "host"]).go().exits(0);
}

/// VERIFIES setup:setup-shows-its-changes-first
#[test]
fn setup_shows_its_changes_first() {
    let fx = fresh();
    let before = fx.home_state();
    // A path can stand with `~/` or in full.
    let shown = [CONFIG, UNIT, STATE].map(|path| {
        [
            path.to_owned(),
            fx.path(path).to_string_lossy().into_owned(),
        ]
    });
    let list = |text: &str| {
        for path in &shown {
            let named = path.iter().any(|form| text.contains(form));
            assert!(named, "no {path:?} in {text}");
        }
        assert!(text.contains(SERVICE), "{text}");
    };
    let unchanged = || {
        assert_eq!(fx.home_state(), before);
        assert_eq!(fx.service_changes(), [""; 0]);
    };

    list(&fx.ab(&["setup", "--check"]).go().exits(0).stdout);
    unchanged();
    let object = fx.ab(&["setup", "--check", "--json"]).go().exits(0).json();
    let waiting = changes(&object);
    for (path, kind) in shown.iter().zip(["file", "file", "folder"]) {
        let named = |change: &Change| change.kind == kind && path.contains(&change.target);
        assert!(waiting.iter().any(named), "no {path:?} in {object}");
    }
    let service = |change: &Change| change.kind == "service" && SERVICE.contains(&change.target);
    assert!(waiting.iter().any(service), "no service in {object}");
    assert!(waiting.iter().all(|change| !change.done), "{object}");
    unchanged();
    let answer = |answer: &str| {
        let mut terminal = Terminal::start(&fx, &["setup"]);
        for path in &shown {
            terminal.wait_for_one(&[&path[0], &path[1]]);
        }
        terminal.type_line(answer);
        terminal.end()
    };
    let (code, text) = answer("n");
    assert_eq!(code, 77, "{text}");
    unchanged();

    let (_, text) = answer("y");
    list(&text);
    for path in [CONFIG, UNIT, STATE] {
        assert!(fx.exists(path), "{path}: {text}");
    }
    assert!(fx.exists("systemd/active") && fx.exists("systemd/enabled"));

    // A writable path of the configuration is a change too.
    fx.config("[jail]\nwritable = [\"~/.new\", { path = \"~/.log\", kind = \"file\" }]\n");
    fx.ab(&["setup", "--check"])
        .go()
        .exits(0)
        .says(&["/.new", "/.log"]);
    assert!(!fx.exists("~/.new"));
    let object = fx.ab(&["setup", "--yes", "--json"]).go().json();
    let made = changes(&object);
    for (path, kind) in [("/.new", "folder"), ("/.log", "file")] {
        let named =
            |change: &Change| change.kind == kind && change.target.ends_with(path) && change.done;
        assert!(made.iter().any(named), "no {path} in {object}");
    }
    assert!(fx.path("~/.new").is_dir() && fx.path("~/.log").is_file());
}

/// VERIFIES setup:setup-needs-no-root
#[test]
fn setup_needs_no_root() {
    let fx = fresh();
    for name in ["sudo", "doas", "su", "pkexec"] {
        fx.script(
            format!("bin/{name}"),
            &format!(
                "#!/bin/sh\necho {name} >> {}/root-tools\nexit 1\n",
                fx.root.display()
            ),
        );
    }
    let script = "\"$AB\" setup --yes; echo; ls -A /etc/protocols 2>&1 | grep -q 'No such' && echo untouched";
    let outcome = fx
        .start(&["sh", "-c", script])
        .under(host_with_other_etc(&["/etc/protocols"], &[]))
        .go();

    outcome.exits(0).says(&["/etc/protocols", "untouched\n"]);
    assert!(!fx.exists("root-tools"), "{}", fx.read("root-tools"));
    assert!(fx.exists(UNIT));
    let check = fx
        .ab(&["doctor", "host", "--json"])
        .under(host_with_other_etc(&["/etc/protocols"], &[]))
        .go()
        .json();
    let checks = check["checks"].as_array().expect("the checks");
    let check = checks.iter().find(|check| check["id"] == "protocols-file");
    let next = check.expect("the check runs")["remediation"].clone();
    let next = next.as_str().expect("a correction");
    assert!(next.contains("/etc/protocols"), "{next}");
}

/// VERIFIES setup:never-replace-a-file
#[test]
fn never_replace_a_file() {
    const OTHER: &str =
        "[Unit]\nDescription=The gateway of my generator\n[Service]\nExecStart=/opt/mine gateway\n";
    let fx = Fixture::new();
    let store = fx.write("~/store/agents-bunker.service", OTHER);
    let link = fx.link(&store, UNIT);
    let config = fx.read(CONFIG);

    let outcome = fx.setup();

    assert_eq!(fs::read_link(&link).expect("a link"), store);
    assert_eq!(fx.read(&store), OTHER);
    assert_eq!(fx.read(CONFIG), config);
    // The difference names the line of the user and the one of the program.
    outcome.says(&[
        link.to_str().unwrap(),
        "ExecStart=/opt/mine gateway",
        program().file_name().and_then(OsStr::to_str).unwrap(),
    ]);
    assert!(fx.exists("systemd/active"), "{}", fx.read("systemd/calls"));
}

/// VERIFIES setup:user-decides-where-the-setup-lands
#[test]
fn user_decides_where_the_setup_lands() {
    let fx = fresh();
    let before = fx.home_state();

    let object = fx.ab(&["setup", "--print", "--json"]).go().exits(0).json();
    let plain = fx.ab(&["setup", "--print"]).go().exits(0).stdout;

    assert_eq!(fx.home_state(), before);
    assert_eq!(fx.service_changes(), [""; 0]);
    let files = object["files"].as_array().expect("the files");
    let mut paths = Vec::new();
    for file in files {
        let text = |key: &str| {
            file[key]
                .as_str()
                .unwrap_or_else(|| panic!("no {key}: {file}"))
        };
        assert!(!file["mode"].is_null(), "{file}");
        assert!(plain.contains(text("path")), "{plain}");
        for line in text("content").lines() {
            assert!(plain.contains(line), "no {line:?} in {plain}");
        }
        paths.push(text("path").to_owned());
        fx.write(text("path"), text("content"));
    }
    for path in [CONFIG, UNIT] {
        let path = fx.path(path).to_string_lossy().into_owned();
        assert!(paths.contains(&path), "{paths:?}");
    }

    // The files that the user placed are the ones that the setup wants.
    let placed: Vec<String> = paths.iter().map(|path| fx.read(path)).collect();
    fx.setup();
    let after: Vec<String> = paths.iter().map(|path| fx.read(path)).collect();
    assert_eq!(after, placed);

    // The setup of a tool and of the skills prints the same object.
    let claude = Agent::install(&fx, "claude");
    fx.catalog(
        "tools/hammer",
        "description = \"A tool\"\nkind = \"tool\"\nhost_files = [{ path = \"~/.hammer.sh\", content = \"export HAMMER=steel\\n\" }]\n",
    );
    let folder = claude.file["skills"].as_str().expect("a folder");
    let skills = ["agents-bunker-setup", "agents-bunker-use"].map(|name| {
        let text = fx.ab(&["skill", "show", name]).go().exits(0).stdout;
        (fx.path(format!("{folder}/{name}/SKILL.md")), text)
    });
    let tool = [(fx.path("~/.hammer.sh"), "export HAMMER=steel\n".to_owned())];
    let before = fx.home_state();
    for (command, expected) in [
        (&["setup", "tool", "hammer"][..], &tool[..]),
        (&["setup", "skills"], &skills),
    ] {
        let args = [command, &["--print", "--json"]].concat();
        let object = fx.ab(&args).go().exits(0).json();
        let files = object["files"].as_array().expect("the files");
        for (path, content) in expected {
            let named = |file: &&Value| {
                let text = file["path"].as_str().expect("a path");
                fx.path(text) == *path
            };
            let file = files.iter().find(named);
            let file = file.unwrap_or_else(|| panic!("no {} in {object}", path.display()));
            assert_eq!(file["content"].as_str(), Some(content.as_str()));
            assert!(!file["mode"].is_null(), "{file}");
        }
    }
    assert_eq!(fx.home_state(), before);
}

/// VERIFIES setup:setup-refuses-in-the-jail
#[test]
fn setup_refuses_in_the_jail() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    let issuer = Issuer::start(&fx, Duration::from_mins(1));
    fx.catalog(
        "services/demo",
        &format!(
            "description = \"A service\"\nport = 20001\nurl = \"{0}\"\nrules = []\ncredential = {{ header = \"A\", form = \"{{token}}\", renew = {{ method = \"rotate\", url = \"{0}/rotate\", every = \"7d\", token_field = \"token\" }} }}\ntest = {{ method = \"GET\", path = \"/\", status = 200 }}\nactions.read = {{ default = true, listed_only = false, covers = \"Each read\" }}\n",
            issuer.server.url
        ),
    );
    fx.config("[services.demo]\nrotate = true\n");
    let before = fx.home_state();

    for line in [
        "setup --yes",
        "setup",
        "setup --remove --yes",
        "setup token demo",
        "setup tool direnv --yes",
        "setup skills --yes",
    ] {
        fx.jail(&project, &format!("echo text | \"$AB\" {line}"))
            .go()
            .exits(77)
            .stderr_says(&["user"]);
    }
    for line in [
        "setup --check",
        "setup --print",
        "setup tools",
        "setup tool direnv --print",
        "setup skills --print",
    ] {
        fx.jail(&project, &format!("\"$AB\" {line}")).go().exits(0);
    }

    assert_eq!(fx.home_state(), before);
    assert_eq!(fx.service_changes(), [""; 0]);
}

/// VERIFIES setup:setup-without-a-terminal-needs-yes
#[test]
fn setup_without_a_terminal_needs_yes() {
    let fx = fresh();
    Agent::install(&fx, "claude");
    fx.catalog(
        "tools/hammer",
        "description = \"A tool\"\nkind = \"tool\"\nhost_files = [{ path = \"~/.hammer.sh\", content = \"a\\n\" }]\n",
    );
    let before = fx.home_state();

    // An answer from a pipe is no yes.
    fx.ab(&["setup"])
        .stdin("y\n")
        .go()
        .exits(77)
        .says(&["--yes"]);
    let subcommands = ["setup", "setup skills", "setup tool hammer"];
    for command in subcommands {
        let args: Vec<&str> = command.split(' ').collect();
        fx.ab(&args).stdin("y\n").go().exits(77);
        // The machine output never asks, also in a terminal.
        let args = [&args[..], &["--json"]].concat();
        let outcome = fx.ab(&args).stdin("y\n").go().exits(77);
        assert_eq!(outcome.error()["kind"], "needs-a-yes", "{command}");
        let (code, text) = Terminal::start(&fx, &args).end();
        assert_eq!(code, 77, "{command}: {text}");
    }
    assert_eq!(fx.home_state(), before);
    assert_eq!(fx.service_changes(), [""; 0]);

    // With nothing to change, nothing waits for a yes.
    for command in &subcommands[1..] {
        let args: Vec<&str> = command.split(' ').collect();
        fx.ab(&[&args[..], &["--yes"]].concat()).go().exits(0);
        fx.ab(&args).go().exits(0);
    }
    fx.setup();
    let before = fx.home_state();
    fx.write("systemd/calls", "");
    fx.ab(&["setup", "--remove"]).stdin("y\n").go().exits(77);
    assert_eq!(fx.home_state(), before);
    assert_eq!(fx.service_changes(), [""; 0]);
}

/// VERIFIES setup:second-run-changes-nothing
#[test]
fn second_run_changes_nothing() {
    // Setup runs the diagnosis, which fails where the kernel lets a program type
    // into its terminal. Such a host is not ready.
    let open = fs::read_to_string("/proc/sys/dev/tty/legacy_tiocsti");
    assert_ne!(
        open.unwrap_or_default().trim(),
        "1",
        "this host is not ready: the test needs the kernel setting dev.tty.legacy_tiocsti = 0"
    );
    let fx = fresh();
    fx.setup();
    assert!(fx.exists(UNIT));
    let before = fx.home_state();
    fx.write("systemd/calls", "");

    fx.ab(&["setup", "--yes"]).go().exits(0);
    // With nothing to change, no question is left.
    fx.ab(&["setup"]).go().exits(0);
    let object = fx.ab(&["setup", "--json"]).go().exits(0).json();
    assert!(changes(&object).is_empty(), "{object}");

    assert_eq!(fx.home_state(), before);
    assert_eq!(fx.service_changes(), [""; 0]);
}

/// VERIFIES setup:encrypted-storage-warns-about-its-keys
#[test]
fn encrypted_storage_warns_about_its_keys() {
    let fx = Fixture::new();
    fx.setup().never_says(&["encryption key"]);
    let storage = Storage::new(&fx, "nextcloud");
    fx.config(&storage.table);

    fx.setup()
        .says(&["nextcloud", "lost", "encryption key", "back"]);
    fx.setup().never_says(&["encryption key"]);
}

/// VERIFIES setup:status-names-each-listener
#[test]
fn status_names_each_listener() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    let server = demo_server();
    let demo = demo(&fx, &server);
    // A program that never answers holds the port of the other service.
    let port = fx.port();
    let _other = TcpListener::bind((Ipv4Addr::LOCALHOST, port)).expect("the port is free");
    fx.config(&format!(
        "{}[services.jira]\nurl = \"http://127.0.0.1:9\"\nport = {port}\ntoken = {{ file = \"{{root}}/secrets/demo\" }}\n",
        demo.table
    ));
    let state =
        |name: &str, port: u16, state: &str| (name.to_owned(), u64::from(port), state.to_owned());
    let mut stopped = [
        state("demo", demo.port, "not listening"),
        state("jira", port, "not listening"),
    ];
    assert_eq!(sorted(states(&fx)), stopped);

    let _gateway = fx.gateway(&[demo.port]);

    stopped[0].2 = "listening".to_owned();
    assert_eq!(sorted(states(&fx)), stopped);
    let plain = fx.ab(&["status"]).go().exits(0).stdout;
    for (name, port, state) in &stopped {
        assert!(
            plain.lines().any(|line| line.contains(name)
                && line.contains(&port.to_string())
                && line.contains(state)),
            "{plain}"
        );
    }
    let jail = fx
        .jail(&project, "\"$AB\" status --json")
        .go()
        .exits(0)
        .json();
    assert_eq!(jail["scope"], "jail");
}

fn sorted<T: Ord>(mut list: Vec<T>) -> Vec<T> {
    list.sort();
    list
}

/// VERIFIES setup:removal-leaves-the-files-of-the-user
#[test]
fn removal_leaves_the_files_of_the_user() {
    let fx = Fixture::new();
    let server = demo_server();
    let demo = demo(&fx, &server);
    fx.config(&format!(
        "[jail]\nwritable = [\"~/.new\", {{ path = \"~/.log\", kind = \"file\" }}]\n{}",
        demo.table
    ));
    fx.write("~/.config/project-env/github.com/acme/foo.env", "A=1\n");
    let kept = fx.home_state();
    fx.setup();
    fx.write("~/.new/file", "text\n");
    fx.write(format!("{STATE}/tokens/demo"), &fx.secret("stored"));
    assert!(fx.exists(UNIT) && fx.exists("systemd/active"));

    fx.ab(&["setup", "--remove"]).go().exits(77);
    assert!(fx.exists(UNIT) && fx.exists("systemd/active"));
    fx.ab(&["setup", "--remove", "--yes"]).go().exits(0);

    assert!(!fx.exists("systemd/active"), "{}", fx.read("systemd/calls"));
    assert!(
        !fx.exists("systemd/enabled"),
        "{}",
        fx.read("systemd/calls")
    );
    assert!(!fx.exists(UNIT) && !fx.exists(STATE));
    let after = fx.home_state();
    for (path, state) in &kept {
        if path.is_file() {
            assert_eq!(after.get(path), Some(state), "{}", path.display());
        }
    }
    assert_eq!(fx.read("~/.new/file"), "text\n");
    assert!(fx.exists("~/.log"));
}

/// What a command of the user manager prints.
fn systemctl(fx: &Fixture, args: &[&str]) -> String {
    let outcome = fx.start(&[&["systemctl", "--user"], args].concat()).go();
    outcome.exits(0).stdout.trim().to_owned()
}

/// VERIFIES setup:gateway-starts-with-the-session
#[test]
fn gateway_starts_with_the_session() {
    let fx = Fixture::on_this_host();
    let server = demo_server();
    let demo = demo(&fx, &server);
    fx.config(&demo.table);
    fx.setup();
    let process = || {
        let main = systemctl(&fx, &["show", "--property=MainPID", "--value", SERVICE]);
        main.parse::<u32>().expect("a process id")
    };
    let runs = |limit: Duration| {
        until(limit, "the gateway runs", || {
            states(&fx)
                .iter()
                .all(|(.., state)| state == "listening")
                .then_some(())
        });
    };
    runs(LIMIT);
    let first = process();

    signal("KILL", first);

    until(RESTART, "another process runs", || {
        (![0, first].contains(&process())).then_some(())
    });
    runs(RESTART);
    get(demo.port, "/api/a").is(200);

    // The user manager starts its default target at the login.
    assert_eq!(systemctl(&fx, &["is-enabled", SERVICE]), "enabled");
    let login = systemctl(&fx, &["list-dependencies", "--plain", "default.target"]);
    assert!(login.contains(SERVICE), "{login}");
}

/// VERIFIES setup:gateway-refuses-a-broken-start
#[test]
fn gateway_refuses_a_broken_start() {
    let fx = Fixture::on_this_host();
    let server = demo_server();
    let demo = demo(&fx, &server);
    let broken = format!("{}[jail]\nhidden = [\"~/open\n", demo.table);
    let file = fx.config(&demo.table);
    fx.setup();
    until(LIMIT, "the gateway runs", || {
        listens(demo.port).then_some(())
    });
    systemctl(&fx, &["stop", SERVICE]);
    until(LIMIT, "the port is closed", || {
        (!listens(demo.port)).then_some(())
    });

    fx.config(&broken);
    // A service that ends at once can make the start fail, which is no error.
    fx.start(&["systemctl", "--user", "restart", SERVICE]).go();
    let line = fx.read(&file).lines().count().to_string();
    let journal = [
        "journalctl",
        "--user",
        "--unit",
        SERVICE,
        "--no-pager",
        "--output=cat",
    ];
    until(LIMIT, "the journal names the file", || {
        assert!(!listens(demo.port), "the port is open");
        let text = fx.start(&journal).go().exits(0).stdout;
        (text.contains(file.to_str().unwrap()) && text.contains(&line)).then_some(())
    });

    fx.config(&demo.table);
    until(RESTART, "the port is open", || {
        listens(demo.port).then_some(())
    });
    get(demo.port, "/api/a").is(200);
}
