//! The tests of `SPEC-program.md`.

use serde_json::{Value, json};

use crate::support::Fixture;
use crate::support::fixture::{Outcome, RAN, RUNS, changes, names_the_start};
use crate::support::forge::Forge;
use crate::support::service::{demo, demo_server, token_file};

/// Each command of the program.
const COMMANDS: [&str; 28] = [
    "run",
    "gateway",
    "status",
    "setup",
    "setup tools",
    "setup tool",
    "setup token",
    "setup skills",
    "doctor",
    "config",
    "config list",
    "config get",
    "config options",
    "config migrate",
    "catalog",
    "catalog list",
    "catalog view",
    "service",
    "service list",
    "service explain",
    "service test",
    "service command",
    "project",
    "project secrets-path",
    "skill",
    "skill list",
    "skill show",
    "",
];

fn words(line: &str) -> Vec<&str> {
    line.split_whitespace().collect()
}

/// VERIFIES program:agent-holds-no-credential
#[test]
fn agent_holds_no_credential() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    let github = Forge::github(&fx);
    fx.config(&github.table);
    fx.write(project.join("known"), "planted-known\n");
    let _gateway = fx.gateway(&[github.port]);

    // The output of the start function holds no planted secret, or it fails the
    // test. The pattern of the search does not match its own text.
    let outcome = fx
        .jail(
            &project,
            "env; cat /proc/[0-9]*/environ /proc/[0-9]*/cmdline 2>/dev/null | tr '\\0' '\\n'
             echo == fi''les
             grep -rlsE 'plante[d]-' /etc /home /opt /root /run /srv /tmp /var \"$HOME\" | sort -u
             echo == login
             gh api user --jq .login",
        )
        .go()
        .exits(0);

    let (processes, rest) = outcome.stdout.split_once("== files\n").expect("the files");
    assert!(
        processes.contains("AGENTS_BUNKER_JAIL=1"),
        "no process shows"
    );
    assert_eq!(
        rest,
        format!("{}\n== login\nada\n", project.join("known").display())
    );
}

/// VERIFIES program:exit-codes-are-fixed
#[test]
fn exit_codes_are_fixed() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    let server = demo_server();
    let demo = demo(&fx, &server);
    fx.config(&demo.table);
    let code = |line: &str| fx.ab(&words(line)).dir(&project).go();

    code("--version").exits(0);
    code("config list").exits(0);
    for wrong in [
        "status --nope",
        "nope",
        "service nope",
        "catalog view",
        "run",
        "run --",
    ] {
        code(wrong).exits(64);
    }
    code("service test demo").exits(69);
    fx.ab(&["run", "--", "true"]).dir(&fx.root).go().exits(70);
    fx.jail(&project, "exit 3").go().exits(3);
    fx.jail(&project, "kill -s TERM $$").go().exits(143);
    fx.jail(&project, "\"$AB\" setup --yes").go().exits(77);
    code("setup").exits(77);
    fx.config("nope = 1\n");
    code("config list").exits(78);
    code("doctor config").exits(78);

    // A soft check warns about a name in a project.
    fx.config("");
    fx.write(project.join(".env.local"), "A=1\n");
    code("doctor secrets").exits(0);
    code("doctor secrets --strict").exits(1);
}

/// VERIFIES program:help-on-every-command
#[test]
fn help_on_every_command() {
    let fx = Fixture::new();
    fx.config("nope = 1\n");
    fx.write("systemd/answer", "offline\n");

    for command in COMMANDS {
        let outcome = fx.ab(&words(&format!("{command} --help"))).go().exits(0);
        // The command can stand on the line of the word or below it.
        let place = outcome.stdout.to_lowercase().find("usage");
        let usage = place
            .and_then(|place| outcome.stdout.get(place..))
            .unwrap_or_else(|| panic!("`{command}` prints no usage: {outcome:#?}"));
        assert!(
            usage.contains(format!("agents-bunker {command}").trim_end()),
            "{usage}"
        );
    }
    let outcome = fx.ab(&[]).go().exits(64);
    assert_eq!(outcome.stdout, "");
    outcome.stderr_says(&["usage", "agents-bunker"]);
    let version = fx.ab(&["--version"]).go().exits(0).stdout;
    let version = version.trim_end().rsplit(' ').next().expect("a version");
    assert_eq!(version.split('.').count(), 3, "{version}");
}

