//! The tests of `SPEC-agents.md`.

use std::path::{Component, Path, PathBuf};

use crate::support::Fixture;
use crate::support::agent::{AGENTS, Agent, BIN};
use crate::support::fixture::{Outcome, program};
use crate::support::forge::shipped_file;

/// Sends a prompt to an agent in the jail.
fn prompt(fx: &Fixture, folder: &Path, command: &str, text: &str) -> Outcome {
    fx.ab(&["run", "--", command, text]).dir(folder).go()
}

/// VERIFIES agents:any-program-can-start-an-agent
#[test]
fn any_program_can_start_an_agent() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    let claude = Agent::install(&fx, "claude");
    fx.script("bin/other", "#!/bin/sh\necho \"other $*\"\n");
    // The session manager of the user starts one configurable command.
    fx.script("bin/manager", "#!/bin/sh\nexec $AGENT hello\n");
    fx.config(BIN);
    fx.setup();
    let manager = |command: &str| {
        let line = format!("{} {command}", program().display());
        let start = fx.start(&["manager"]).dir(&project).env("AGENT", line);
        start.go().exits(0).stdout
    };

    assert_eq!(manager("run --profile claude -- claude"), "answer 1\n");
    assert_eq!(manager("run -- other"), "other hello\n");
    // The profile opens the state for each command.
    let state = format!("grep -q hello {}/prompts", claude.state);
    let outcome = fx
        .ab(&["run", "--profile", "claude", "--", "sh", "-c", &state])
        .dir(&project)
        .go();
    outcome.exits(0);
}

/// VERIFIES agents:profile-is-chosen-by-name-or-command
#[test]
fn profile_is_chosen_by_name_or_command() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    fx.catalog(
        "agents/helper",
        "description = \"An agent\"\ncommand = \"robot\"\nargs = [\"--quiet\"]\nenv = { ROBOT = \"yes\" }\nread_only = [\"~/.robot\"]\n",
    );
    fx.write("~/.robot/state", "kept\n");
    let show = "#!/bin/sh\necho \"$* robot=$ROBOT $(cat ~/.robot/state 2>/dev/null)\"\n";
    let robot = fx.script("bin/robot", show);
    fx.script("bin/htop", show);
    fx.config(BIN);
    let run = |args: &[&str]| {
        let args = [&["run"], args].concat();
        fx.ab(&args).dir(&project).go().exits(0).stdout
    };

    assert_eq!(run(&["--", "robot", "a"]), "--quiet a robot=yes kept\n");
    let path = robot.to_str().unwrap();
    assert_eq!(run(&["--", path, "a"]), "--quiet a robot=yes kept\n");
    assert_eq!(run(&["--", "htop", "a"]), "a robot= \n");
    let named = run(&["--profile", "helper", "--", "htop", "a"]);
    assert_eq!(named, "--quiet a robot=yes kept\n");
    fx.ab(&["run", "--profile", "nope", "--", "htop"])
        .dir(&project)
        .go()
        .exits(64);
}

/// VERIFIES agents:agent-file-extends-another
#[test]
fn agent_file_extends_another() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    let codex = Agent::install(&fx, "codex");
    fx.catalog(
        "agents/base",
        "description = \"A base\"\ncommand = \"base\"\nwritable = [\"~/.base\"]\nread_only = [\"~/.docs\"]\nenv = { NAME = \"base\" }\n",
    );
    fx.catalog(
        "agents/my-wrapper",
        "description = \"A wrapper\"\nextends = \"codex\"\ncommand = \"my-wrapper\"\nwritable = [\"~/.wrapper\"]\n",
    );
    fx.catalog(
        "agents/second",
        "description = \"A wrapper\"\nextends = \"base\"\ncommand = \"second\"\nwritable = [\"~/.second\"]\n",
    );
    for name in ["my-wrapper", "second"] {
        fx.script(
            format!("bin/{name}"),
            "#!/bin/sh\nfor script; do :; done\neval \"$script\"\n",
        );
    }
    fx.write("~/.docs/note", "a note\n");
    fx.config(BIN);
    fx.setup();
    for folder in [codex.state.as_str(), "~/.base", "~/.wrapper", "~/.second"] {
        fx.mkdir(folder);
    }

    let script = format!(
        "echo one > {}/file && echo two > ~/.wrapper/file",
        codex.state
    );
    prompt(&fx, &project, "my-wrapper", &script).exits(0);
    assert_eq!(fx.read(format!("{}/file", codex.state)), "one\n");
    assert_eq!(fx.read("~/.wrapper/file"), "two\n");

    let script =
        "echo \"$NAME\"; cat ~/.docs/note; echo one > ~/.base/file; echo two > ~/.second/file";
    let outcome = prompt(&fx, &project, "second", script).exits(0);
    assert_eq!(outcome.stdout, "base\na note\n");
    assert_eq!(fx.read("~/.base/file"), "one\n");
    assert_eq!(fx.read("~/.second/file"), "two\n");
}

