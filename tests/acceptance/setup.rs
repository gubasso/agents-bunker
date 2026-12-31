//! The tests of `SPEC-setup.md`.

use std::ffi::OsStr;
use std::fs;
use std::net::TcpListener;
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::time::Duration;

use serde_json::Value;

use crate::support::Fixture;
use crate::support::agent::Agent;
use crate::support::fixture::{RUNS, host_with_other_etc, listens, program};
use crate::support::http::get;
use crate::support::issuer::Issuer;
use crate::support::process::{LIMIT, signal, until};
use crate::support::service::{demo, demo_server};
use crate::support::storage::{RCLONE, Storage, storage_check, storage_table};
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
#[ignore = "proves that one `setup` makes a new host ready; needs `setup` to install the gateway in systemd"]
fn setup_makes_a_host_ready() {
    let fx = Fixture::on_this_host();
    let server = demo_server();
    let demo = demo(&fx, &server);
    let cache = fx.path("~/.cache/agents-bunker-test/new");
    let _ = fs::remove_dir_all(&cache);
    fx.config(&format!(
        "[jail]\nwrite = [\"{}/\"]\n{}",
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

/// Requires each command to stop where `HOME` is wrong, and to change nothing.
#[track_caller]
pub fn stops_with_a_wrong_home(lines: &[&str]) {
    let fx = Fixture::new();
    // The current folder holds a folder with the name of the relative path.
    let current = fx.mkdir("current");
    fx.mkdir(current.join("home"));
    let file = fx.write("a-file", "");
    let missing = fx.path("no-home");
    let before = fx.home_state();
    // A wrong program can take the home folder from the user database, so each
    // start has the shield.
    for line in lines {
        let args: Vec<&str> = line.split(' ').collect();
        for home in [
            None,
            Some(""),
            Some("home"),
            missing.to_str(),
            file.to_str(),
        ] {
            let mut start = fx.ab(&args).dir(&current).stdin("a token\n");
            start = start.without("HOME");
            if let Some(home) = home {
                start = start.env("HOME", home);
            }
            start.shielded().go().exits(78).stderr_says(&["HOME"]);
        }
    }
    assert!(!missing.exists(), "a new home folder");
    let entries = |folder: &Path| fs::read_dir(folder).expect("a folder").count();
    assert_eq!((entries(&current), entries(&current.join("home"))), (1, 0));
    assert_eq!(fx.home_state(), before);
    assert_eq!(fx.service_changes(), [""; 0]);
}

/// VERIFIES setup:setup-makes-a-host-ready
/// VERIFIES setup:setup-shows-its-changes-first
#[test]
#[ignore = "proves that `setup` ends with the diagnosis and the open steps; needs the open steps and the whole diagnosis"]
fn setup_ends_with_the_diagnosis_and_the_open_steps() {
    let fx = Fixture::new();
    let server = demo_server();
    let demo = demo(&fx, &server);
    let issuer = Issuer::start(&fx, Duration::from_mins(1));
    let port = fx.port();
    fx.catalog(
        "services/later",
        &format!(
            "description = \"A service\"\nport = {port}\nurl = \"{0}\"\nrules = []\ncredential = {{ header = \"A\", form = \"{{token}}\", renew = {{ method = \"rotate\", url = \"{0}/rotate\", every = \"7d\", token_field = \"token\" }} }}\ntest = {{ method = \"GET\", path = \"/\", status = 200 }}\nactions.read = {{ default = true, listed_only = false, covers = \"Each read\" }}\n",
            issuer.server.url
        ),
    );
    fx.config(&format!("{}[services.later]\nrotate = true\n", demo.table));
    // The user gave no first token of one service, and the diagnosis fails for the
    // other one, which has no token at its place.
    let step = ["agents-bunker setup token later"];
    fs::remove_file(fx.path("secrets/demo")).expect("the token");

    let before = fx.home_state();
    let look = || fx.ab(&["setup", "--check"]).go().exits(0).says(&step);
    look();
    assert_eq!(fx.home_state(), before);
    fx.ab(&["setup", "--yes"]).go().exits(78).says(&step);
    fx.ab(&["doctor"]).go().exits(78);
    // With nothing left to change, the step still waits.
    look();
}

/// VERIFIES setup:setup-makes-a-host-ready
#[test]
fn setup_creates_nothing_behind_a_link_to_nothing() {
    let fx = Fixture::new();
    // A link at the writable path, one above it, and a good one above it.
    let lines = "write = [\"~/.one/\", \"~/.two/tasks/\", \"~/.good/tasks/\"]\n";
    let tool = format!("description = \"A tool\"\nkind = \"tool\"\n{lines}");
    fx.catalog("tools/demo", &tool);
    for config in [format!("[jail]\n{lines}"), "tools = [\"demo\"]\n".into()] {
        fx.config(&config);
        let good = fx.mkdir(format!("disk/good-{}", config.len()));
        fx.link(fx.path("disk/one"), "~/.one");
        fx.link(fx.path("disk/two"), "~/.two");
        fx.link(&good, "~/.good");

        // The diagnosis of the setup can fail here, so the exit code is free.
        let outcome = fx.ab(&["setup", "--yes"]).go();

        // The path below a link holds the name of the link too.
        let text = format!("{}{}", outcome.stdout, outcome.stderr).replace("/.two/tasks", "");
        for link in ["/.one", "/.two"] {
            assert!(text.contains(link), "no {link}: {outcome:#?}");
        }
        for target in ["disk/one", "disk/two"] {
            assert!(!fx.exists(target), "{target} is new: {config}");
        }
        assert!(good.join("tasks").is_dir(), "{config}: {outcome:#?}");
    }
}

/// VERIFIES setup:setup-makes-a-host-ready
#[test]
fn setup_creates_nothing_behind_a_link_below_the_projects() {
    for user in [true, false] {
        for (link, target, more) in [
            ("out", "~/place", "tasks/"),
            ("out", "~/place", "deep/tasks/"),
            ("gone", "~/missing", ""),
            ("gone", "~/missing", "tasks/"),
        ] {
            let fx = Fixture::new();
            fx.mkdir("~/place");
            fx.link(fx.path(target), format!("~/Projects/links/{link}"));
            let entry = format!("/Projects/links/{link}/{more}");
            // The first path has no link on its way.
            let lines = format!("write = [\"~/.state/tasks/\", \"~{entry}\"]\n");
            if user {
                fx.config(&format!("[jail]\n{lines}"));
            } else {
                let tool = format!("description = \"A tool\"\nkind = \"tool\"\n{lines}");
                fx.catalog("tools/demo", &tool);
                fx.config("tools = [\"demo\"]\n");
            }

            // The diagnosis of the setup can fail here, so the exit code is free.
            let outcome = fx.ab(&["setup", "--yes"]).go();

            let case = format!("{entry}, user: {user}: {outcome:#?}");
            assert!(fx.exists("~/.state/tasks"), "{case}");
            let place = fs::read_dir(fx.path("~/place")).expect("the folder");
            assert_eq!(place.count(), 0, "a new path: {case}");
            assert!(!fx.exists("~/missing"), "a new target: {case}");
            // The path below the link holds the name of the link too.
            let mut text = format!("{}{}", outcome.stdout, outcome.stderr);
            if !more.is_empty() {
                text = text.replace(entry.trim_end_matches('/'), "");
            }
            let link = format!("/Projects/links/{link}");
            assert!(text.contains(&link), "no link: {case}");
        }
    }
}

/// VERIFIES setup:setup-makes-a-host-ready
#[test]
fn setup_with_a_wrong_home_changes_nothing() {
    stops_with_a_wrong_home(&["setup --yes"]);
}

/// VERIFIES setup:setup-makes-a-host-ready
#[test]
#[ignore = "proves that `setup` creates no state folder in a project; needs the stop of `setup` at a folder of the program in a project"]
fn setup_stops_with_its_folders_in_a_project() {
    let fx = Fixture::new();
    let state = fx.repository("~/Projects/a").join(".state");
    let run = |args: &[&str]| fx.ab(args).env("XDG_STATE_HOME", &state).go();

    for args in [&["setup", "--yes"][..], &["setup", "skills", "--yes"]] {
        run(args).exits(78).stderr_says(&["XDG_STATE_HOME"]);
    }
    run(&["setup", "--check"]).exits(0);
    assert!(!state.exists(), "a new state folder in the project");
}

/// VERIFIES setup:setup-makes-a-host-ready
#[test]
#[ignore = "proves that each form of `setup` stops with a wrong home folder; needs all forms of `setup`, and the text of the test follows the new rule later"]
fn each_form_of_setup_needs_a_home() {
    stops_with_a_wrong_home(&[
        "setup",
        "setup --check",
        "setup --print",
        "setup --remove --yes",
        "setup token demo",
        "setup skills --yes",
        "setup skills --print",
    ]);
}

/// VERIFIES setup:setup-shows-its-changes-first
#[test]
#[ignore = "proves that `setup` shows each change and waits for a yes; needs the list and the question of `setup`"]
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

    // A writable path of the configuration, and one of a tool file in use, is a
    // change too. The output says what comes at each one.
    fx.catalog(
        "tools/demo",
        "description = \"A tool\"\nkind = \"tool\"\nwrite = [\"~/.tool/state/\", \"~/.tool/log\"]\n",
    );
    fx.config(
        "tools = [\"demo\"]\n[jail]\nwrite = [\"~/.new/\", \"~/.log\", \"~/.other-*/\", \"!~/.closed/\"]\n",
    );
    let folders = ["/.new", "/.tool/state"];
    let files = ["/.log", "/.tool/log"];
    let kinds = |text: &str| {
        for (paths, kind, other) in [(folders, "folder", "file"), (files, "file", "folder")] {
            for path in paths {
                let mut lines = text.lines().filter(|line| line.contains(path));
                let said = lines.any(|line| line.contains(kind) && !line.contains(other));
                assert!(said, "{path} is no {kind}: {text}");
            }
        }
        for path in ["/.other", "/.closed"] {
            assert!(!text.contains(path), "{path}: {text}");
        }
    };
    let before = fx.home_state();
    kinds(&fx.ab(&["setup", "--check"]).go().exits(0).stdout);
    assert_eq!(fx.home_state(), before);
    // The diagnosis of the setup can fail here, so the exit code is free.
    kinds(&fx.ab(&["setup", "--yes"]).go().stdout);
    for folder in folders {
        assert!(fx.path(format!("~{folder}")).is_dir(), "{folder}");
    }
    for file in files {
        assert!(fx.path(format!("~{file}")).is_file(), "{file}");
    }
}

/// VERIFIES setup:setup-shows-its-changes-first
#[test]
#[ignore = "proves that `setup --check` names a missing first token; needs `setup --check` with its open steps"]
fn look_before_the_setup_shows_the_first_token() {
    let fx = fresh();
    fx.config("[services.gitlab]\nrotate = true\n");
    let before = fx.home_state();

    let outcome = fx.ab(&["setup", "--check"]).go().exits(0);

    for path in [UNIT, STATE] {
        let full = fx.path(path).display().to_string();
        let named = [path, &full]
            .iter()
            .any(|form| outcome.stdout.contains(form));
        assert!(named, "no {path}: {outcome:#?}");
    }
    outcome.says(&[SERVICE, "agents-bunker setup token gitlab"]);
    assert_eq!(fx.home_state(), before);
    assert_eq!(fx.service_changes(), [""; 0]);
}

/// VERIFIES setup:setup-needs-no-root
#[test]
#[ignore = "proves that `setup` never asks for root and leaves `/etc` as it is; needs the whole `setup` and the host checks of `doctor`"]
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
#[ignore = "proves that `setup` keeps a unit file of the user and shows the difference; needs `setup` to install the gateway in systemd"]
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
#[ignore = "proves that the user can place each file by hand; needs `setup --print` and `setup skills --print`"]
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

    // The setup of the skills prints the same object.
    let claude = Agent::install(&fx, "claude");
    let folder = claude.file["skills"].as_str().expect("a folder");
    let skills = ["agents-bunker-setup", "agents-bunker-use"].map(|name| {
        let text = fx.ab(&["skill", "show", name]).go().exits(0).stdout;
        (fx.path(format!("{folder}/{name}/SKILL.md")), text)
    });
    let before = fx.home_state();
    let args = ["setup", "skills", "--print", "--json"];
    let object = fx.ab(&args).go().exits(0).json();
    let files = object["files"].as_array().expect("the files");
    for (path, content) in &skills {
        let named = |file: &&Value| {
            let text = file["path"].as_str().expect("a path");
            fx.path(text) == *path
        };
        let file = files.iter().find(named);
        let file = file.unwrap_or_else(|| panic!("no {} in {object}", path.display()));
        assert_eq!(file["content"].as_str(), Some(content.as_str()));
        assert!(!file["mode"].is_null(), "{file}");
    }
    assert_eq!(fx.home_state(), before);
}

/// VERIFIES setup:setup-refuses-in-the-jail
#[test]
#[ignore = "proves that no form of `setup` changes anything from the jail; needs all forms of `setup`, and the text of the test follows the new rule later"]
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
    // The first start of a session creates its folders.
    fx.jail(&project, RUNS).go().exits(0);
    let before = fx.home_state();

    for (command, rest) in [
        ("setup", "--yes"),
        ("setup", ""),
        ("setup", "--remove --yes"),
        ("setup token", "demo"),
        ("setup skills", "--yes"),
        ("gateway restart", ""),
    ] {
        let named = format!("agents-bunker {command}");
        fx.jail(&project, &format!("echo text | \"$AB\" {command} {rest}"))
            .go()
            .exits(77)
            .stderr_says(&[&named, "user", "host"]);
    }
    for line in ["setup --check", "setup --print", "setup skills --print"] {
        fx.jail(&project, &format!("\"$AB\" {line}")).go().exits(0);
    }

    assert_eq!(fx.home_state(), before);
    assert_eq!(fx.service_changes(), [""; 0]);
}

