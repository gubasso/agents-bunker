//! The tests of `SPEC-skills.md`.

use serde_json::Value;

use crate::support::Fixture;
use crate::support::agent::Agent;

/// The skills that the program ships.
const SKILLS: [&str; 2] = ["agents-bunker-setup", "agents-bunker-use"];

fn show(fx: &Fixture, name: &str) -> String {
    fx.ab(&["skill", "show", name]).go().exits(0).stdout
}

/// The place where an agent finds a skill.
fn place(agent: &Agent, name: &str) -> String {
    let folder = agent.file["skills"].as_str().expect("a folder");
    format!("{folder}/{name}/SKILL.md")
}

/// VERIFIES skills:two-skills-are-shipped
#[test]
#[ignore = "proves that the program carries two skills that an agent can read in the jail; needs the text of both skills and `skill show`"]
fn two_skills_are_shipped() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    let version = fx.ab(&["--version"]).go().exits(0).stdout;
    let version = version.trim_end().rsplit(' ').next().expect("a version");

    let list = fx.ab(&["skill", "list"]).go().exits(0).stdout;
    for name in SKILLS {
        assert!(list.contains(name), "{list}");
        let text = show(&fx, name);
        let (head, body) = text
            .strip_prefix("---\n")
            .and_then(|rest| rest.split_once("\n---\n"))
            .unwrap_or_else(|| panic!("{name} has no front matter: {text}"));
        assert!(
            head.lines().any(|line| line == format!("name: {name}")),
            "{head}"
        );
        assert!(head.contains("description: "), "{head}");
        assert!(
            head.contains("metadata:") && head.contains(version),
            "{head}"
        );
        assert_ne!(body.trim(), "", "{name} is empty");

        let file = ["skill", "show", name, "--file", "SKILL.md"];
        assert_eq!(fx.ab(&file).go().exits(0).stdout, text);
        // An agent in the jail reads it with no installed skill.
        let command = format!("\"$AB\" skill show {name}");
        assert_eq!(fx.jail(&project, &command).go().exits(0).stdout, text);
    }
    fx.ab(&["skill", "show", "nope"]).go().exits(64);
}

/// VERIFIES skills:skills-land-for-the-user
#[test]
#[ignore = "proves that both skills land for each agent of the user; needs `setup skills`"]
fn skills_land_for_the_user() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    let agents = ["claude", "codex"].map(|name| Agent::install(&fx, name));
    // The command of the first agent is on the host, and only the configuration
    // names the second one.
    std::fs::remove_file(fx.bin.join(&agents[1].command)).expect("the command");
    let search = format!("command -v {}", agents[1].command);
    let found = fx.start(&["sh", "-c", &search]).go();
    assert_ne!(found.code, 0, "this host has a real agent: {found:#?}");
    fx.config("agents = [\"codex\"]\n");
    let command = ["setup", "skills"];
    let before = fx.home_state();

    fx.ab(&command).go().exits(77).says(&["--yes"]);
    let outcome = fx.ab(&["setup", "skills", "--print"]).go().exits(0);
    outcome.says(&SKILLS);
    assert_eq!(fx.home_state(), before);

    fx.ab(&["setup", "skills", "--yes"]).go().exits(0);

    for agent in &agents {
        for name in SKILLS {
            assert_eq!(fx.read(place(agent, name)), show(&fx, name));
        }
    }
    assert_eq!(
        fx.git(&project, &["status", "--porcelain", "--ignored"]),
        ""
    );
    // The agent finds them in the jail too.
    fx.setup();
    for agent in &agents {
        let test = format!("grep -q agents-bunker {}", place(agent, SKILLS[1]));
        fx.ab(&["run", "--profile", &agent.command, "--", "sh", "-c", &test])
            .dir(&project)
            .go()
            .exits(0);
    }
}

/// VERIFIES skills:skills-match-the-program
#[test]
#[ignore = "proves that an old skill gives a warning with the next step; needs `setup skills` and the skill check of `doctor`"]
fn skills_match_the_program() {
    let fx = Fixture::new();
    let claude = Agent::install(&fx, "claude");
    let install = || fx.ab(&["setup", "skills", "--yes"]).go().exits(0);
    let check = || {
        let report = fx.ab(&["doctor", "agents", "--json"]).go().exits(0).json();
        let checks: &Vec<Value> = report["checks"].as_array().expect("the checks");
        let check = checks.iter().find(|check| check["id"] == "skills-current");
        check.expect("the check runs").clone()
    };
    install();
    assert_eq!(check()["status"], "pass");

    let version = fx.ab(&["--version"]).go().exits(0).stdout;
    let version = version.trim_end().rsplit(' ').next().expect("a version");
    let file = place(&claude, SKILLS[0]);
    let text = fx.read(&file);
    let old = text.replacen(version, "0.0.1", 1);
    assert_ne!(old, text);
    fx.write(&file, &old);

    let check_of_old = check();
    assert_eq!(check_of_old["status"], "warn");
    let next = check_of_old["remediation"].as_str().expect("a next step");
    assert!(next.contains("agents-bunker setup skills"), "{next}");
    fx.ab(&["doctor", "agents"])
        .go()
        .exits(0)
        .says(&["skills-current", "agents-bunker setup skills"]);
    install();
    assert_eq!(check()["status"], "pass");
    assert_eq!(fx.read(&file), text);
}