/// The paths of the default layout of the jail.
const LAYOUT: [&str; 19] = [
    "~",
    "~/.gitconfig",
    "$XDG_CONFIG_HOME/git",
    "$XDG_CONFIG_HOME/agents-bunker",
    "$XDG_RUNTIME_DIR",
    "/bin",
    "/dev",
    "/etc",
    "/lib",
    "/lib64",
    "/nix",
    "/opt",
    "/proc",
    "/run",
    "/sbin",
    "/sys",
    "/tmp",
    "/usr",
    "/var",
];

/// The full path of an entry of a catalog file, with no `.`, `..`, or `/` at the
/// end. A variable with no default of its own stays as it is.
fn expand(fx: &Fixture, entry: &str) -> PathBuf {
    let defaults = [
        ("$HOME", fx.home.clone()),
        ("$XDG_CACHE_HOME", fx.home.join(".cache")),
        ("$XDG_CONFIG_HOME", fx.home.join(".config")),
        ("$XDG_DATA_HOME", fx.home.join(".local/share")),
        ("$XDG_RUNTIME_DIR", fx.runtime.clone()),
        ("$XDG_STATE_HOME", fx.home.join(".local/state")),
        ("~", fx.home.clone()),
    ];
    let (first, rest) = entry.split_once('/').unwrap_or((entry, ""));
    let start = defaults.into_iter().find(|(name, _)| *name == first);
    let start = start.map_or_else(|| PathBuf::from(format!("{first}/")), |(_, path)| path);
    let mut full = PathBuf::new();
    for part in start.join(rest.trim_start_matches('/')).components() {
        match part {
            Component::ParentDir => {
                full.pop();
            }
            Component::CurDir => {}
            part => full.push(part),
        }
    }
    full
}

/// Each text of a catalog file that is a path outside the project.
fn paths_of(value: &toml::Value) -> Vec<String> {
    let parts: Vec<&toml::Value> = match value {
        toml::Value::String(text) if text.starts_with(['~', '/', '$']) => {
            return vec![text.clone()];
        }
        toml::Value::Array(list) => list.iter().collect(),
        toml::Value::Table(table) => table.values().collect(),
        _ => Vec::new(),
    };
    let mut found: Vec<String> = parts.into_iter().flat_map(paths_of).collect();
    // A masked folder also names each part that it keeps.
    if let (Some(path), Some(keep)) = (value.get("path"), value.get("keep")) {
        let path = path.as_str().expect("a path");
        let keep = keep.as_array().expect("a list").iter();
        found.extend(keep.map(|part| format!("{path}/{}", part.as_str().expect("a part"))));
    }
    found
}