/// VERIFIES setup:setup-without-a-terminal-needs-yes
#[test]
#[ignore = "proves that `setup` with no terminal needs `--yes`; needs the question of `setup` and `setup skills`, and the text of the test follows the new rule later"]
fn setup_without_a_terminal_needs_yes() {
    let fx = fresh();
    Agent::install(&fx, "claude");
    let before = fx.home_state();

    // An answer from a pipe is no yes.
    fx.ab(&["setup"])
        .stdin("y\n")
        .go()
        .exits(77)
        .says(&["--yes"]);
    let subcommands = ["setup", "setup skills"];
    for command in subcommands {
        let args: Vec<&str> = command.split(' ').collect();
        fx.ab(&args).stdin("y\n").go().exits(77);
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
#[ignore = "proves that a second `setup` changes nothing and asks nothing; needs `setup` to install the gateway in systemd"]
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

    assert_eq!(fx.home_state(), before);
    assert_eq!(fx.service_changes(), [""; 0]);
}

/// VERIFIES setup:encrypted-storage-warns-about-its-keys
#[test]
#[ignore = "proves that the user hears to back up the encryption key; needs the storage warning of `setup` and `doctor`"]
fn encrypted_storage_warns_about_its_keys() {
    let fx = Fixture::new();
    fx.setup().never_says(&["encryption key"]);
    let storage = Storage::new(&fx, "nextcloud");
    fx.config(&storage.table);

    fx.setup()
        .says(&["nextcloud", "lost", "encryption key", "back"]);
    fx.setup().never_says(&["encryption key"]);

    // The diagnosis says it each time, for each encrypted remote.
    let cloud = fx.mkdir("open").display().to_string();
    let config = format!("{}\n[open]\ntype = local\n", fx.read(RCLONE));
    fx.write(RCLONE, &config);
    let remote = format!("open:{cloud}");
    let (port, table) = storage_table(&fx, "plain", &remote, "encrypted = false\n");
    fx.config(&format!("{}{table}", storage.table));
    let _gateway = fx.gateway(&[storage.port, port]);
    for _ in 0..2 {
        fx.ab(&["doctor", "storage"])
            .go()
            .exits(0)
            .says(&["nextcloud", "key", "back"]);
        let message = storage_check(&fx, "storage-key-backup")["message"].to_string();
        assert!(message.contains("nextcloud"), "{message}");
        assert!(!message.contains("plain"), "{message}");
    }
}

/// VERIFIES setup:status-names-each-listener
#[test]
#[ignore = "proves that `status` tells if each service listens; needs `status`"]
fn status_names_each_listener() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    let server = demo_server();
    let demo = demo(&fx, &server);
    // A program that never answers holds the port of the other service.
    let port = fx.port();
    let _other = TcpListener::bind(("127.0.0.2", port)).expect("the port is free");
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

    // The text says on which side the command runs, and where nothing is enabled.
    let status = |side: &str| {
        let outcome = if side == "jail" {
            fx.jail(&project, "\"$AB\" status").go()
        } else {
            fx.ab(&["status"]).go()
        };
        let text = outcome.exits(0).stdout.to_lowercase();
        let mut words = text.split(|letter: char| !letter.is_ascii_alphanumeric());
        assert!(words.any(|word| word == side), "no {side}: {text}");
        text
    };
    assert_ne!(status("host"), status("jail"));
    fx.config("");
    assert_eq!(states(&fx), []);
    for side in ["host", "jail"] {
        let text = status(side);
        let mut words = text.split(|letter: char| !letter.is_ascii_alphanumeric());
        assert!(words.any(|word| ["no", "none"].contains(&word)), "{text}");
        assert!(text.contains("service"), "{text}");
    }
}

