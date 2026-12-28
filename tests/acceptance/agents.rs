//! The tests of `SPEC-agents.md`.

use std::os::unix::fs::MetadataExt;
use std::os::unix::net::UnixListener;
use std::path::{Component, Path, PathBuf};

use crate::support::Fixture;
use crate::support::agent::{AGENTS, Agent, BIN};
use crate::support::fixture::{Outcome, RAN, RUNS, program};
use crate::support::forge::shipped_file;
use crate::support::http::{Answer, Server};
use crate::support::process::Session;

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

/// VERIFIES agents:arguments-reach-the-command-unchanged
#[test]
fn arguments_reach_the_command_unchanged() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    let show = "#!/bin/sh\nprintf '%s\\n' \"$@\"\n";
    fx.script("bin/show-args", show);
    fx.script("bin/show-more", show);
    fx.catalog(
        "agents/more",
        "description = \"An agent\"\ncommand = \"show-more\"\nargs = [\"--first\", \"of the file\"]\n",
    );
    fx.config(BIN);

    let own = ["--", "--help", "--profile", "x"];
    let odd = ["", "two words", "$HOME *", "--", "-h", "--"];
    for (start, args, before) in [
        (&["show-args"][..], &own[..], &[][..]),
        (&["--", "show-args"], &own, &[]),
        (&["show-args"], &odd, &[]),
        (&["show-more"], &own, &["--first", "of the file"]),
        (
            &["--profile", "more", "show-args"],
            &own,
            &["--first", "of the file"],
        ),
    ] {
        let line = [&["run"], start, args].concat();
        let outcome = fx.ab(&line).dir(&project).go().exits(0);
        let expected = [before, args].concat().join("\n") + "\n";
        assert_eq!(outcome.stdout, expected, "{line:?}");
    }
}

/// VERIFIES agents:profile-is-chosen-by-name-or-command
#[test]
fn profile_is_chosen_by_name_or_command() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    fx.catalog(
        "agents/helper",
        "description = \"An agent\"\ncommand = \"robot\"\nargs = [\"--quiet\"]\nenv = { ROBOT = \"yes\" }\nread_only = [\"~/.robot\"]\n\
         session_files = [{ path = \"~/.robot.client\", content = \"of the agent\\n\" }, { path = \"~/.robot/client\", content = \"of the agent\\n\" }]\n",
    );
    fx.write("~/.robot/state", "kept\n");
    fx.write("~/.robot/client", "of the user\n");
    fx.write("~/.robot.client", "of the user\n");
    let show =
        "#!/bin/sh\necho \"$* robot=$ROBOT\" $(cat ~/.robot/state ~/.robot.client 2>/dev/null)\n";
    let robot = fx.script("bin/robot", show);
    fx.script("bin/htop", show);
    fx.config(BIN);
    let run = |args: &[&str]| {
        let args = [&["run"], args].concat();
        fx.ab(&args).dir(&project).go().exits(0).stdout
    };

    let used = "--quiet a robot=yes kept of the agent\n";
    assert_eq!(run(&["--", "robot", "a"]), used);
    let path = robot.to_str().unwrap();
    assert_eq!(run(&["--", path, "a"]), used);
    assert_eq!(run(&["--", "htop", "a"]), "a robot=\n");
    assert_eq!(run(&["--profile", "helper", "--", "htop", "a"]), used);
    assert_eq!(fx.read("~/.robot.client"), "of the user\n");

    // Each session file stays when the host replaces its own file.
    fx.script("bin/keep", "#!/bin/sh\nexec sh\n");
    let start = fx.ab(&["run", "--profile", "helper", "--", "keep"]);
    let mut session = Session::start(start.dir(&project).command());
    let files = ["~/.robot.client", "~/.robot/client"];
    let show = format!("cat {}", files.join(" "));
    let shown = (0, "of the agent\nof the agent\n".to_owned());
    assert_eq!(session.run(&show), shown);
    for file in files {
        fx.replace(file, "new of the user\n");
    }
    fx.follow(&project, &mut session);
    assert_eq!(session.run(&show), shown);
    fx.ab(&["run", "--profile", "nope", "--", "htop"])
        .dir(&project)
        .go()
        .exits(64);

    // A session file can name the root of the main checkout.
    fx.catalog(
        "agents/helper",
        "description = \"An agent\"\ncommand = \"robot\"\nsession_files = [{ path = \"~/.robot.client\", content = \"in {main_checkout}\\n\" }]\n",
    );
    let worktree = fx.path("~/Projects/foo-fix");
    let path = worktree.to_str().unwrap();
    fx.git(&project, &["worktree", "add", "-q", path]);
    let below = fx.mkdir(project.join("docs"));
    let outside = fx.mkdir("~/Projects/plain");
    for (folder, root) in [
        (&project, &project),
        (&below, &project),
        (&worktree, &project),
        (&outside, &outside),
    ] {
        let script = [
            "run",
            "--profile",
            "helper",
            "sh",
            "-c",
            "cat ~/.robot.client",
        ];
        let outcome = fx.ab(&script).dir(folder).go().exits(0);
        assert_eq!(outcome.stdout, format!("in {}\n", root.display()));
    }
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