/// VERIFIES program:json-is-versioned
#[test]
fn json_is_versioned() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    let server = demo_server();
    let demo = demo(&fx, &server);
    fx.config(&demo.table);
    fx.catalog(
        "tools/hammer",
        "description = \"A tool\"\nkind = \"tool\"\nhost_files = [{ path = \"~/.hammer.sh\", content = \"a\\n\" }]\n",
    );
    let _gateway = fx.gateway(&[demo.port]);
    let explain = format!("service explain GET {}/api/a", server.url);

    for line in [
        "status",
        "config list",
        "config get jail.projects",
        "config options",
        "catalog list",
        "service list",
        "service test demo",
        &explain,
        "project secrets-path",
        "setup --print",
        "setup tools",
        "setup --check",
        "setup --yes",
        "setup skills --yes",
        "setup tool hammer --yes",
        "doctor",
        "doctor config",
    ] {
        let args = [&words(line)[..], &["--json"]].concat();
        let outcome = fx.ab(&args).dir(&project).go();
        // The whole output is one object, or this fails.
        let object = outcome.json();
        assert!(object.get("error").is_none(), "{line}: {object}");
        if line.starts_with("setup ") && !["setup --print", "setup tools"].contains(&line) {
            changes(&object);
        }
        // A diagnosis can fail, and prints its result. Setup runs it too.
        if !line.starts_with("doctor") && line != "setup --yes" {
            outcome.exits(0);
        }
    }
}

/// VERIFIES program:json-errors-are-objects
#[test]
fn json_errors_are_objects() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    let server = demo_server();
    let demo = demo(&fx, &server);
    fx.config(&demo.table);
    let fails = |outcome: Outcome, code: i32, kind: &str| {
        let outcome = outcome.exits(code);
        assert_eq!(outcome.stdout, "", "{kind}");
        let error = outcome.error();
        assert_eq!(error["kind"], kind, "{error}");
        for key in ["message", "remediation"] {
            assert!(
                error[key].as_str().is_some_and(|text| !text.is_empty()),
                "{kind} has no {key}: {error}"
            );
        }
        error
    };
    let run = |line: &str| fx.ab(&words(line)).go();

    let error = fails(run("service test nope --json"), 64, "unknown-service");
    let message = error["message"].as_str().expect("a text");
    assert!(message.contains("nope"), "{message}");
    fails(run("status --nope --json"), 64, "usage");
    fails(run("config get jail.nope --json"), 64, "usage");
    fails(run("project secrets-path --json"), 64, "not-a-repository");
    fails(run("service test demo --json"), 69, "gateway-down");
    {
        // The service answers with another status than its test expects.
        let file = "~/.config/agents-bunker/services/demo.toml";
        let text = fx.read(file);
        fx.write(file, &text.replace("status = 200", "status = 204"));
        let _gateway = fx.gateway(&[demo.port]);
        let outcome = run("service test demo --json").exits(69);
        assert_eq!(outcome.json()["result"], "fail");
        assert_eq!(outcome.error()["kind"], "service-failed");
    }
    let jail = fx.jail(&project, "\"$AB\" setup --json").go();
    fails(jail, 77, "refused-in-jail");
    fails(run("setup --json"), 77, "needs-a-yes");
    fx.config("nope = 1\n");
    fails(run("config list --json"), 78, "invalid-config");
    fx.config("");
    fx.write("systemd/answer", "offline\n");
    fails(run("status --json"), 69, "unsupported-system");
}

