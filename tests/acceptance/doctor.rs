//! The tests of `SPEC-doctor.md`.

use std::fs::{self, Permissions};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixListener;
use std::path::Path;

use serde_json::{Value, json};

use crate::config::{server_in, server_table};
use crate::support::agent::{Agent, BIN};
use crate::support::fixture::{Fixture, Outcome, host_tool, host_with_other_etc, names_the_start};
use crate::support::forge::shipped_file;
use crate::support::service::{demo, demo_server, token_file};
use crate::support::storage::Storage;
use crate::support::x_server::beside_x_server;

/// Each check with its category and its kind.
const CHECKS: [(&str, &str, &str); 36] = [
    ("system-supported", "host", "hard"),
    ("setup-complete", "host", "hard"),
    ("program-place", "host", "note"),
    ("protocols-file", "host", "soft"),
    ("nix-trusted-user", "host", "soft"),
    ("config-valid", "config", "hard"),
    ("permissions-opened", "config", "note"),
    ("project-tables", "config", "soft"),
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
    ("services-answer", "network", "hard"),
    ("client-settings", "network", "hard"),
    ("permissions-match", "network", "hard"),
    ("token-present", "tokens", "hard"),
    ("first-token", "tokens", "soft"),
    ("token-files-private", "tokens", "hard"),
    ("secret-files-private", "tokens", "hard"),
    ("token-renewal", "tokens", "hard"),
    ("token-expiry", "tokens", "soft"),
    ("storage-encrypted", "storage", "hard"),
    ("storage-delete-hides", "storage", "hard"),
    ("storage-key-backup", "storage", "note"),
    ("storage-answers", "storage", "hard"),
    ("secret-names", "secrets", "soft"),
    ("login-visible", "agents", "note"),
    ("login-source", "agents", "note"),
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

/// Runs the diagnosis in the jail, with a category or with none. The checks of
/// the category `jail` look for an X server, so they get a network of their own.
#[track_caller]
fn doctor_in_the_jail(fx: &Fixture, folder: &Path, args: &str) -> Value {
    let start = fx.jail(folder, &format!("\"$AB\" doctor {args} --json"));
    let start = if args.is_empty() || args.starts_with("jail") {
        start.own_network()
    } else {
        start
    };
    report(&start.go())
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
#[ignore = "proves that each check shows its state and its correction; needs the network checks of `doctor`"]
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

/// VERIFIES doctor:check-names-its-next-step
/// VERIFIES doctor:only-enabled-parts-are-checked
#[test]
fn gateway_check_follows_the_gateway() {
    const ID: &str = "gateway-running";
    let fx = Fixture::new();
    let server = demo_server();
    let demo = demo(&fx, &server);
    fx.config(&demo.table);
    let before = fx.home_state();

    let outcome = fx.ab(&["doctor", "network"]).go().exits(78);
    let says = |line: &str| line.contains(ID) && line.contains("fail");
    assert!(outcome.stdout.lines().any(says), "{outcome:#?}");
    let report = doctor(&fx, &["network"]);
    is(&report, ID, "fail", &[]);
    let next = find(&report, ID)["remediation"].as_str();
    assert!(next.is_some_and(names_the_start), "{next:?}");
    assert_eq!(fx.home_state(), before);

    let gateway = fx.gateway(&[demo.port]);
    is(&doctor(&fx, &["network"]), ID, "pass", &[]);
    drop(gateway);

    fx.config("");
    let report = doctor(&fx, &["network"]);
    assert!(!ids(&report).contains(&ID), "{report:#}");
}

/// VERIFIES doctor:trusted-nix-user-warns
#[test]
#[ignore = "proves that a trusted user of Nix gives a warning; needs the host checks of `doctor`"]
fn trusted_nix_user_warns() {
    let fx = Fixture::new();
    // The stub takes the place of `nix`, and keeps the arguments of each call.
    let calls = fx.path("calls");
    let answers = |script: &str| {
        let _ = fs::remove_file(&calls);
        let log = calls.display();
        fx.script(
            "bin/nix",
            &format!("#!/bin/sh\necho \"$*\" >> '{log}'\n{script}\n"),
        );
        let report = doctor(&fx, &["host"]);
        // Without this option, Nix also says yes for a store with no daemon.
        let asked = fx.read(&calls);
        for call in asked.lines() {
            assert!(call.contains("store info --store daemon --json"), "{call}");
        }
        report
    };
    let says = |answer: &str| format!("echo '{answer}'");
    let yes = says(r#"{"trusted":true,"url":"daemon","version":"2.28.3"}"#);

    for script in [
        yes.clone(),
        says(r#"{"trusted":1,"url":"daemon"}"#),
        // The program waits for a slow answer.
        format!("sleep 2; {yes}"),
    ] {
        let texts = ["trusted-users", "root", "group"];
        is(&answers(&script), "nix-trusted-user", "warn", &texts);
    }
    for script in [
        says(r#"{"trusted":false,"url":"daemon"}"#),
        says(r#"{"trusted":0,"url":"daemon"}"#),
        says(r#"{"url":"daemon","version":"2.28.3"}"#),
        says("trusted: yes"),
        "echo 'error: cannot connect to the daemon' >&2; exit 1".to_owned(),
        // This answer comes too late.
        format!("sleep 8; {yes}"),
    ] {
        is(&answers(&script), "nix-trusted-user", "pass", &[]);
    }

    // A host with no `nix` has only these programs.
    let few = fx.mkdir("few");
    for name in ["env", "bash", "git", "bwrap"] {
        fx.link(host_tool(name), few.join(name));
    }
    fx.link(host_tool("bash"), few.join("sh"));
    fx.link(fx.path("bin/systemctl"), few.join("systemctl"));
    fx.set_env("PATH", &few);
    is(&doctor(&fx, &["host"]), "nix-trusted-user", "pass", &[]);
}

/// VERIFIES doctor:doctor-changes-nothing
#[test]
#[ignore = "proves that the diagnosis changes no file and no service; needs the token checks of `doctor`"]
fn doctor_changes_nothing() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    let server = demo_server();
    let demo = demo(&fx, &server);
    fx.config(&format!(
        "[jail]\nwrite = [\"~/.missing/\"]\n{}",
        demo.table
    ));
    let store = fx.mkdir("~/.local/state/agents-bunker/tokens");
    set_mode(&store, 0o755);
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
    let jail = doctor_in_the_jail(&fx, &project, "");
    assert_eq!(jail["scope"], "jail");
    fx.config(&format!(
        "[jail]\nwrite = [\"~/.missing/\"]\n{}",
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
#[ignore = "proves that one category runs only its own checks; needs all categories of `doctor`"]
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
#[ignore = "proves that the exit code follows the worst check and `--strict`; needs the secret and network checks of `doctor`"]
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

    // A hard check fails beside the warning, because no gateway runs.
    let server = demo_server();
    fx.config(&demo(&fx, &server).table);
    let report = doctor(&fx, &[]);
    is(&report, "secret-names", "warn", &[]);
    is(&report, "gateway-running", "fail", &[]);
    assert_eq!(report["status"], "fail");
    fx.ab(&["doctor"]).go().exits(78);
    fx.ab(&["doctor", "--strict"]).go().exits(78);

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
#[ignore = "proves that `doctor` knows if it runs on the host or in the jail; needs the jail checks of `doctor` on both sides"]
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
    for mark in ["", "1"] {
        let start = fx.ab(&["doctor", "jail", "--json"]).own_network();
        let start = if mark.is_empty() {
            start
        } else {
            start.env("AGENTS_BUNKER_JAIL", mark)
        };
        assert_eq!(side(&report(&start.go())), "host", "{mark:?}");
    }

    let start = fx.ab(&["doctor", "jail", "--scope", "jail", "--json"]);
    assert_eq!(side(&report(&start.own_network().go())), "jail");
    let host = doctor_in_the_jail(&fx, &project, "jail --scope host");
    assert_eq!(side(&host), "host");
}

/// VERIFIES doctor:only-enabled-parts-are-checked
#[test]
#[ignore = "proves that `doctor` skips each part that is not enabled; needs the storage, network, and token checks of `doctor`"]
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
#[ignore = "proves that each reason that stops the jail is named; needs the start checks of `doctor jail`"]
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

    // The same with the setting that holds the limit, in a user namespace of the
    // test. The program itself runs with no special right.
    let limit = "import ctypes, os, sys
with open('/proc/sys/user/max_user_namespaces', 'w') as setting: setting.write('0')
ctypes.CDLL(None).prctl(47, 4, 0, 0, 0)
os.execvp(sys.argv[1], sys.argv[1:])";
    let outer = [
        "bwrap",
        "--unshare-user",
        "--cap-add",
        "ALL",
        "--dev-bind",
        "/",
        "/",
        "--",
        "python3",
        "-c",
        limit,
    ];
    let refused = |outer: &[&str]| {
        let outer = outer.iter().map(|&word| word.to_owned()).collect();
        let start = fx.ab(&["doctor", "jail", "--json"]).under(outer);
        report(&start.go().exits(78))
    };
    let report = refused(&outer);
    is(&report, "jail-starts", "fail", &["max_user_namespaces"]);
    let check = find(&report, "jail-starts");
    let numbers: Vec<u64> = format!("{} {}", check["message"], check["remediation"])
        .split(|letter: char| !letter.is_alphanumeric())
        .filter_map(|word| word.parse().ok())
        .collect();
    assert!(numbers.contains(&0), "no value: {check}");
    assert!(numbers.iter().any(|&number| number > 0), "{check}");

    // A kernel before Linux 6.2 has no setting against the injection.
    let outer = [
        "bwrap",
        "--dev-bind",
        "/",
        "/",
        "--tmpfs",
        "/proc/sys/dev/tty",
        "--",
    ];
    let report = refused(&outer);
    is(&report, "terminal-injection", "fail", &[]);
    let next = find(&report, "terminal-injection")["remediation"].to_string();
    assert!(next.to_lowercase().contains("kernel"), "{next}");

    // This version works, so only its number is wrong.
    let real = host_tool("bwrap");
    let old = format!(
        "#!/bin/sh\nif [ \"$1\" = --version ]; then echo 'bubblewrap 0.11.2'; exit; fi\nexec '{}' \"$@\"\n",
        real.display()
    );
    fx.script("bin/bwrap", &old);
    let report = refused(&[]);
    is(&report, "jail-starts", "fail", &["bwrap", "0.12.0"]);

    // The start of the jail fails for another reason.
    fx.script(
        "bin/bwrap",
        "#!/bin/sh\nif [ \"$1\" = --version ]; then echo 'bubblewrap 99.0.0'; exit; fi\n\
         echo 'bwrap: the first made-up line' >&2\necho 'the second line' >&2\nexit 1\n",
    );
    let report = refused(&[]);
    is(
        &report,
        "jail-starts",
        "fail",
        &["bwrap: the first made-up line"],
    );
}

/// Whether a line of the output names a pattern and the number of its paths.
fn counts(text: &str, pattern: &str, count: &str) -> bool {
    text.lines().any(|line| {
        line.split_once(pattern).is_some_and(|(before, after)| {
            format!("{before} {after}")
                .split(|letter: char| !letter.is_ascii_alphanumeric())
                .any(|word| word == count)
        })
    })
}

/// VERIFIES doctor:write-patterns-are-counted
#[test]
fn lines_of_both_lists_are_counted() {
    let fx = Fixture::new();
    for file in [
        "~/work/a.key",
        "~/work/one.toml",
        "~/work/two.toml",
        "~/work/testdata/b.key",
        "~/Projects/foo/c.key",
        "~/.tool/d.key",
    ] {
        fx.write(file, "content\n");
    }
    fx.catalog(
        "tools/demo",
        "description = \"A tool\"\nkind = \"tool\"\nwrite = [\"~/.tool/\"]\n",
    );
    let run = |lists: &str| {
        fx.config(&format!("tools = [\"demo\"]\n[jail]\n{lists}\n"));
        let text = fx.ab(&["doctor", "jail"]).go().stdout;
        let report = doctor(&fx, &["jail"]);
        let message = find(&report, "write-patterns")["message"].to_string();
        (text, message, report)
    };
    let work = "write = [\"~/work/\"]";

    // A place outside the projects with no wildcard has no number, and neither has
    // a folder above them.
    for (lists, place) in [(work, "/work"), ("write = [\"~/\"]", "~/")] {
        let (_, message, report) = run(lists);
        is(&report, "write-patterns", "pass", &[]);
        assert!(!message.contains(place), "{message}");
    }

    // A line with no start names each folder where it acts.
    let (text, message, report) = run(&format!("{work}\nshow = [\"!*.key\"]"));
    assert!(counts(&text, "!*.key", "3"), "{text}");
    is(&report, "write-patterns", "pass", &[]);
    for output in [&text, &message] {
        for folder in ["/Projects", "/work"] {
            assert!(output.contains(folder), "no {folder}: {output}");
        }
        assert!(!output.contains("/.tool"), "{output}");
    }

    // The number leaves out what a later line takes back.
    for (lists, numbers) in [
        (
            format!("{work}\nshow = [\"!*.key\", \"testdata/\"]"),
            &[("!*.key", "2"), ("testdata/", "1")][..],
        ),
        (
            "show = [\"~/work/*.toml\", \"!~/work/two.toml\"]".to_owned(),
            &[("~/work/*.toml", "1"), ("!~/work/two.toml", "1")],
        ),
        (
            "show = [\"~/Projects/foo/\"]".to_owned(),
            &[("~/Projects/foo/", "1")],
        ),
        (
            "write = [\"~/Projects/\"]".to_owned(),
            &[("~/Projects/", "1")],
        ),
    ] {
        let (text, _, report) = run(&lists);
        for (line, number) in numbers {
            assert!(counts(&text, line, number), "{line}: {text}");
        }
        is(&report, "write-patterns", "pass", &[]);
    }

    // A line that matches nothing warns, in each list. A path behind a link in the
    // projects is no match.
    fx.link(fx.path("~/work"), "~/Projects/foo/deploy");
    for (lists, line) in [
        (
            "write = [\"~/work/\", \"~/Projects/old.ws/\"]",
            "~/Projects/old.ws/",
        ),
        ("show = [\"~/work/*.none\"]", "~/work/*.none"),
        ("show = [\"!*.none\"]", "!*.none"),
        (
            "show = [\"~/Projects/foo/deploy/a.key\"]",
            "~/Projects/foo/deploy/a.key",
        ),
    ] {
        let (text, _, report) = run(lists);
        assert!(counts(&text, line, "0"), "{line}: {text}");
        is(&report, "write-patterns", "warn", &[line]);
    }
}

/// VERIFIES doctor:write-patterns-are-counted
#[test]
fn write_patterns_are_counted() {
    let fx = Fixture::new();
    for name in ["a.ws", "b.ws", "group/c.ws", "plain"] {
        fx.mkdir(format!("~/Projects/{name}"));
    }
    let run = |patterns: &str| {
        fx.config(&format!("[jail]\nwrite = [{patterns}]\n"));
        let text = fx.ab(&["doctor", "jail"]).go().stdout;
        (text, doctor(&fx, &["jail"]))
    };
    let (text, report) = run("\"~/Projects/**/*.ws\"");
    assert!(counts(&text, "~/Projects/**/*.ws", "3"), "{text}");
    is(&report, "write-patterns", "pass", &[]);

    let (text, report) = run("\"~/Projects/**/*.ws\", \"~/Projects/old.ws\"");
    assert!(counts(&text, "~/Projects/**/*.ws", "3"), "{text}");
    assert!(counts(&text, "~/Projects/old.ws", "0"), "{text}");
    is(&report, "write-patterns", "warn", &["~/Projects/old.ws"]);

    // The number leaves out what a later line takes back. A `!` line counts each
    // path that it closes, also where no line before it opens the path.
    let all = "~/Projects/**/*.ws";
    for (patterns, numbers, status) in [
        (
            vec![all, "!~/Projects/group"],
            [("~/Projects/**/*.ws", "2"), ("!~/Projects/group", "1")],
            "pass",
        ),
        (
            vec![all, "!~/Projects/plain"],
            [("~/Projects/**/*.ws", "3"), ("!~/Projects/plain", "1")],
            "pass",
        ),
        (
            vec![all, "!~/Projects/none"],
            [("~/Projects/**/*.ws", "3"), ("!~/Projects/none", "0")],
            "warn",
        ),
        (
            vec!["!~/Projects/a.ws", all],
            [("!~/Projects/a.ws", "0"), ("~/Projects/**/*.ws", "3")],
            "warn",
        ),
    ] {
        let (text, report) = run(&format!("\"{}\"", patterns.join("\", \"")));
        for (pattern, number) in numbers {
            assert!(counts(&text, pattern, number), "{pattern}: {text}");
        }
        is(&report, "write-patterns", status, &[]);
        if status == "warn" {
            let empty = numbers.iter().find(|(_, number)| *number == "0");
            is(&report, "write-patterns", "warn", &[empty.unwrap().0]);
        }
    }

    // A wildcard that starts above the projects opens nothing in them, so the line
    // counts only a match outside.
    let line = "~/**/*.ws/";
    for (number, status) in [("0", "warn"), ("1", "pass")] {
        let (text, report) = run(&format!("\"{line}\""));
        assert!(counts(&text, line, number), "{text}");
        let named = if status == "warn" { &[line][..] } else { &[] };
        is(&report, "write-patterns", status, named);
        fx.mkdir("~/place.ws");
    }
}

/// VERIFIES doctor:jail-shows-no-secret
#[test]
#[ignore = "proves that a login or a host socket that a session sees is a failure; needs the secret checks of `doctor jail` and the rest of their list"]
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
    for name in [
        "/.ssh",
        "/.gnupg",
        "/gh/",
        "/.codex",
        "/.aws",
        "/.docker/",
        "/.cargo/credentials",
        "/uv/credentials",
        "/rclone/",
        "/sops",
        "/.netrc",
        "/.git-credentials",
        "/git/credentials",
        "/agents-bunker/tokens",
        "/syncthing",
    ] {
        assert!(
            credentials
                .iter()
                .any(|path| format!("{path}/").contains(name)),
            "{credentials:?}"
        );
    }
    for name in [
        "docker",
        "/git/credential/socket",
        "/.git-credential-cache/socket",
        "/var/lib/incus/unix.socket",
        "/var/lib/lxd/unix.socket",
        "/var/snap/lxd/common/lxd/unix.socket",
    ] {
        assert!(
            sockets.iter().any(|path| path.contains(name)),
            "no {name}: {sockets:?}"
        );
    }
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
    fx.config("[jail]\nshow = [\"~/.config/\"]\n");
    is(
        &jail(),
        "no-credentials",
        "fail",
        &[login.trim_start_matches('~')],
    );

    // The login of a cloud tool, and a folder that only the user names.
    fx.write("~/.aws/credentials", "a login\n");
    fx.write("~/.config/foo-secrets/key", "a key\n");
    fx.config(
        "[jail]\nshow = [\"~/.aws/\", \"~/.config/foo-secrets/\"]\n\
         [doctor]\ncredential_paths = [\"~/.config/foo-secrets\"]\n",
    );
    is(
        &jail(),
        "no-credentials",
        "fail",
        &["/.aws", "/.config/foo-secrets"],
    );

    // The user adds a path and a socket.
    fx.write("~/.docs/key", "a key\n");
    let _socket = UnixListener::bind(fx.path("~/.docs/socket")).expect("a socket");
    let open = "[jail]\nshow = [\"~/.docs/\"]\n";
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

    // A session file is no file of the host, so its path can be in the list.
    fx.catalog(
        "tools/client",
        "description = \"A tool\"\nkind = \"tool\"\nsession_files = [{ path = \"~/.client\", content = \"shown\\n\" }]\n",
    );
    fx.config(&format!(
        "agents = [\"opencode\"]\ntools = [\"client\"]\n{BIN}[doctor]\ncredential_paths = [\"~/.client\", \"~/.config/opencode/service.json\"]\n"
    ));
    fx.setup();
    assert_eq!(fx.can(&project, &["grep -q shown ~/.client"]), [true]);
    is(&jail(), "no-credentials", "pass", &[]);
}

/// VERIFIES doctor:jail-shows-no-secret
#[test]
#[ignore = "proves that only a socket that accepts the user is a failure; needs the socket check of `doctor jail`"]
fn socket_counts_where_the_user_can_connect() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    // The program gets a folder of the test in the place of this one of the host.
    let system = fx.mkdir("system");
    let jail = || {
        let outer = ["bwrap", "--dev-bind", "/", "/", "--bind"].map(str::to_owned);
        let place = [system.display().to_string(), "/var/tmp".to_owned()];
        let outer = [&outer[..], &place, &["--".to_owned()]].concat();
        let start = fx.jail(&project, "\"$AB\" doctor jail --json");
        report(&start.own_network().under(outer).go())
    };
    let [first, second] = ["first", "second"].map(|name| {
        let socket = fx.mkdir(system.join(name)).join("socket");
        let listener = UnixListener::bind(socket).expect("a socket");
        listener.set_nonblocking(true).expect("no wait");
        listener
    });
    set_mode(system.join("second/socket"), 0o400);
    let both = "[doctor]\nsocket_paths = [\"/var/tmp/first/socket\", \"/var/tmp/second/socket\"]\n";
    fx.config(both);

    let report = jail();

    let texts = ["jail.show", "!/var/tmp/first"];
    is(&report, "no-host-sockets", "fail", &texts);
    let check = find(&report, "no-host-sockets").to_string();
    assert!(!check.contains("/var/tmp/second"), "{check}");
    for listener in [first, second] {
        assert!(listener.accept().is_err(), "the check opened a connection");
    }
    // The check passes with that line.
    fx.config(&format!("[jail]\nshow = [\"!/var/tmp/first/\"]\n{both}"));
    is(&jail(), "no-host-sockets", "pass", &[]);
}

/// VERIFIES jail:unlisted-path-is-absent
#[test]
#[ignore = "proves that a jail that differs from its configuration is named; needs the layout check of `doctor jail`"]
fn layout_that_does_not_hold_is_named() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    for name in ["open", "closed"] {
        fx.mkdir(format!("~/{name}"));
    }
    let lists = |projects: &str, write: &str, show: &str| {
        format!("[jail]\nprojects = [{projects}]\nwrite = [\"{write}/\"]\nshow = [\"{show}/\"]\n")
    };
    let own = "\"~/Projects\"";
    fx.config(&lists(own, "~/open", "~/closed"));
    // The jail stays the same, and the diagnosis reads another configuration.
    let file = project.join("other.toml");
    let run = |config: &str, before: &str| {
        fx.write(&file, &format!("version = 1\n{config}"));
        let script = format!(
            "{before} AGENTS_BUNKER_CONFIG_FILE={} \"$AB\" doctor jail --json",
            file.display()
        );
        report(&fx.jail(&project, &script).own_network().go())
    };

    let same = lists(own, "~/open", "~/closed");
    is(&run(&same, ""), "layout-holds", "pass", &[]);
    for (config, before, name) in [
        (lists(own, "~/closed", "~/open"), "", "/closed"),
        (lists(own, "~/closed", "~/open"), "", "/open"),
        (lists(own, "~/open/none", "~/closed"), "", "/open/none"),
        (
            lists("\"~/Projects\", \"~/other\"", "~/open", "~/closed"),
            "",
            "/other",
        ),
        (same, "SSH_AUTH_SOCK=/none", "SSH_AUTH_SOCK"),
    ] {
        is(&run(&config, before), "layout-holds", "fail", &[name]);
    }
    assert!(!fx.exists("~/open/none"), "the diagnosis wrote a folder");
}

/// VERIFIES doctor:desktop-refuses-the-jail
#[test]
#[ignore = "proves that an open X server is a failure with its correction; needs the desktop check of `doctor jail`"]
fn desktop_refuses_the_jail() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    let desktop = |open: bool| {
        let start = fx.jail(&project, "\"$AB\" doctor jail --json");
        let start = start.under(beside_x_server(&fx, open)).own_network();
        let report = report(&start.go());
        find(&report, "desktop-closed").clone()
    };

    let closed = desktop(false);
    assert_eq!(closed["status"], "pass", "{closed}");

    let open = desktop(true);
    assert_eq!(open["status"], "fail", "{open}");
    let next = open["remediation"].as_str().expect("a correction");
    assert!(next.contains("-nolisten local"), "{next}");
    // The environment and the system can name the user differently here.
    let system = fx.start(&["id", "-un"]).go().exits(0).stdout;
    let rule = "xhost -si:localuser:";
    let named = ["ada", system.trim_end()].map(|user| next.contains(&format!("{rule}{user}")));
    assert!(named.contains(&true), "{next}");
    assert!(next.replace(rule, "").contains("xhost -"), "{next}");
}

/// VERIFIES doctor:permissions-behave-as-configured
#[test]
#[ignore = "proves that a gateway with other permissions is a failure; needs the network checks of `doctor` in the jail"]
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
        let start = fx
            .ab(&["gateway", "run"])
            .env("AGENTS_BUNKER_CONFIG_FILE", &other);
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

    // A link keeps a project table from counting. The projects folder itself can
    // be a link.
    let real = fx.mkdir("~/data/projects");
    fx.link(&real, "~/work");
    fx.mkdir(real.join("foo"));
    for (projects, status) in [("~/data/projects", "warn"), ("~/work", "pass")] {
        fx.config(&format!(
            "[jail]\nprojects = [\"{projects}\"]\n\
             [projects.\"~/work/foo\".env]\nTEST_SERVER = \"of-foo\"\n"
        ));
        let texts = ["~/work/foo", "realpath"];
        let texts = if status == "warn" { &texts[..] } else { &[] };
        let outcome = fx.ab(&["doctor", "config"]).go().exits(0);
        outcome.says(texts);
        is(&doctor(&fx, &["config"]), "project-tables", status, texts);
    }

    // Two tables that name the same folder have no effect either.
    let names = ["~/work/foo", "~/data/projects/foo"];
    let tables = names.map(|name| server_table(name, "of-foo"));
    fx.config(&format!(
        "[jail]\nprojects = [\"~/data/projects\", \"~/work\"]\n{}",
        tables.concat()
    ));
    let texts = [names[0], names[1], "join"];
    fx.ab(&["doctor", "config"]).go().exits(0).says(&texts);
    is(&doctor(&fx, &["config"]), "project-tables", "warn", &texts);
    assert_eq!(server_in(&fx, &real.join("foo")), "unset");
}

/// VERIFIES doctor:config-check-survives-a-broken-file
#[test]
#[ignore = "proves that a broken file gives each problem with its line; needs the full list of problems in `doctor config`"]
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
    let outcome = outcome.says(&[file.to_str().unwrap()]);
    no_values(&outcome, &report);

    // A file that does not parse gives its own error and no other one.
    fx.config("nope = 1\n[jail]\nprojects = [\"~/work\"]\nshow = [\"!~/open\n");
    let outcome = fx.ab(&["doctor", "config"]).go().exits(78);
    let outcome = outcome.says(&["config.toml"]).names_line(5);
    more_follows(&outcome);
    let report = doctor(&fx, &["config"]);
    no_values(&outcome, &report);
    assert_eq!(report["problems_complete"], false);
    let problems = report["problems"].as_array().expect("the problems");
    assert_eq!(problems.len(), 1, "{problems:#?}");
    assert_eq!(problems[0]["line"], 5);

    // The other categories run what needs no configuration, and name the rest.
    fx.config("nope = 1\n");
    let whole = doctor(&fx, &[]);
    for id in ids(&whole) {
        assert!(WITHOUT_CONFIGURATION.contains(&id), "{id} ran");
    }
    let skipped = whole["skipped"].as_array().expect("the list");
    let plain = fx.ab(&["doctor"]).go().exits(78).stdout;
    for id in [
        "setup-complete",
        "project-tables",
        "jail-starts",
        "secret-names",
    ] {
        assert!(skipped.contains(&json!(id)), "{skipped:?}");
        assert!(plain.contains(id), "{plain}");
    }
}

/// Requires the output of a configuration with an error: it holds no value and no
/// default, and says when the values show.
#[track_caller]
fn no_values(outcome: &Outcome, report: &Value) {
    let text = format!("{}{}", outcome.stdout, outcome.stderr);
    for value in ["jail.projects=", "~/work", "~/Projects"] {
        assert!(!text.contains(value), "{value} is in {text}");
    }
    let says = |line: &str| line.contains("value") && line.contains("correct");
    assert!(text.to_lowercase().lines().any(says), "{text}");
    for list in ["settings", "session_env"] {
        assert_eq!(report[list], json!([]), "{list}");
    }
    assert!(report["problems_complete"].is_boolean(), "{report:#}");
}

/// Requires the line which says that more checks follow.
#[track_caller]
fn more_follows(outcome: &Outcome) {
    let says = |line: &str| {
        ["more", "follow", "left out"]
            .iter()
            .any(|word| line.contains(word))
    };
    assert!(outcome.stdout.lines().any(says), "{outcome:#?}");
}

/// VERIFIES doctor:config-check-survives-a-broken-file
#[test]
#[ignore = "proves that each broken file is named, also when checks are left out; needs the full list of problems in `doctor config`"]
fn config_check_names_each_file_and_what_follows() {
    let fx = Fixture::new();
    let run = || {
        let outcome = fx.ab(&["doctor", "config"]).go().exits(78);
        let report = doctor(&fx, &["config"]);
        fx.ab(&["doctor", "config", "--json"]).go().exits(78);
        no_values(&outcome, &report);
        (outcome, report)
    };
    let has = |report: &Value, texts: &[&str]| {
        let problems = report["problems"].as_array().expect("the problems");
        problems.iter().any(|problem| {
            let all = format!("{} {}", problem["origin"], problem["message"]);
            texts.iter().all(|text| all.contains(text))
        })
    };

    // Two services share a port. The check of it concerns more than one key.
    let port = fx.port().to_string();
    let names_port = |text: &str| {
        [port.as_str(), "one.port", "two.port"]
            .iter()
            .any(|name| text.contains(name))
    };
    let services = ["one", "two"].map(|name| {
        let (_, token) = token_file(&fx, name);
        format!("[services.{name}]\ntemplate = \"github\"\nport = {port}\ntoken = {token}\n")
    });
    fx.config(&services.concat());
    let (outcome, report) = run();
    assert!(names_port(&outcome.stdout), "{outcome:#?}");
    assert!(names_port(&report["problems"].to_string()), "{report:#}");
    assert_eq!(report["problems_complete"], true, "{report:#}");

    // Beside an unknown key, the command can leave that check out, and says so.
    fx.config(&format!("nope = 1\n{}", services.concat()));
    let (outcome, report) = run();
    assert!(outcome.stdout.contains("nope"), "{outcome:#?}");
    assert!(has(&report, &["nope"]), "{report:#}");
    if !names_port(&outcome.stdout) {
        more_follows(&outcome);
    }
    if !names_port(&report["problems"].to_string()) {
        assert_eq!(report["problems_complete"], false, "{report:#}");
    }

    // A tool with no catalog file.
    fx.config("tools = [\"foo\"]\n");
    let (outcome, report) = run();
    assert!(has(&report, &["foo"]), "{report:#}");
    assert_eq!(report["problems_complete"], false, "{report:#}");
    more_follows(&outcome);

    // The output names each broken catalog file, also beside an error of the
    // configuration, which can be in another place.
    for name in ["mine", "yours"] {
        fx.catalog(&format!("tools/{name}"), "description = \"open\n");
    }
    let other = fx.path("other.toml");
    fx.set_env("AGENTS_BUNKER_CONFIG_FILE", &other);
    let other = other.to_str().expect("a path of text");
    let tools = [("tools/mine.toml", ""), ("tools/yours.toml", "")];
    for (key, more) in [("", None), ("nope = 1\n", Some((other, "nope")))] {
        let tables = "tools = [\"mine\", \"yours\"]\n";
        fx.write("other.toml", &format!("version = 1\n{key}{tables}"));
        let (outcome, report) = run();
        assert!(outcome.stdout.contains(other), "{outcome:#?}");
        for (file, text) in more.into_iter().chain(tools) {
            assert!(outcome.stdout.contains(file), "{file}: {outcome:#?}");
            assert!(has(&report, &[file, text]), "{file}: {report:#}");
        }
        assert_eq!(report["problems_complete"], false, "{report:#}");
        more_follows(&outcome);
    }
}

/// VERIFIES doctor:secret-names-in-projects-warn
#[test]
#[ignore = "proves that a file such as `.env.local` in a project gives a warning; needs the secret checks of `doctor`"]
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
        "!.env.local",
        "jail.show",
    ]);
    let warns = |texts: &[&str]| is(&doctor(&fx, &["secrets"]), "secret-names", "warn", texts);
    let passes = || is(&doctor(&fx, &["secrets"]), "secret-names", "pass", &[]);
    warns(&["/foo/.env.local"]);

    // An agent file hides the file only where the configuration lists it.
    let show = "show = [\"!~/Projects/foo/.env.local\"]\n";
    let agent = format!("description = \"An agent\"\ncommand = \"robot\"\n{show}");
    fx.catalog("agents/robot", &agent);
    warns(&["/foo/.env.local"]);
    fx.config("agents = [\"robot\"]\n");
    passes();
    // The line that the warning shows.
    let line = "[jail]\nshow = [\"!.env.local\"]\n";
    fx.config(line);
    passes();

    fx.write(project.join("deep/.env"), "A=1\n");
    let report = doctor(&fx, &["secrets"]);
    is(
        &report,
        "secret-names",
        "warn",
        &["/foo/deep/.env", "!.env"],
    );
    assert!(!report.to_string().contains(".env.local"), "{report}");
    fs::remove_file(project.join("deep/.env")).expect("the file goes");

    // A link warns where a session can read the file at its end.
    fx.write("~/open/settings", "A=1\n");
    fx.link(fx.path("~/open/settings"), project.join(".envrc.local"));
    passes();
    let open = |more: &str| fx.config(&format!("[jail]\nshow = [\"~/open/\"{more}]\n"));
    fs::remove_file(&file).expect("the file goes");
    open("");
    let report = doctor(&fx, &["secrets"]);
    is(&report, "secret-names", "warn", &["/foo/.envrc.local"]);
    let real = fx.path("~/open/settings");
    let lines = [
        "!~/open/settings".to_owned(),
        format!("!{}", real.display()),
    ];
    let text = report.to_string();
    assert!(lines.iter().any(|line| text.contains(line)), "{report}");
    open(", \"!~/open/settings\"");
    passes();

    fx.write(&file, "A=1\n");
    fx.config("[doctor]\nsecret_names = [\"*.key\"]\n");
    let report = doctor(&fx, &["secrets"]);
    is(&report, "secret-names", "warn", &["/foo/deep/other.key"]);
    assert!(!report.to_string().contains(".env.local"), "{report}");
}

/// VERIFIES doctor:protocols-file-is-checked
#[test]
#[ignore = "proves that a missing `/etc/protocols` gives a warning with the correction; needs the host checks of `doctor`"]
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