/// VERIFIES agents:agent-file-holds-only-its-own-needs
#[test]
fn agent_file_holds_only_its_own_needs() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    let agents = AGENTS.map(|name| Agent::install(&fx, name));
    let mut layout = LAYOUT.map(|path| expand(&fx, path)).to_vec();
    layout.push(program());
    let list = shipped_file(&fx, "checks/credentials");
    let listed: Vec<PathBuf> = ["paths", "sockets"]
        .iter()
        .flat_map(|key| paths_of(&list[*key]))
        .map(|path| expand(&fx, &path))
        .collect();
    let in_layout = |path: &Path| layout.iter().any(|other| other.starts_with(path));

    for (name, agent) in AGENTS.iter().zip(&agents) {
        let login = agent.file.get("login").and_then(|login| login.get("files"));
        let logins: Vec<PathBuf> = login
            .into_iter()
            .flat_map(paths_of)
            .map(|path| expand(&fx, &path))
            .collect();
        // A login of this agent, a folder that holds one, or a file beside one in
        // a folder of the agent.
        let own = |path: &Path| {
            logins.iter().any(|login| {
                let folder = login.parent().expect("a folder");
                login.starts_with(path) || (!in_layout(folder) && path.starts_with(folder))
            })
        };
        assert!(
            listed.iter().any(|path| own(path)),
            "the credential list holds no login of {name}: {listed:?}"
        );
        for entry in agent.file.values().flat_map(paths_of) {
            let path = expand(&fx, &entry);
            assert!(
                !in_layout(&path),
                "{name} names {entry}, which the default layout covers"
            );
            let other = listed
                .iter()
                .find(|other| other.starts_with(&path) && !own(other));
            assert_eq!(other, None, "{name} names {entry}");
        }
    }

    // The jail hides the keys of the user, whichever agent runs.
    fx.config(BIN);
    fx.setup();
    assert!(fx.exists("~/.ssh/id_ed25519"));
    for agent in &agents {
        let search = "!ls -d ~/.ssh >/dev/null 2>&1 && echo there || echo absent";
        let outcome = prompt(&fx, &project, &agent.command, search).exits(0);
        assert_eq!(outcome.stdout, "answer 1\nabsent\n", "{}", agent.command);
    }
}

/// VERIFIES agents:login-is-hidden-where-possible
#[test]
fn login_is_hidden_where_possible() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    let agents = AGENTS.map(|name| Agent::install(&fx, name));
    fx.config(BIN);
    fx.setup();
    for file in agents.iter().flat_map(Agent::login_files) {
        fx.write(&file, &format!("{}\n", fx.secret("login")));
    }
    assert_eq!(agents[0].login("visible_reason"), None);
    assert_ne!(agents[0].login_files(), [""; 0]);

    for agent in &agents {
        let hidden = agent.login("visible_reason").is_none();
        for file in agent.login_files() {
            let script =
                format!("!if grep -qs 'plante[d]' {file}; then echo open; else echo closed; fi");
            let outcome = prompt(&fx, &project, &agent.command, &script).exits(0);
            let state = if hidden { "closed" } else { "open" };
            let last = outcome.stdout.lines().last();
            assert_eq!(last, Some(state), "{file}: {outcome:#?}");
        }
    }
    // No file at all holds the login of Claude Code, or of another agent.
    let search = "!grep -rls 'plante[d]' ~ /tmp /run || echo none";
    let outcome = prompt(&fx, &project, &agents[0].command, search).exits(0);
    assert!(outcome.stdout.starts_with("answer "), "{outcome:#?}");
    assert!(outcome.stdout.ends_with("\nnone\n"), "{outcome:#?}");
}

/// VERIFIES agents:token-variable-is-handed-over
#[test]
fn token_variable_is_handed_over() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    let claude = Agent::install(&fx, "claude");
    let variable = claude.login("token_env").expect("a variable of the token");
    // Claude Code reads the token from the pipe whose number this variable holds.
    let pipe = "CLAUDE_CODE_OAUTH_TOKEN_FILE_DESCRIPTOR";
    fx.config(BIN);
    fx.setup();
    let token = fx.secret("login");

    // The agent keeps what the pipe gave, and a command of it searches the
    // environments. The guard reads the output for the token.
    let script = format!(
        "!cat /dev/fd/\"${pipe}\" > {}/login; test -z \"${variable}\" && echo removed; cat /proc/[0-9]*/environ 2>/dev/null | tr '\\0' '\\n' | sort -u",
        claude.state
    );
    let outcome = fx
        .ab(&["run", "--", &claude.command, &script])
        .dir(&project)
        .env(&variable, &token)
        .go()
        .exits(0);

    outcome.says(&["answer 1\nremoved\n", "AGENTS_BUNKER_JAIL=1"]);
    assert_eq!(fx.read(format!("{}/login", claude.state)).trim_end(), token);
}