fn sorted<T: Ord>(mut list: Vec<T>) -> Vec<T> {
    list.sort();
    list
}

/// VERIFIES setup:status-names-each-listener
#[test]
#[ignore = "proves that a session starts and says that the gateway does not run; needs this line in `run`"]
fn session_starts_without_the_gateway() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    let server = demo_server();
    let demo = demo(&fx, &server);
    let run = || {
        let outcome = fx.ab(&["run", "--", "true"]).dir(&project).go().exits(0);
        outcome.stderr.to_lowercase()
    };

    fx.config(&demo.table);
    let text = run();
    let says = |line: &str| {
        ["gateway", "not run", "agents-bunker doctor"]
            .iter()
            .all(|part| line.contains(part))
    };
    assert!(text.lines().any(says), "no line on the gateway: {text}");
    fx.config("");
    let text = run();
    assert!(!text.contains("gateway"), "{text}");
}

/// VERIFIES setup:removal-leaves-the-files-of-the-user
#[test]
#[ignore = "proves that the uninstall keeps each file of the user; needs `agents-bunker uninstall`, and the text of the test follows the new rule later"]
fn removal_leaves_the_files_of_the_user() {
    let fx = Fixture::new();
    let server = demo_server();
    let demo = demo(&fx, &server);
    fx.config(&format!(
        "[jail]\nwrite = [\"~/.new/\", \"~/.log\"]\n{}",
        demo.table
    ));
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
    // A file that is gone is no folder, so it counts here.
    let after = fx.home_state();
    for (path, state) in &kept {
        if !path.is_dir() {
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

/// VERIFIES setup:removal-leaves-the-files-of-the-user
#[test]
#[ignore = "proves that the uninstall keeps session files and a changed skill; needs `agents-bunker uninstall`, and the text of the test follows the new rule later"]
fn removal_leaves_the_files_of_the_sessions_and_a_changed_skill() {
    let fx = Fixture::new();
    let agents = ["claude", "codex"].map(|name| Agent::install(&fx, name));
    fx.setup();
    fx.ab(&["setup", "skills", "--yes"]).go().exits(0);
    let skills = agents.each_ref().map(|agent| {
        let folder = agent.file["skills"].as_str().expect("a folder");
        ["agents-bunker-setup", "agents-bunker-use"]
            .map(|name| fx.path(format!("{folder}/{name}/SKILL.md")))
    });
    assert!(skills.iter().flatten().all(|skill| skill.is_file()));
    let changed = &skills[1][0];
    let text = format!("{}\nA line of the user\n", fx.read(changed));
    fx.write(changed, &text);
    let beside = skills[0][0].parent().and_then(Path::parent);
    let beside = fx.write(beside.expect("a folder").join("own/SKILL.md"), "own\n");
    let kept = fx.write(format!("{}/prompts", agents[1].state), "hello\n");

    let outcome = fx.ab(&["setup", "--remove", "--yes"]).go().exits(0);

    let all = format!("{}\n{}", outcome.stdout, outcome.stderr);
    let folder = fx.path(&agents[1].state).display().to_string();
    assert!(
        [&folder, &agents[1].state]
            .iter()
            .any(|form| all.contains(*form)),
        "no folder of the sessions in {all}"
    );
    assert_eq!(fx.read(&kept), "hello\n");
    assert_eq!(fx.read(changed), text);
    assert_eq!(fx.read(&beside), "own\n");
    let left: Vec<_> = skills
        .iter()
        .flatten()
        .filter(|skill| skill.exists())
        .collect();
    assert_eq!(left, [changed]);
}

/// VERIFIES setup:gateway-starts-with-the-session
#[test]
#[ignore = "proves that the gateway starts at login and after a crash; needs `setup` to install the gateway in systemd"]
fn gateway_starts_with_the_session() {
    let fx = Fixture::on_this_host();
    let server = demo_server();
    let demo = demo(&fx, &server);
    let folder = fx.runtime.join("agents-bunker-test");
    let _ = fs::remove_dir_all(&folder);
    let opens = format!("[jail]\nwrite = [\"{}/\"]\n", folder.display());
    fx.config(&format!("{opens}{}", demo.table));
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

    // A boot leaves the runtime folder empty.
    systemctl(&fx, &["stop", SERVICE]);
    fs::remove_dir_all(&folder).expect("the folder of the setup");
    systemctl(&fx, &["start", SERVICE]);
    until(RESTART, "the folder is back", || {
        folder.is_dir().then_some(())
    });
    let mode = folder.metadata().expect("the folder").mode();
    assert_eq!(mode & 0o777, 0o700);
    let project = fx.path("~/Projects/agents-bunker-test");
    let _ = fs::remove_dir_all(&project);
    fx.repository("~/Projects/agents-bunker-test");
    fx.jail(&project, "true").go().exits(0);
}

/// VERIFIES setup:gateway-starts-with-the-session
/// VERIFIES setup:setup-refuses-in-the-jail
#[test]
fn gateway_run_ends_with_its_code() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    let server = demo_server();
    let demo = demo(&fx, &server);
    let file = fx.config(&format!("{}[jail]\nshow = [\"!~/open\n", demo.table));
    let broken = fx.gateway(&[]);
    until(LIMIT, "the log names the file", || {
        broken.log().contains(file.to_str()?).then_some(())
    });
    assert_eq!(broken.output(), "", "the log is on stderr only");
    drop(broken);
    fx.config(&demo.table);

    fx.ab(&["gateway", "run"])
        .env("XDG_DATA_HOME", "data")
        .go()
        .exits(78)
        .stderr_says(&["XDG_DATA_HOME"]);
    for name in ["TERM", "HUP", "INT"] {
        let mut gateway = fx.gateway(&[demo.port]);
        signal(name, gateway.process.0.id());
        let status = gateway.process.wait(LIMIT);
        assert_eq!(status.code(), Some(0), "{name}: {}", gateway.log());
        assert_eq!(gateway.output(), "", "{name}: the log is on stderr only");
    }
    // Only the gateway ran so far, so it created the state folder.
    let state = fx.path(STATE).metadata().expect("the state folder");
    assert_eq!(state.mode() & 0o777, 0o700);
    fx.jail(&project, "\"$AB\" gateway run")
        .go()
        .exits(77)
        .stderr_says(&["ask", "user"]);
}

/// VERIFIES setup:gateway-refuses-a-broken-start
#[test]
#[ignore = "proves that a broken configuration opens no port until it is corrected; needs `setup` to install the gateway in systemd"]
fn gateway_refuses_a_broken_start() {
    let fx = Fixture::on_this_host();
    let server = demo_server();
    let demo = demo(&fx, &server);
    let broken = format!("{}[jail]\nshow = [\"!~/open\n", demo.table);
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