/// The folders that hold the files of many programs, so they are the need of no
/// single agent.
const SHARED: [&str; 4] = ["~/.cache", "~/.local", "~/.local/share", "~/.local/state"];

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
        // The text of a file is no path.
        toml::Value::Table(table) => {
            let paths = table.iter().filter(|(key, _)| *key != "content");
            paths.map(|(_, value)| value).collect()
        }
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
    let shared = SHARED.map(|path| expand(&fx, path));

    for (name, agent) in AGENTS.iter().zip(&agents) {
        let login = agent.file.get("login").and_then(|login| login.get("files"));
        let logins: Vec<PathBuf> = login
            .into_iter()
            .flat_map(paths_of)
            .map(|path| expand(&fx, &path))
            .collect();
        let session = agent.file.get("session_files");
        let session: Vec<PathBuf> = session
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
            // A session file takes the place of a file that another list names.
            if session.contains(&path) {
                continue;
            }
            assert!(
                !in_layout(&path),
                "{name} names {entry}, which the default layout covers"
            );
            assert!(
                !shared.contains(&path),
                "{name} names {entry}, which holds the files of other programs"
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

    // A command could move a login that stands in a folder of the host
    // that it can write.
    fx.catalog(
        "agents/tool",
        "description = \"An agent\"\ncommand = \"tool\"\nwritable = [\"~/.tool\"]\nlogin.files = [\"~/.tool/auth\"]\n",
    );
    fx.script("bin/tool", &format!("#!/bin/sh\n{RUNS}\n"));
    fx.write("~/.tool/auth", &format!("{}\n", fx.secret("login")));
    for (list, command) in [("", "tool"), ("agents = [\"tool\"]\n", "sh")] {
        fx.config(&format!("{list}{BIN}"));
        let start = fx.ab(&["run", "--", command, "-c", RUNS]).dir(&project);
        let outcome = start.go().exits(78).never_says(&[RAN]);
        outcome.names_file_and_folder("/.tool", "auth");
    }

    // The home folder of the jail and a masked folder are no folders of the host.
    for (folders, file) in [
        (
            "masked = [{ path = \"~/.tool\", keep = [\"state\"] }]",
            "~/.tool/auth",
        ),
        ("writable = [\"~/.tool/state\"]", "~/.tool-auth"),
    ] {
        fx.catalog(
            "agents/tool",
            &format!("description = \"An agent\"\ncommand = \"tool\"\n{folders}\nlogin.files = [\"{file}\"]\n"),
        );
        fx.mkdir("~/.tool/state");
        fx.write(file, &format!("{}\n", fx.secret("login")));
        let read = format!("{RUNS}; ! grep -q . {file} 2>/dev/null");
        for start in [
            &["run", "--", "tool"][..],
            &["run", "--", "sh", "-c", &read],
        ] {
            let outcome = fx.ab(start).dir(&project).go().exits(0);
            assert_eq!(outcome.stdout.trim_end(), RAN, "{start:?}: {file}");
        }
    }

    // The login file is new during the session, or the host replaces it.
    for (name, agent) in AGENTS.iter().zip(&agents) {
        if agent.login("visible_reason").is_some() {
            continue;
        }
        for (config, args) in sessions(name) {
            fx.config(&config);
            for file in agent.login_files() {
                std::fs::remove_file(fx.path(&file)).expect("the login is gone");
            }
            for event in ["created", "replaced"] {
                let mut session = keep(&fx, &project, &args);
                for file in agent.login_files() {
                    fx.replace(&file, &format!("{}\n", fx.secret("login")));
                }
                fx.follow(&project, &mut session);
                for file in agent.login_files() {
                    let read = format!("grep -q . {file}");
                    assert!(
                        !session.can(&read),
                        "{args:?}: the jail shows {file}, {event}"
                    );
                }
            }
        }
    }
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
    // The database holds the logins of the other file too, so both are visible.
    let opencode = Agent::install(&fx, "opencode");
    let files = opencode.login_files();
    for name in ["opencode.db", "auth.json"] {
        let path = expand(&fx, &format!("~/.local/share/opencode/{name}"));
        assert!(
            files.iter().any(|file| expand(&fx, file) == path),
            "OpenCode names no {name}: {files:?}"
        );
    }
    let opencode_reason = opencode.login("visible_reason").expect("a reason");
    let tool = "description = \"A tool\"\nkind = \"tool\"\nlogin.files = [\"~/.hammer/login\"]\n";
    fx.catalog(
        "tools/hammer",
        &format!("{tool}login.visible_reason = \"The hammer renews it\"\n"),
    );
    fx.config("agents = [\"codex\", \"opencode\"]\ntools = [\"hammer\"]\n");
    fx.setup();

    let text = fx.ab(&["doctor", "agents"]).go().exits(0).stdout;
    let report = fx.ab(&["doctor", "agents", "--json"]).go().exits(0).json();

    let mut expected = vec![
        "login-visible".to_owned(),
        reason,
        opencode_reason,
        "The hammer renews it".to_owned(),
    ];
    for file in codex
        .login_files()
        .iter()
        .chain(&files)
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

/// Takes the place of `OpenCode`. It starts a private server when it gets
/// `--standalone` or when its second file says so. Otherwise it uses the server
/// that its first file names. With no such file, it starts a server of its own on
/// `@port@` or on the port of its second file, and stops when that is in use.
const OPENCODE: &str = r#"#!/usr/bin/env bash
echo "the agent runs"
value() { sed -n "s/.*\"$1\" *: *\"\{0,1\}\([^\",} ]*\).*/\1/p" "$2" 2>/dev/null; }
state="${XDG_STATE_HOME:-$HOME/.local/state}/opencode/service.json"
config="${XDG_CONFIG_HOME:-$HOME/.config}/opencode/service.json"
private=$(value disabled "$config")
for argument; do
    if [ "$argument" = --standalone ]; then private=true; fi
done
if [ "$private" = true ]; then echo "its own server answers"; exit; fi
address=$(value url "$state")
if [ -n "$address" ]; then
    address=${address#http://}
    exec 3<>"/dev/tcp/${address%:*}/${address##*:}" || exit 1
    printf 'GET /prompt HTTP/1.1\r\nHost: %s\r\nAuthorization: Bearer %s\r\nConnection: close\r\n\r\n' \
        "$address" "$(value password "$state")" >&3
    cat <&3
    exit
fi
port=$(value port "$config")
if (exec 3<>"/dev/tcp/127.0.0.1/${port:-@port@}") 2>/dev/null; then
    echo "its port is in use" >&2
    exit 1
fi
echo "its own server answers"
"#;

/// The two ways in which the file of an agent is in use: the agent starts, or the
/// configuration lists it. Each one has the configuration and the arguments of a
/// session, in which `keep` runs a shell.
fn sessions(name: &str) -> [(String, Vec<String>); 2] {
    [
        (BIN.to_owned(), vec!["run", "--profile", name, "--", "keep"]),
        (
            format!("agents = [\"{name}\"]\n{BIN}"),
            vec!["run", "--", "keep"],
        ),
    ]
    .map(|(config, args)| (config, args.into_iter().map(str::to_owned).collect()))
}

/// Opens a session with a shell, whatever arguments an agent file adds.
fn keep(fx: &Fixture, project: &Path, args: &[String]) -> Session {
    fx.script("bin/keep", "#!/bin/sh\nexec sh\n");
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    Session::start(fx.ab(&args).dir(project).command())
}

/// A server of `OpenCode` on the host, whose files name it in the two folders.
fn server_of_opencode(state: &str, config: &str, named: bool) {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    let password = fx.secret("server");
    let expected = format!("Bearer {password}");
    let server = Server::start(move |seen| {
        if seen.header("authorization") == expected {
            Answer::text(200, "the server outside answers\n")
        } else {
            Answer::text(401, "a wrong password\n")
        }
    });
    let folders = [state, config].map(|folder| format!("{folder}/opencode"));
    let login = format!("\"password\": \"{password}\"");
    let start_server = || {
        [
            fx.replace(
                format!("{}/service.json", folders[0]),
                &format!("{{\"url\": \"{}\", {login}}}\n", server.url),
            ),
            fx.replace(
                format!("{}/service.json", folders[1]),
                &format!("{{{login}}}\n"),
            ),
        ]
    };
    let agent = shipped_file(&fx, "agents/opencode");
    let command = agent["command"].as_str().expect("a command");
    fx.script(
        format!("bin/{command}"),
        &OPENCODE.replace("@port@", &server.port.to_string()),
    );
    // A command that starts the agent, and then searches for the password. It
    // takes no notice of the arguments of an agent file.
    fx.script(
        "bin/look",
        &format!(
            "#!/bin/sh\n{command} run hello\necho == files\n\
             grep -rls 'plante[d]-server' \"$HOME\" \"$XDG_RUNTIME_DIR\" ${{FOLDERS:-/run /tmp}} | sort -u\n"
        ),
    );
    if named {
        fx.set_env("XDG_STATE_HOME", fx.mkdir(state));
        fx.set_env("XDG_CONFIG_HOME", fx.mkdir(config));
    }
    let configure = |text: &str| {
        let written = fx.config(text);
        if named {
            fx.write(
                format!("{config}/agents-bunker/config.toml"),
                &fx.read(written),
            );
        }
        fx.setup();
    };
    // Outside the jail, the agent uses the server, and the search finds both
    // files. There, /tmp also holds the files of other tests.
    let outside = |files: &[PathBuf; 2]| {
        let look = fx.start(&["look"]).dir(&project).env("FOLDERS", &fx.home);
        let outcome = look.go().exits(0);
        let (answer, found) = outcome.stdout.split_once("== files\n").expect("files");
        assert!(answer.contains("the server outside answers"), "{answer}");
        let mut found: Vec<&Path> = found.lines().map(Path::new).collect();
        found.sort_unstable();
        let mut files = files.each_ref().map(PathBuf::as_path);
        files.sort_unstable();
        assert_eq!(found, files);
        assert_eq!(server.lines(), ["GET /prompt"]);
        server.forget();
    };

    let files = start_server();
    for list in ["", "agents = [\"opencode\"]\n"] {
        configure(&format!("{list}{BIN}"));
        outside(&files);
        let inside = format!("\"$AB\" run -- {command} run hello");
        // An agent that no list names and that `run` does not start has no file
        // in use, so it can stop with its own error.
        let listed = !list.is_empty();
        for (start, searches, works) in [
            (&["--", command, "run", "hello"][..], false, true),
            (&["--profile", "opencode", "--", "look"], true, true),
            (&["--", "look"], true, listed),
            (&["--", "sh", "-c", &inside], false, listed),
        ] {
            let outcome = fx.ab(&[&["run"], start].concat()).dir(&project).go();
            let all = format!("{}{}", outcome.stdout, outcome.stderr);
            assert!(
                outcome.stdout.starts_with("the agent runs\n")
                    && (all.contains("its own server answers")
                        || !works && all.contains("its port is in use")),
                "{list}{start:?}: {outcome:#?}"
            );
            assert_eq!(server.lines(), [""; 0], "{list}{start:?}");
            if searches {
                assert!(
                    outcome.stdout.ends_with("== files\n"),
                    "{list}{start:?}: {outcome:#?}"
                );
            }
        }
        // The server and its files are still there.
        outside(&files);
    }

    // The server starts during the session, or replaces its files.
    for (text, args) in sessions("opencode") {
        for folder in &folders {
            std::fs::remove_dir_all(fx.path(folder)).expect("the server is gone");
        }
        configure(&text);
        for event in ["starts", "replaces its files"] {
            let mut session = keep(&fx, &project, &args);
            let second = format!("cat '{}/service.json'", fx.path(&folders[1]).display());
            let shown = session.run(&second);
            let files = start_server();
            fx.follow(&project, &mut session);
            assert_eq!(session.run(&second), shown, "{args:?}: the server {event}");
            let (_, output) = session.run("look");
            assert_eq!(
                output, "the agent runs\nits own server answers\n== files\n",
                "{args:?}: the server {event}"
            );
            assert_eq!(server.lines(), [""; 0], "{args:?}: the server {event}");
            drop(session);
            outside(&files);
        }
    }
}

/// A shared server of Codex opens its socket during a session.
fn server_of_codex(home: &str, named: bool) {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    let folder = fx.mkdir(home).join("app-server-control");
    let socket = folder.join("app-server-control.sock");
    if named {
        fx.set_env("CODEX_HOME", fx.path(home));
    }
    for (text, args) in sessions("codex") {
        fx.config(&text);
        fx.setup();
        for missing in [true, false] {
            if missing {
                // The setup can create the folder.
                let _ = std::fs::remove_dir_all(&folder);
            } else {
                fx.mkdir(&folder);
            }
            let mut session = keep(&fx, &project, &args);
            fx.mkdir(&folder);
            let server = UnixListener::bind(&socket).expect("the socket of the server");
            fx.follow(&project, &mut session);
            assert!(
                !session.can(&format!("ls -d '{}'", socket.display())),
                "{args:?}: the jail shows the socket, folder missing at the start: {missing}"
            );
            assert!(fx.exists(&socket), "the server lost its socket");
            drop((session, server));
            std::fs::remove_file(&socket).expect("the server is gone");
        }
    }
}

/// A supervisor of Claude Code listens below `/tmp`. An outer sandbox gives the
/// program a `/tmp` of its own, so the test changes nothing in the one of the host.
fn supervisor_of_claude() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    let user = fx.root.metadata().expect("the folder of the test").uid();
    let shown = format!("/tmp/cc-daemon-{user}");
    let folder = fx.mkdir("daemon/demo");
    let _supervisor = UnixListener::bind(folder.join("control.sock")).expect("a socket");
    let find = format!("ls -d {shown}/demo/control.sock 2>/dev/null || echo absent");
    fx.script("bin/keep", &format!("#!/bin/sh\n{find}\n"));
    let program = program();
    let text = |path: &Path| path.to_str().expect("a path in UTF-8").to_owned();
    let mut outer = ["bwrap", "--dev-bind", "/", "/", "--tmpfs", "/tmp"]
        .map(str::to_owned)
        .to_vec();
    let mut binds = vec![
        (fx.root.clone(), text(&fx.root)),
        (fx.path("daemon"), shown.clone()),
    ];
    // The program under test can be a build below the /tmp of the host.
    if program.starts_with("/tmp") {
        let real = program.canonicalize().expect("a real path");
        binds.push((real, text(&program)));
    }
    for (from, to) in binds {
        outer.extend(["--bind".to_owned(), text(&from), to]);
    }
    outer.push("--".to_owned());

    let host = fx.start(&["keep"]).under(outer.clone()).go().exits(0);
    assert_eq!(host.stdout, format!("{shown}/demo/control.sock\n"));
    for (config, args) in sessions("claude") {
        fx.config(&config);
        fx.setup();
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let start = fx.ab(&args).dir(&project).under(outer.clone());
        assert_eq!(start.go().exits(0).stdout, "absent\n", "{args:?}");
    }
}

/// VERIFIES agents:agent-uses-no-server-outside
#[test]
fn agent_uses_no_server_outside() {
    // The user can also name the folders of an agent by a variable.
    server_of_opencode("~/.local/state", "~/.config", false);
    server_of_opencode("~/kept/state", "~/kept/config", true);
    server_of_codex("~/.codex", false);
    server_of_codex("~/kept/codex", true);
    supervisor_of_claude();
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