/// VERIFIES program:an-error-names-its-next-step
#[test]
fn an_error_names_its_next_step() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    let server = demo_server();
    let demo = demo(&fx, &server);
    fx.config(&demo.table);

    let stopped = fx
        .ab(&["service", "test", "demo"])
        .go()
        .exits(69)
        .stderr_says(&["gateway"]);
    assert!(names_the_start(&stopped.stderr), "{stopped:#?}");
    fx.ab(&["service", "test", "nope"])
        .go()
        .exits(64)
        .stderr_says(&["nope", "agents-bunker service list"]);
    fx.ab(&["setup"]).go().exits(77).stderr_says(&["--yes"]);
    fx.ab(&["config", "get", "nope"])
        .go()
        .exits(64)
        .stderr_says(&["nope", "agents-bunker config options"]);
    fx.config("[jail]\nwritable = [\"~/none\"]\n");
    fx.jail(&project, RUNS)
        .go()
        .exits(70)
        .stderr_says(&["/none", "agents-bunker setup"])
        .never_says(&[RAN]);
    fx.config("nope = 1\n");
    fx.ab(&["service", "list"])
        .go()
        .exits(78)
        .stderr_says(&["nope", "agents-bunker doctor config"]);
}

/// VERIFIES program:output-holds-no-secret
#[test]
fn output_holds_no_secret() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    let github = Forge::github(&fx);
    // The start function and the end of the fixture search each output and the
    // log of the gateway, which holds what systemd puts in the journal.
    let (_, first) = token_file(&fx, "file");
    let token = fx.path("secrets/file");
    let command = format!("cat {}", token.display());
    for (source, name) in [
        (first, token.to_str().unwrap()),
        (format!("{{ command = \"{command}\" }}"), command.as_str()),
    ] {
        let table = format!(
            "[services.github]\nport = {}\ntoken = {source}\n",
            github.port
        );
        fx.config(&table);
        let mut gateway = fx.gateway(&[github.port]);
        let refused = |outcome: Outcome| outcome.exits(69).says(&[name]);
        refused(fx.ab(&["service", "test", "github", "--json"]).go());
        refused(fx.ab(&["service", "test", "github"]).go());
        fx.ab(&["doctor", "tokens"]).go().says(&[name]);
        fx.ab(&["config", "list"]).go().exits(0).says(&[name]);
        // The gateway writes about a source that gives nothing.
        fx.jail(&project, "gh api user").go();
        assert!(gateway.process.ended().is_none(), "the gateway ended");
    }
    assert!(
        github.api.lines().contains(&"GET /user".to_owned()),
        "{:?}",
        github.api.lines()
    );
}

/// VERIFIES program:linux-with-systemd-only
#[test]
fn linux_with_systemd_only() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    // In the jail, no command needs the user manager.
    fx.jail(&project, "\"$AB\" config list")
        .go()
        .exits(0)
        .says(&["jail.projects"]);
    let before = fx.home_state();
    let stops = || {
        for command in [
            "setup --yes",
            "status",
            "config list",
            "service list",
            "catalog list",
            "gateway",
        ] {
            fx.ab(&words(command))
                .go()
                .exits(69)
                .stderr_says(&["systemd"]);
        }
        fx.jail(&project, RUNS)
            .go()
            .exits(69)
            .stderr_says(&["systemd"])
            .never_says(&[RAN]);
        for command in ["--help", "--version", "status --help"] {
            fx.ab(&words(command)).go().exits(0);
        }
        let report = fx.ab(&["doctor", "host", "--json"]).go().exits(78).json();
        let check = report["checks"]
            .as_array()
            .expect("the checks")
            .iter()
            .find(|check| check["id"] == "system-supported")
            .cloned();
        assert_eq!(
            check.map_or(Value::Null, |check| check["status"].clone()),
            json!("fail")
        );
    };

    for answer in ["offline", "unknown", ""] {
        fx.write("systemd/answer", &format!("{answer}\n"));
        stops();
    }
    fx.script("bin/systemctl", "#!/bin/sh\nexit 1\n");
    stops();
    assert_eq!(fx.home_state(), before);
}