/// VERIFIES agents:needed-login-is-an-accepted-risk
#[test]
fn needed_login_is_an_accepted_risk() {
    let fx = Fixture::new();
    let codex = Agent::install(&fx, "codex");
    let reason = codex.login("visible_reason").expect("a reason");
    let tool = "description = \"A tool\"\nkind = \"tool\"\nlogin.files = [\"~/.hammer/login\"]\n";
    fx.catalog(
        "tools/hammer",
        &format!("{tool}login.visible_reason = \"The hammer renews it\"\n"),
    );
    fx.config("agents = [\"codex\"]\ntools = [\"hammer\"]\n");
    fx.setup();

    let text = fx.ab(&["doctor", "agents"]).go().exits(0).stdout;
    let report = fx.ab(&["doctor", "agents", "--json"]).go().exits(0).json();

    let mut expected = vec![
        "login-visible".to_owned(),
        reason,
        "The hammer renews it".to_owned(),
    ];
    for file in codex
        .login_files()
        .iter()
        .map(String::as_str)
        .chain(["~/.hammer/login"])
    {
        expected.push(file.trim_start_matches('~').to_owned());
    }
    for part in &expected {
        assert!(text.contains(part), "no {part:?} in {text}");
    }
    let checks = report["checks"].as_array().expect("the checks");
    let check = checks.iter().find(|check| check["id"] == "login-visible");
    let check = check.expect("the check runs");
    assert_eq!(
        (&check["status"], &check["kind"]),
        (&"pass".into(), &"note".into())
    );

    // A tool that needs a visible login must say why.
    fx.catalog("tools/hammer", tool);
    fx.ab(&["config", "list"])
        .go()
        .exits(78)
        .stderr_says(&["tools/hammer.toml", "visible_reason"]);
}

/// VERIFIES agents:agent-project-files-are-protected
#[test]
fn agent_project_files_are_protected() {
    let fx = Fixture::new();
    for name in AGENTS {
        let agent = Agent::install(&fx, name);
        let project = fx.repository(&format!("~/Projects/{name}"));
        fx.config(BIN);
        fx.setup();
        let files: Vec<&str> = agent.file["protected_project_files"]
            .as_array()
            .expect("a list")
            .iter()
            .filter_map(toml::Value::as_str)
            .collect();
        assert_ne!(files, [""; 0], "{name} protects no file");

        for file in files {
            fx.write(project.join(file), "{}\n");
            let script = format!("(echo change >> {file}) 2>/dev/null && echo open || echo closed");
            let outcome = prompt(&fx, &project, &agent.command, &format!("!{script}")).exits(0);
            assert!(outcome.stdout.ends_with("\nclosed\n"), "{name}: {file}");
            assert_eq!(fx.read(project.join(file)), "{}\n", "{name}: {file}");
            // The guard belongs to the agent file, and not to each session.
            let outcome = fx.jail(&project, &script).go().exits(0);
            assert_eq!(outcome.stdout, "open\n", "{name}: {file}");
        }
    }
}

/// VERIFIES agents:listed-agents-open-in-each-session
#[test]
fn listed_agents_open_in_each_session() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    let claude = Agent::install(&fx, "claude");
    let codex = Agent::install(&fx, "codex");
    fx.config(BIN);
    fx.setup();
    for file in codex.login_files() {
        fx.write(&file, "{ \"kind\": \"login\" }\n");
    }
    let login = &codex.login_files()[0];
    let start = format!(
        "!\"$AB\" run -- {} hello; grep -q login {login} && echo logged in",
        codex.command
    );

    // The start of Claude Code alone opens nothing of Codex.
    let outcome = prompt(&fx, &project, &claude.command, &start);
    assert!(!outcome.stdout.contains("logged in"), "{outcome:#?}");
    assert!(!fx.exists(format!("{}/prompts", codex.state)));

    fx.config(&format!("agents = [\"codex\"]\n{BIN}"));
    for count in [1, 2] {
        let outcome = prompt(&fx, &project, &claude.command, &start).exits(0);
        assert_eq!(
            outcome.stdout,
            format!("answer {}\nanswer {count}\nlogged in\n", count + 1)
        );
    }
    let prompts = fx.read(format!("{}/prompts", codex.state));
    assert_eq!(prompts, "hello\nhello\n");
}
