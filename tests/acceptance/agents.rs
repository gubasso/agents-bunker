//! The tests of `SPEC-agents.md`.

use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::os::unix::net::UnixListener;
use std::path::{Component, Path, PathBuf};

use crate::support::Fixture;
use crate::support::agent::{
    AGENTS, Agent, BIN, CLIENTS, bin_and, start_in_a_folder_of_the_caller, stops_for_the_variable,
    variable_opens_no_folder_of_the_program,
};
use crate::support::fixture::{Outcome, RAN, RUNS, program, stops_in_a_folder_of_the_host};
use crate::support::forge::shipped_file;
use crate::support::http::{Answer, Server};
use crate::support::process::{Session, own_processes};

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

/// VERIFIES agents:needed-login-is-an-accepted-risk
#[test]
fn folder_of_the_sessions_stands_in_an_argument() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    // Prints its arguments, and then the real path that the folder has here.
    let show = "#!/bin/sh\nprintf '%s\\n' \"$@\"\ncd \"$FOO_HOME\" && pwd -P\n";
    fx.script("bin/foo", show);
    fx.script("bin/more", show);
    let agent = |args: &str| {
        let text = format!(
            "description = \"An agent\"\ncommand = \"foo\"\nargs = [{args}]\nsession.folders = {{ FOO_HOME = \"data\" }}\n"
        );
        fx.catalog("agents/foo", &text);
    };
    agent(r#"'--deny={"{$FOO_HOME}"=1}', '--log={$FOO_HOME}/log', '$FOO_HOME'"#);
    fx.catalog(
        "agents/more",
        "description = \"Another one\"\nextends = \"foo\"\ncommand = \"more\"\n",
    );
    fx.config(BIN);
    let start = |command: &str| {
        fx.ab(&["run", "--", command, "of-the-caller"])
            .dir(&project)
    };
    // Requires the argument with that path, and returns the path.
    let folder_of = |outcome: Outcome| {
        let text = outcome.exits(0).stdout;
        let folder = text.lines().last().expect("a path").to_owned();
        let expected = format!(
            "--deny={{\"{folder}\"=1}}\n--log={folder}/log\n$FOO_HOME\nof-the-caller\n{folder}\n"
        );
        assert_eq!(text, expected);
        PathBuf::from(folder)
    };
    let own = "agents-bunker/clients/foo/data";

    let odd = fx.mkdir("srv/a, b");
    for command in ["foo", "more"] {
        let outcome = start(command).env("XDG_DATA_HOME", &odd).go();
        assert_eq!(folder_of(outcome), odd.join(own), "{command}");
    }

    // A link on the way is resolved, as the session sees it.
    let disk = fx.mkdir("disk/share");
    fx.mkdir("~/.local");
    fx.link(&disk, "~/.local/share");
    folder_of(start("foo").go());
    fx.config(&bin_and(&["~/.local/", &format!("{}/", disk.display())]));
    assert_eq!(folder_of(start("foo").go()), disk.join(own));
    // The same for a folder of the caller.
    let link = fx.link(fx.mkdir("disk/kept"), "srv/link");
    fx.config(&format!("{BIN}write = [\"$FOO_HOME/\"]\n"));
    folder_of(start("foo").env("FOO_HOME", &link).go());
    fx.config(BIN);

    // Another program can read these characters in another way.
    for name in ["a\"b", "a*b", "a\\b"] {
        let folder = fx.mkdir(format!("srv/{name}"));
        let outcome = start("foo").env("XDG_DATA_HOME", &folder).go();
        let outcome = outcome.exits(78).never_says(&["--deny", "of-the-caller"]);
        let path = folder.display().to_string();
        let forms = [path.escape_debug().to_string(), path];
        let named = forms.iter().any(|form| outcome.stderr.contains(form));
        assert!(named, "{name}: {}", outcome.stderr);
    }

    // The file names a folder that it does not have, or does not end the name.
    for args in ["'{$OTHER_HOME}'", "'a{$FOO_HOME'"] {
        agent(args);
        let outcome = start("foo").go().exits(78).never_says(&["of-the-caller"]);
        outcome.stderr_says(&["agents/foo.toml"]);
    }
}

/// VERIFIES agents:profile-is-chosen-by-name-or-command
#[test]
fn profile_is_chosen_by_name_or_command() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    fx.catalog(
        "agents/helper",
        "description = \"An agent\"\ncommand = \"robot\"\nargs = [\"--quiet\"]\nenv = { ROBOT = \"yes\" }\nshow = [\"~/.robot/\"]\n\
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

/// VERIFIES agents:profile-is-chosen-by-name-or-command
#[test]
fn file_with_the_name_of_the_command_counts() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    for name in ["robot", "both"] {
        fx.script(
            format!("bin/{name}"),
            &format!("#!/bin/sh\n{RUNS}\necho \"$NAME\"\n"),
        );
    }
    let file = |name: &str, more: &str| {
        let text = format!("description = \"An agent\"\n{more}\nenv = {{ NAME = \"{name}\" }}\n");
        fx.catalog(&format!("agents/{name}"), &text);
    };
    file("robot", "command = \"robot\"");
    file("my-robot", "extends = \"robot\"");
    file("a-robot", "command = \"robot\"");
    fx.config(BIN);
    let run = |args: &[&str]| fx.ab(&[&["run"], args].concat()).dir(&project).go();
    for (args, name) in [
        (&["--", "robot"][..], "robot"),
        (&["--profile", "my-robot", "--", "robot"], "my-robot"),
        (&["--profile", "a-robot", "--", "robot"], "a-robot"),
    ] {
        let outcome = run(args).exits(0);
        assert_eq!(outcome.stdout, format!("{RAN}\n{name}\n"), "{args:?}");
    }

    // No file has the name of the command.
    file("one", "command = \"both\"");
    file("two", "command = \"both\"");
    let outcome = run(&["--", "both"]).exits(78).never_says(&[RAN]);
    outcome.stderr_says(&["one", "two", "--profile"]);
    let outcome = run(&["--profile", "two", "--", "both"]).exits(0);
    assert_eq!(outcome.stdout, format!("{RAN}\ntwo\n"));
}

/// VERIFIES agents:profile-is-chosen-by-name-or-command
#[test]
fn client_file_of_an_agent_stands_apart() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    fx.script("bin/keep", "#!/bin/sh\nexec sh\n");
    let agent = |folders: &str| {
        let text = format!(
            "description = \"An agent\"\ncommand = \"keep\"\n{folders}\n\
             session_files = [{{ path = \"~/.robot/client\", content = \"of the agent\\n\" }}]\n"
        );
        fx.catalog("agents/robot", &text);
    };
    agent("show = [\"~/.robot/\", \"~/store/\"]");
    fx.config(BIN);
    let stored = fx.write("~/store/client", "of the user\n");
    fx.write("~/.robot/state", "kept\n");
    let link = fx.path("~/.robot/client");

    // The user has a link in the place of the file, to a file or to nothing.
    for target in [stored.clone(), fx.path("~/store/none")] {
        fx.link(&target, &link);
        let mut session = keep(&fx, &project, &["run", "--", "keep"].map(str::to_owned));
        let show = "cat ~/.robot/client ~/.robot/state ~/store/client";
        let shown = (0, "of the agent\nkept\nof the user\n".to_owned());
        assert_eq!(session.run(show), shown, "{}", target.display());
        // No write of the session reaches the file of the user.
        session.run("echo new > ~/.robot/client");
        assert_eq!(std::fs::read_link(&link).expect("the link"), target);
        assert_eq!(fx.read(&stored), "of the user\n");
        assert!(!fx.exists("~/store/none"), "a new file");
    }

    // In a folder of the host that the session can write, the start stops.
    agent("write = [\"~/.robot/\"]");
    std::fs::remove_file(&link).expect("the link goes");
    for exists in [false, true] {
        if exists {
            fx.write(&link, "of the user\n");
        }
        let start = fx.ab(&["run", "--profile", "robot", "--", "sh", "-c", RUNS]);
        let outcome = start.dir(&project).go().exits(78).never_says(&[RAN]);
        outcome.stderr_says(&["/.robot/client"]);
        assert_eq!(fx.exists(&link), exists, "a new file");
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
        "description = \"A base\"\ncommand = \"base\"\nwrite = [\"~/.base/\"]\nshow = [\"~/.docs/\"]\nenv = { NAME = \"base\" }\n",
    );
    fx.catalog(
        "agents/my-wrapper",
        "description = \"A wrapper\"\nextends = \"codex\"\ncommand = \"my-wrapper\"\nwrite = [\"~/.wrapper/\"]\n",
    );
    fx.catalog(
        "agents/second",
        "description = \"A wrapper\"\nextends = \"base\"\ncommand = \"second\"\nwrite = [\"~/.second/\"]\n",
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

/// A file with the name of a shipped one that only extends it gives the same start,
/// also where the configuration lists the agent.
fn file_that_only_extends_its_name_changes_nothing() {
    for (name, texts) in [
        (
            "claude",
            &["/clients/claude/login\n", "hasCompleted", "\ntoken\n"][..],
        ),
        (
            "codex",
            &["--config=default_permissions=", "/clients/codex/data"],
        ),
    ] {
        let fx = Fixture::new();
        let project = fx.repository("~/Projects/foo");
        // Prints the arguments, the folder of the sessions, the client file, and a
        // word where the pipe gives the token.
        fx.script(
            format!("bin/{name}"),
            "#!/bin/sh\nprintf '%s\\n' \"$@\" \"$CODEX_HOME$CLAUDE_SECURESTORAGE_CONFIG_DIR\"\ncat ~/.claude.json 2>/dev/null\n\
             [ \"$(cat /dev/fd/\"$CLAUDE_CODE_OAUTH_TOKEN_FILE_DESCRIPTOR\" 2>/dev/null)\" = \"$(cat token)\" ] && printf '\\ntoken\\n'; true\n",
        );
        let token = fx.secret("token");
        fx.write(project.join("token"), &token);
        let starts = || {
            ["", &format!("agents = [\"{name}\"]\n")].map(|listed| {
                fx.config(&format!("{listed}{BIN}"));
                fx.setup();
                let start = fx.ab(&["run", "--", name, "last"]).dir(&project);
                let outcome = start.env("CLAUDE_CODE_OAUTH_TOKEN", &token).go().exits(0);
                (outcome.stdout, outcome.stderr)
            })
        };
        let shipped = starts();
        for text in texts {
            assert!(
                shipped[0].0.contains(text),
                "{name}: no {text}: {shipped:?}"
            );
        }
        fx.catalog(
            &format!("agents/{name}"),
            &format!("description = \"My own\"\nextends = \"{name}\"\n"),
        );
        assert_eq!(starts(), shipped, "{name}");
    }
}

/// VERIFIES agents:agent-file-extends-another
#[test]
fn agent_file_extends_the_shipped_one_of_its_name() {
    file_that_only_extends_its_name_changes_nothing();
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    Agent::install(&fx, "codex");
    fx.config(BIN);
    fx.setup();
    fx.mkdir("~/notes");
    // This way to the client file leads to the same place.
    fx.link(fx.path("~"), "~/way");
    // Each agent prints its arguments and its client file, and writes to two folders.
    let shows = "#!/bin/sh\necho \"$*\"; cat ~/.claude.json\nfor folder in ~/.claude/projects ~/notes; do echo kept > \"$folder/${0##*/}\"; done\n";
    for name in ["claude", "other", "my-wrapper"] {
        fx.script(format!("bin/{name}"), shows);
    }
    let file = |path: &str, name: &str| {
        format!("session_files = [{{ path = \"{path}\", content = \"{name}\\n\" }}]\n")
    };
    fx.catalog(
        "agents/claude",
        &format!(
            "description = \"My own\"\nextends = \"claude\"\nargs = [\"--mine\"]\nwrite = [\"~/notes/\"]\n{}",
            file("~/way/.claude.json", "of the user")
        ),
    );
    fx.catalog(
        "agents/other",
        "description = \"Another\"\nextends = \"claude\"\ncommand = \"other\"\n",
    );
    fx.catalog(
        "agents/my-wrapper",
        &format!(
            "description = \"A wrapper\"\nextends = \"codex\"\ncommand = \"my-wrapper\"\n{}",
            file("~/.claude.json", "of the wrapper")
        ),
    );
    let start = |name: &str| prompt(&fx, &project, name, "last").exits(0).stdout;
    for name in ["claude", "other"] {
        assert_eq!(start(name), "--mine last\nof the user\n", "{name}");
        // The folders of both files are open.
        for folder in ["~/.claude/projects", "~/notes"] {
            assert!(
                fx.path(format!("{folder}/{name}")).exists(),
                "{name}: {folder}"
            );
        }
    }
    // The entry of the started agent counts, and not the one of a listed agent.
    fx.config(&format!("agents = [\"claude\"]\n{BIN}"));
    assert!(start("my-wrapper").ends_with("last\nof the wrapper\n"));
}

/// VERIFIES agents:agent-file-extends-another
#[test]
fn entry_for_the_same_client_file_replaces_the_other_one() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    fx.link(fx.mkdir("~/.config/base"), "~/way");
    let agent = |name: &str, more: &str, path: &str, text: &str| {
        let text = format!(
            "description = \"An agent\"\n{more}session_files = [{{ path = \"{path}\", content = \"{text}\\n\" }}]\n"
        );
        fx.catalog(&format!("agents/{name}"), &text);
    };
    // The order of the two texts does not count.
    for (base, more) in [("one", "two"), ("two", "one")] {
        agent(
            "base",
            "command = \"sh\"\n",
            "$XDG_CONFIG_HOME/base/client",
            base,
        );
        // The path is the same with the variable filled in and with the link resolved.
        for path in ["~/.config/base/client", "~/way/client"] {
            agent("more", "extends = \"base\"\n", path, more);
            let args = ["run", "--profile", "more", "--", "sh", "-c"];
            let read = fx.ab(&[&args[..], &["cat ~/.config/base/client"]].concat());
            let outcome = read.dir(&project).go().exits(0);
            assert_eq!(outcome.stdout, format!("{more}\n"), "{path}");
        }
    }
}

/// VERIFIES agents:agent-file-extends-another
/// VERIFIES jail:user-extends-the-layout
#[test]
fn closed_folder_of_the_other_file_opens_only_by_name() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    for file in [
        "open",
        "a.key",
        "closed/note",
        "closed/shown",
        "closed/inner/note",
        "closed/inner/shut/note",
        "closed/more/data/note",
        "part/shown",
        "wide/data/shown",
    ] {
        fx.write(format!("~/.tool/{file}"), "a note\n");
    }
    fx.write("~/.work/shown", "a note\n");
    fx.write("~/.star/shown", "a note\n");
    fx.mkdir("~/.state/kept");
    fx.catalog(
        "agents/base",
        "description = \"A base\"\ncommand = \"base\"\nshow = [\"~/.tool/\", \"!~/.tool/closed/\", \"!~/.tool/closed/inner/shut/\", \"~/.tool/closed/shown\", \"~/.tool/closed/more/missing\", \"~/.tool/part/shown\", \"~/.work/shown\", \"!~/.tool/wi*/\", \"~/.tool/wide/data/shown\"]\nwrite = [\"~/.state/\"]\n",
    );
    fx.catalog(
        "agents/middle",
        "extends = \"base\"\ncommand = \"middle\"\n",
    );
    fx.config(BIN);
    let script = "cd ~/.tool; for file in open a.key closed/shown closed/note closed/inner/note closed/inner/shut/note closed/more/data/note part/shown; do grep -qs . $file && echo $file; done
         for file in ~/.tool/closed/inner/new ~/.tool/closed/inner/shut/new ~/.tool/closed/more/new ~/.tool/closed/more/missing ~/.tool/closed/more/data/new ~/.tool/wide/data/new ~/.state/new ~/.state/kept/new ~/.work/new; do echo a > $file; done 2>/dev/null; for file in ~/.tool/closed/shown ~/.tool/wide/data/shown ~/.work/shown ~/.star/shown; do echo a >> $file; done 2>/dev/null; true";
    let args = ["run", "--profile", "own", "--", "sh", "-c", script];
    let (all, state) = (
        ["open", "a.key", "closed/shown", "part/shown"],
        [".state/new", ".state/kept/new"],
    );
    for (lines, reads, writes) in [
        // A line for the closed folder, or for one above it.
        ("show = [\"~/.tool/closed/\"]", &all[..], &state[..]),
        ("show = [\"~/.tool/\"]", &all, &state),
        ("write = [\"~/.tool/closed/\"]", &all, &state),
        ("write = [\"~/.tool/\"]", &all, &state),
        // A line for a place inside it opens nothing that is closed below that place.
        (
            "write = [\"~/.tool/closed/inner/\"]",
            &[
                "open",
                "a.key",
                "closed/shown",
                "closed/inner/note",
                "part/shown",
            ],
            &[".tool/closed/inner/new", ".state/new", ".state/kept/new"],
        ),
        ("write = [\"~/.tool/closed/inn*/\"]", &all, &state),
        // The other file names a missing place below the first one under `show`.
        ("write = [\"~/.tool/closed/more/\"]", &all, &state),
        (
            "write = [\"~/.tool/closed/more/data/\"]",
            &[
                "open",
                "a.key",
                "closed/shown",
                "closed/more/data/note",
                "part/shown",
            ],
            &[
                ".tool/closed/more/data/new",
                ".state/new",
                ".state/kept/new",
            ],
        ),
        // The line that closes the folder can have a wildcard.
        ("write = [\"~/.tool/wide/data/\"]", &all, &state),
        // For each other line, both lists count as one file. The other file shows this
        // one, and with no own line for it, it is read-only.
        (
            "write = [\"~/.tool/closed/shown\"]",
            &all,
            &[".state/new", ".state/kept/new", ".tool/closed/shown"],
        ),
        // A line with a wildcard opens nothing there, also not what the other shows.
        ("write = [\"~/.tool/closed/*\"]", &all, &state),
        ("write = [\"~/.tool/clo*/shown\"]", &all, &state),
        ("write = [\"~/.tool/closed/sho*\"]", &all, &state),
        // In a folder that the own file closes itself, such a line opens the place that
        // this file shows.
        (
            "show = [\"!~/.star/\", \"~/.star/shown\"]\nwrite = [\"~/.star/*\"]",
            &all,
            &[".state/new", ".state/kept/new", ".star/shown"],
        ),
        // An own hidden folder counts as closed, also for what the other file shows.
        (
            "hidden_folders = [\"~/.tool/part\"]",
            &["open", "a.key", "closed/shown"],
            &state,
        ),
        // In a folder that no file closes, only the shown place stays read-only.
        (
            "write = [\"~/.work/\"]",
            &all,
            &[".state/new", ".state/kept/new", ".work/new"],
        ),
        (
            "show = [\"!*.key\"]",
            &["open", "closed/shown", "part/shown"],
            &state,
        ),
        ("show = [\"~/.state/kept/\"]", &all, &[".state/new"]),
    ] {
        fx.catalog(
            "agents/own",
            &format!("extends = \"middle\"\ncommand = \"own\"\n{lines}\n"),
        );
        let outcome = fx.ab(&args).dir(&project).go().exits(0);
        let found: Vec<&str> = outcome.stdout.lines().collect();
        assert_eq!(found, reads, "{lines}");
        let mut new = Vec::new();
        for file in [
            ".tool/closed/inner/new",
            ".tool/closed/inner/shut/new",
            ".tool/closed/more/new",
            ".tool/closed/more/missing",
            ".tool/closed/more/data/new",
            ".tool/wide/data/new",
            ".state/new",
            ".state/kept/new",
            ".work/new",
        ] {
            if std::fs::remove_file(fx.home.join(file)).is_ok() {
                new.push(file);
            }
        }
        for file in [
            ".tool/closed/shown",
            ".tool/wide/data/shown",
            ".work/shown",
            ".star/shown",
        ] {
            if fx.read(fx.home.join(file)) != "a note\n" {
                new.push(file);
                fx.write(fx.home.join(file), "a note\n");
            }
        }
        assert_eq!(new, writes, "{lines}: on the host");
    }
}

/// VERIFIES agents:agent-file-extends-another
#[test]
fn circle_of_agent_files_stops_the_start() {
    for files in [&[("alone", "alone")][..], &[("one", "two"), ("two", "one")]] {
        let fx = Fixture::new();
        let project = fx.repository("~/Projects/foo");
        for (name, other) in files {
            let text =
                format!("description = \"An agent\"\ncommand = \"sh\"\nextends = \"{other}\"\n");
            fx.catalog(&format!("agents/{name}"), &text);
        }
        let args = ["run", "--profile", files[0].0, "--", "sh", "-c", RUNS];
        let outcome = fx.ab(&args).dir(&project).go().exits(78).never_says(&[RAN]);
        let names: Vec<String> = files
            .iter()
            .map(|(name, _)| format!("agents/{name}"))
            .collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        outcome.stderr_says(&names);
    }
}

/// VERIFIES agents:agent-file-extends-another
#[test]
fn required_field_can_come_from_the_other_file() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    fx.script("bin/base", "#!/bin/sh\nexec \"$@\"\n");
    let base = |command: &str| {
        let text = format!("description = \"A base\"\n{command}");
        fx.catalog("agents/base", &text);
    };
    base("command = \"base\"\n");
    fx.catalog(
        "agents/more",
        "extends = \"base\"\nenv = { NAME = \"more\" }\n",
    );
    fx.config(BIN);
    let args = ["run", "--profile", "more", "--", "base", "sh", "-c"];
    let start = |script: &str| fx.ab(&[&args[..], &[script]].concat()).dir(&project).go();
    assert_eq!(start("echo \"$NAME\"").exits(0).stdout, "more\n");

    // Neither file sets the field.
    base("");
    let outcome = start(RUNS).exits(78).never_says(&[RAN]);
    let outcome = outcome.stderr_says(&["command"]);
    let names = |file: &str| outcome.stderr.contains(&format!("agents/{file}.toml"));
    assert!(names("more") || names("base"), "{outcome:#?}");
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

/// The folder in which Claude Code keeps a login for each profile. The name of a
/// profile is free, so the agent file names the folder and no file.
const PROFILES: [&str; 2] = ["~/.config/anthropic", "$ANTHROPIC_CONFIG_DIR"];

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

/// Each text of a catalog file that is a path outside the project. A `!` line
/// opens nothing, so it is none.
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
    parts.into_iter().flat_map(paths_of).collect()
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
        let hidden = agent.file.get("hidden_folders");
        let hidden: Vec<PathBuf> = hidden
            .into_iter()
            .flat_map(paths_of)
            .map(|path| expand(&fx, &path))
            .collect();
        // A login of this agent, a folder that holds one, or a file beside one in
        // a folder of the agent.
        let own = |path: &Path| {
            let profiles = PROFILES.map(|folder| expand(&fx, folder));
            let of_claude =
                *name == "claude" && profiles.iter().any(|folder| path.starts_with(folder));
            of_claude
                || hidden.iter().any(|folder| path.starts_with(folder))
                || logins.iter().any(|login| {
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
fn login_of_a_profile_is_hidden() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    Agent::install(&fx, "claude");
    fx.setup();
    // An opened folder with the login of git stops the start.
    std::fs::remove_file(fx.path("~/.config/git/credentials")).expect("no login of git");
    // Claude Code keeps a login for each profile, whose name is free. The user
    // opens the folder above.
    for (opened, folder, named) in [
        ("~/.config", "~/.config/anthropic", false),
        ("~/kept", "~/kept/anthropic", true),
    ] {
        if named {
            fx.set_env("ANTHROPIC_CONFIG_DIR", fx.mkdir(folder));
        }
        for exists in [false, true] {
            for (config, args) in sessions("claude") {
                fx.write(format!("{opened}/other"), "beside\n");
                fx.config(&config.replace(BIN, &bin_and(&[&format!("{opened}/")])));
                let credentials = fx.path(format!("{folder}/credentials"));
                let _ = std::fs::remove_dir_all(&credentials);
                let file = credentials.join("work.json");
                if exists {
                    fx.write(&file, &format!("{}\n", fx.secret("login")));
                }
                let mut session = keep(&fx, &project, &args);
                assert!(session.can(&format!("cat {opened}/other")));
                let search = format!("grep -rls 'plante[d]' {folder} || true");
                let nothing = (0, String::new());
                let mut plain = fx.session(&project);
                assert_eq!(session.run(&search), nothing, "{args:?}: {opened}");
                assert_eq!(plain.run(&search), nothing, "no agent: {opened}");
                // The host creates or replaces the login during the session.
                fx.replace(&file, &format!("{}\n", fx.secret("login")));
                fx.follow(&project, &mut session);
                assert_eq!(session.run(&search), nothing, "{args:?}: {opened}, later");
                fx.follow(&project, &mut plain);
                assert_eq!(plain.run(&search), nothing, "no agent: {opened}, later");
            }
        }
    }
}

fn login_of_an_agent_in_a_repository() {
    let fx = Fixture::new();
    let [a, b] = ["~/Projects/a", "~/Projects/b"].map(|path| fx.repository(path));
    Agent::install(&fx, "codex");
    fx.config(BIN);
    fx.setup();
    let file = a.join("claude/.credentials.json");
    fx.write(&file, &format!("{}\n", fx.secret("login")));
    fx.write(a.join("claude/other"), "other\n");
    fx.link(a.join("claude"), "~/.claude");
    let read = |name: &str| format!("grep -qs . {}", a.join("claude").join(name).display());
    let reads = [read("other"), read(".credentials.json")];
    let reads = reads.each_ref().map(String::as_str);
    assert_eq!(fx.can(&b, &reads), [true, false]);
    let script = format!("!{} && {} || echo closed", reads[0], reads[1]);
    let outcome = prompt(&fx, &b, "codex", &script).exits(0);
    assert!(outcome.stdout.ends_with("closed\n"), "{outcome:#?}");

    let stops = || {
        let outcome = fx.jail(&a, RUNS).go().exits(78).never_says(&[RAN]);
        outcome.stderr_says(&[".credentials.json", "move"])
    };
    // Claude Code can take a token in place of the file.
    let outcome = stops().stderr_says(&["repository", "token", "delete"]);
    // The way out is a real folder with a link for each other file.
    outcome.stderr_says(&["real folder", "link", "other"]);
    fx.link(fx.path("~/nothing"), &file);
    stops().stderr_says(&["agent file", "wildcard"]);
    std::fs::remove_file(&file).expect("the link goes");
    fx.jail(&a, RUNS).go().exits(0).says(&[RAN]);
    std::fs::remove_file(fx.path("~/.claude")).expect("the link goes");
    fx.write(
        "~/.claude/.credentials.json",
        &format!("{}\n", fx.secret("login")),
    );
    fx.link(a.join("claude/other"), "~/.claude/other");
    fx.jail(&a, RUNS).go().exits(0).says(&[RAN]);
}

/// VERIFIES agents:login-is-hidden-where-possible
#[test]
fn login_is_hidden_where_possible() {
    login_of_an_agent_in_a_repository();
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    let agents = AGENTS.map(|name| Agent::install(&fx, name));
    fx.config(BIN);
    fx.setup();
    for file in agents.iter().flat_map(Agent::login_files) {
        fx.write(&file, &format!("{}\n", fx.secret("login")));
    }

    for agent in &agents {
        // The jail shows only the logins of the sessions, possibly at another path.
        let own = agent.logins_of_the_sessions();
        assert_ne!(own, [], "{}", agent.command);
        for file in agent.login_files_in_the_jail() {
            let script =
                format!("!if grep -qs 'plante[d]' {file}; then echo open; else echo closed; fi");
            let outcome = prompt(&fx, &project, &agent.command, &script).exits(0);
            let open = own.iter().any(|(_, inside)| *inside == file);
            let state = if open { "open" } else { "closed" };
            let last = outcome.stdout.lines().last();
            assert_eq!(last, Some(state), "{file}: {outcome:#?}");
        }
    }

    // A command could move a login that stands in a folder of the host
    // that it can write.
    fx.catalog(
        "agents/tool",
        "description = \"An agent\"\ncommand = \"tool\"\nwrite = [\"~/.tool/\"]\nlogin.files = [\"~/.tool/auth\"]\n",
    );
    fx.script("bin/tool", &format!("#!/bin/sh\n{RUNS}\n"));
    fx.write("~/.tool/auth", &format!("{}\n", fx.secret("login")));
    for (list, command) in [("", "tool"), ("agents = [\"tool\"]\n", "sh")] {
        fx.config(&format!("{list}{BIN}"));
        let start = fx.ab(&["run", "--", command, "-c", RUNS]).dir(&project);
        let outcome = start.go().exits(78).never_says(&[RAN]);
        outcome.names_file_and_folder("/.tool", "auth");
    }

    // The home folder of the jail and a hidden folder are no folders of the host.
    for (folders, file) in [
        (
            "show = [\"!~/.tool/\", \"~/.tool/state/\"]\nwrite = [\"~/.tool/state/\"]",
            "~/.tool/auth",
        ),
        ("write = [\"~/.tool/state/\"]", "~/.tool-auth"),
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

    // Claude Code gets its token from the caller, so no file at all holds a login.
    let claude = &agents[0];
    let variable = claude.login("token_env").expect("a variable of the token");
    fx.set_env(&variable, fx.secret("login"));
    let check = stops_in_a_folder_of_the_host();
    let search = format!("{check}; grep -rls 'plante[d]' ~ /tmp /run || echo none");
    fx.config(BIN);
    let outcome = prompt(&fx, &project, &claude.command, &format!("!{search}")).exits(0);
    assert!(outcome.stdout.starts_with("answer "), "{outcome:#?}");
    assert!(outcome.stdout.ends_with("\nnone\n"), "{outcome:#?}");
    // The login file is new during the session, or the host replaces it. The session
    // writes nothing into the folder of that login.
    let (_, inside) = &claude.logins_of_the_sessions()[0];
    let inside = inside.trim_end_matches("/.credentials.json");
    for (config, args) in sessions("claude") {
        fx.config(&config);
        for file in claude.login_files() {
            std::fs::remove_file(fx.path(&file)).expect("the login is gone");
        }
        for event in ["created", "replaced"] {
            let mut session = keep(&fx, &project, &args);
            assert!(session.can(&format!("test -d {inside}")), "{args:?}");
            assert!(!session.can(&format!("echo a > {inside}/new")), "{args:?}");
            for file in claude.login_files() {
                fx.replace(&file, &format!("{}\n", fx.secret("login")));
            }
            fx.follow(&project, &mut session);
            let found = session.run(&search);
            assert_eq!(found, (0, "none\n".to_owned()), "{args:?}: {event}");
        }
    }
}

/// VERIFIES agents:login-is-hidden-where-possible
/// VERIFIES agents:listed-agents-open-in-each-session
/// VERIFIES tokens:secret-file-is-hidden-in-the-jail
#[test]
fn reason_covers_only_the_login_of_the_sessions() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    fx.catalog(
        "agents/tool",
        "description = \"A tool\"\ncommand = \"tool\"\nsession.folders = { TOOL_HOME = \"own\" }\n\
         login = { files = [\"$TOOL_HOME/auth\", \"~/.foo/login\"], visible_reason = \"The tool renews it\" }\n",
    );
    fx.write("~/.foo/login", &format!("{}\n", fx.secret("login")));
    fx.write("~/.foo/open", "open\n");
    // The login of the sessions is missing, and then it is there.
    for exists in [false, true] {
        if exists {
            fx.write(format!("{CLIENTS}/tool/own/auth"), "a login\n");
        }
        for (config, args) in sessions("tool") {
            fx.config(&config.replace(BIN, &bin_and(&["~/.foo/"])));
            let mut session = keep(&fx, &project, &args);
            assert!(session.can("grep -q open ~/.foo/open"), "{args:?}");
            assert!(!session.can("grep -q . ~/.foo/login"), "{args:?}");
            let own = session.can("grep -q login \"$TOOL_HOME/auth\"");
            assert_eq!(own, exists, "{args:?}");
        }
    }
    // A line opens the login of the host. The way out names no reason, because
    // the reason covers only the login of the sessions.
    let args = ["run", "--profile", "tool", "--", "sh", "-c", RUNS];
    for (config, texts) in [
        (
            "[jail]\nshow = [\"~/.foo/login\"]\n",
            ["/.foo/login", "jail.show"],
        ),
        ("[jail]\nwrite = [\"~/.foo/\"]\n", ["/.foo/login", "move"]),
    ] {
        fx.config(config);
        let outcome = fx.ab(&args).dir(&project).go().exits(78);
        outcome
            .stderr_says(&texts)
            .never_says(&[RAN, "visible_reason"]);
    }
}

/// VERIFIES agents:login-is-hidden-where-possible
/// VERIFIES agents:needed-login-is-an-accepted-risk
/// VERIFIES agents:sessions-have-a-folder-of-their-own
#[test]
fn token_closes_the_folder_of_logins() {
    const REASON: &str = "The tool renews its login in this place";
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    fx.script(
        "bin/tool",
        "#!/bin/sh\necho \"$1 ${TOOL_LOGIN-unset}\"; test -d \"$TOOL_LOGIN\" && echo there\n\
         (echo a > \"$TOOL_LOGIN/state\") 2>/dev/null && echo writable; true\n",
    );
    let agent = |args: &str, key: &str| {
        let text = format!(
            "description = \"A tool\"\ncommand = \"tool\"\n{args}\
             session.folders = {{ {key}TOOL_HOME = \"data\" }}\n\
             login = {{ files = [\"$TOOL_LOGIN/auth\"], visible_reason = \"{REASON}\", token_env = \"TOOL_TOKEN\", pipe_env = \"TOOL_PIPE\" }}\n"
        );
        fx.catalog("agents/tool", &text);
    };
    let args = "args = [\"--place={$TOOL_LOGIN}\"]\n";
    let key = "TOOL_LOGIN = \"login\", ";
    agent(args, key);
    fx.config(BIN);
    let folder = format!("{CLIENTS}/tool/login");
    let place = fx.path(&folder).display().to_string();
    let start = |token: Option<&str>| {
        let start = fx.ab(&["run", "--", "tool"]).dir(&project);
        token
            .into_iter()
            .fold(start, |start, token| start.env("TOOL_TOKEN", token))
    };
    let closed = format!("--place={place} {place}\nthere\n");
    let open = format!("{closed}writable\n");
    // An empty variable counts as not set.
    for token in [None, Some("")] {
        let outcome = start(token).go().exits(0);
        let outcome = outcome.stderr_says(&[REASON, &folder[1..]]);
        assert_eq!(outcome.stdout, open, "{token:?}");
    }
    let token = fx.secret("token");
    let outcome = start(Some(&token)).go().exits(0).never_says(&[REASON]);
    assert_eq!(outcome.stdout, closed);

    // The folder is empty, so a login stays hidden, also one that comes later, and
    // so does each other file.
    let session = ["run", "--profile", "tool", "--", "keep"];
    fx.script("bin/keep", "#!/bin/sh\nexec sh\n");
    let login = format!("{folder}/auth");
    let other = fx.write(format!("{folder}/other"), "other\n");
    let lines = "write = [\"$TOOL_LOGIN/\", \"$TOOL_LOGIN/other\"]\n";
    // The value can also stand under `env` of the agent file, or of a tool in use.
    let env = format!("env = {{ TOOL_TOKEN = \"{token}\" }}\n");
    fx.catalog(
        "tools/demo",
        &format!("description = \"A demo\"\nkind = \"tool\"\n{env}"),
    );
    for (exists, from, lines) in [
        (false, "the caller", ""),
        (true, "the caller", ""),
        (true, "the caller", lines),
        (true, "the agent", &env),
        (true, "the tool", ""),
    ] {
        agent(&format!("{args}{lines}"), key);
        let tools = if from == "the tool" {
            "tools = [\"demo\"]\n"
        } else {
            ""
        };
        fx.config(&format!("{tools}{BIN}"));
        assert_eq!(fx.exists(&login), exists);
        let start = fx.ab(&session).dir(&project);
        let start = if from == "the caller" {
            start.env("TOOL_TOKEN", &token)
        } else {
            start
        };
        let mut session = Session::start(start.command());
        let secret = format!("{}\n", fx.secret("login"));
        fx.replace(&login, &secret);
        fx.follow(&project, &mut session);
        assert!(session.can("test -d \"$TOOL_LOGIN\""), "{exists}, {from}");
        assert!(
            session.can("test -z \"$(ls -A \"$TOOL_LOGIN\")\""),
            "{exists}, {from}"
        );
        assert!(
            !session.can("echo a > \"$TOOL_LOGIN/new\""),
            "{exists}, {from}"
        );
        // The other folder of the same file holds no login, so it stays writable.
        assert!(
            session.can("echo a > \"$TOOL_HOME/state\""),
            "{exists}, {from}"
        );
        let state = fx.path(format!("{CLIENTS}/tool/data/state"));
        assert_eq!(fx.read(&state), "a\n", "{exists}, {from}");
        std::fs::remove_file(state).expect("the file on the host");
        assert!(
            fx.read(&login) == secret,
            "{exists}, {from}: the login changed"
        );
        assert_eq!(fx.read(&other), "other\n", "{exists}, {from}");
    }
    agent(args, key);
    fx.config(BIN);
    let plain = fx.ab(&session).dir(&project);
    assert!(Session::start(plain.command()).can("grep -q other \"$TOOL_LOGIN/other\""));
    assert!(
        !fx.exists(format!("{folder}/new")),
        "a new file on the host"
    );
    std::fs::remove_file(fx.path(&login)).expect("the login goes");

    // The caller names a folder that no line opens. The token changes nothing.
    let own = fx.mkdir("~/own");
    for folder in [&own, &fx.mkdir("~/.codex")] {
        let [with, without] = [Some(token.as_str()), None].map(|token| {
            let outcome = start(token).env("TOOL_LOGIN", folder).go().exits(78);
            outcome.stderr_says(&["TOOL_LOGIN"]).stderr
        });
        assert_eq!(with, without, "{}", folder.display());
    }
    // Where a line opens it, it stays writable, and a login in it stops the start.
    fx.config(&format!("{BIN}write = [\"$TOOL_LOGIN/\"]\n"));
    let start_there = || start(Some(&token)).env("TOOL_LOGIN", &own).go();
    agent("", "");
    let outcome = start_there().exits(0).never_says(&[REASON, "read-only"]);
    assert!(outcome.stdout.ends_with("\nwritable\n"), "{outcome:#?}");
    std::fs::remove_file(own.join("state")).expect("the file on the host");
    for (args, key) in [("", ""), (args, key)] {
        agent(args, key);
        let login = fx.write(own.join("auth"), &format!("{}\n", fx.secret("login")));
        let outcome = start_there().exits(78);
        outcome.stderr_says(&["/own", "auth"]);
        std::fs::remove_file(login).expect("the login goes");
    }

    // The configuration takes the token of the caller away, so nothing hides the
    // login. A value of its own still counts.
    let removed = format!("{BIN}remove_env = [\"TOOL_TOKEN\"]\n");
    fx.config(&format!("{removed}env = {{ TOOL_TOKEN = \"{token}\" }}\n"));
    let outcome = start(Some(&token)).go().exits(0).never_says(&[REASON]);
    assert_eq!(outcome.stdout, closed);
    fx.config(&removed);
    let outcome = start(Some(&token)).go().exits(0).stderr_says(&[REASON]);
    assert_eq!(outcome.stdout, open);
}

/// VERIFIES agents:token-variable-is-handed-over
/// VERIFIES agents:login-is-hidden-where-possible
#[test]
fn token_of_an_agent_hides_each_login_that_it_shows() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    fx.write("~/.foo/open", "open\n");
    // The second agent shows the same login and has no token.
    for (name, token) in [
        (
            "first",
            ", token_env = \"FIRST_TOKEN\", pipe_env = \"FIRST_PIPE\"",
        ),
        ("second", ""),
    ] {
        fx.catalog(
            &format!("agents/{name}"),
            &format!(
                "description = \"An agent\"\ncommand = \"{name}\"\n\
                 login = {{ files = [\"~/.foo/login\"], visible_reason = \"The agent renews it\"{token} }}\n"
            ),
        );
    }
    let token = fx.secret("token");
    let env = format!("env = {{ FIRST_TOKEN = \"{token}\" }}\n");
    for (listed, profile, of_caller) in [
        (&["first"][..], None, true),
        (&["first", "second"], None, true),
        (&["first", "second"], None, false),
        (&["second"], Some("first"), true),
        (&["second"], Some("first"), false),
        (&["first"], Some("second"), true),
    ] {
        let case = format!("{listed:?}, {profile:?}, {of_caller}");
        let lines = if of_caller { "" } else { &env };
        fx.config(&format!(
            "agents = {listed:?}\n{}{lines}",
            bin_and(&["~/.foo/"])
        ));
        fx.script("bin/keep", "#!/bin/sh\nexec sh\n");
        let profile: Vec<&str> = profile
            .iter()
            .flat_map(|name| ["--profile", name])
            .collect();
        for exists in [true, false] {
            let _ = std::fs::remove_file(fx.path("~/.foo/login"));
            let login = format!("{}\n", fx.secret("login"));
            if exists {
                fx.write("~/.foo/login", &login);
            }
            let start = fx.ab(&[&["run"][..], &profile, &["--", "keep"]].concat());
            let start = start.dir(&project);
            let start = if of_caller {
                start.env("FIRST_TOKEN", &token)
            } else {
                start
            };
            let mut session = Session::start(start.command());
            fx.replace("~/.foo/login", &login);
            fx.follow(&project, &mut session);
            assert!(session.can("grep -q . ~/.foo/open"), "{case}");
            assert!(!session.can("grep -qs . ~/.foo/login"), "{case}, {exists}");
        }
    }
}

/// VERIFIES agents:sessions-have-a-folder-of-their-own
/// VERIFIES catalog:broken-entry-is-named
#[test]
fn folder_of_the_sessions_has_a_plain_name() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    // No value leads to a folder of the host or to the one of another agent.
    fx.write(format!("{CLIENTS}/other/login/auth"), "a login\n");
    for value in [
        "/made/up",
        "~/made-up",
        "$HOME/made-up",
        "..",
        "../other/login",
        "data/../../other/login",
    ] {
        fx.catalog(
            "agents/foo",
            &format!("description = \"An agent\"\ncommand = \"foo\"\nsession.folders = {{ FOO_HOME = \"{value}\" }}\n"),
        );
        // The error also stops a plain command, which does not use the file.
        let profile = ["run", "--profile", "foo", "--", "sh", "-c", RUNS];
        for args in [&profile[..], &["run", "--", "sh", "-c", RUNS]] {
            let outcome = fx.ab(args).dir(&project).go();
            assert_eq!(outcome.code, 78, "{value}: {outcome:#?}");
            let outcome = outcome.never_says(&[RAN]).names_line(4);
            // The other way is an own agent file that extends the shipped one, the
            // variable of the caller, and a line that opens the folder.
            outcome.stderr_says(&["agents/foo.toml", "extends", "variable", "write"]);
        }
    }
}

/// VERIFIES agents:listed-agents-open-in-each-session
/// VERIFIES agents:token-variable-is-handed-over
/// VERIFIES agents:sessions-have-a-folder-of-their-own
#[test]
fn one_agent_file_gives_the_folder_of_a_shared_key() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    for (name, variable) in [("one", "ONE_TOKEN"), ("two", "TWO_TOKEN")] {
        fx.catalog(
            &format!("agents/{name}"),
            &format!(
                "description = \"An account\"\ncommand = \"{name}\"\nsession.folders = {{ ACCOUNT = \"login\" }}\n\
                 login = {{ files = [\"$ACCOUNT/auth\"], visible_reason = \"The agent renews it\", token_env = \"{variable}\", pipe_env = \"PIPE\" }}\n"
            ),
        );
        fx.write(
            format!("{CLIENTS}/{name}/login/auth"),
            &format!("account-{name}\n"),
        );
    }
    // A file that extends the first one has its token, and a folder of its own.
    fx.catalog(
        "agents/own",
        "description = \"An account\"\nextends = \"one\"\ncommand = \"own\"\nsession.folders = { ACCOUNT = \"login\" }\n",
    );
    fx.write(format!("{CLIENTS}/own/login/auth"), "account-own\n");
    // This one shares the folder of the first one, and has a token of its own.
    fx.catalog(
        "agents/shared",
        "description = \"An account\"\nextends = \"one\"\ncommand = \"shared\"\nlogin = { token_env = \"SHARED_TOKEN\" }\n",
    );
    // A session shows at most one account, also where a line opens the folder above.
    let shows = |listed: &[&str], profile: Option<&str>, token: Option<&str>, more: &str| {
        fx.config(&format!(
            "agents = {listed:?}\n{}{more}",
            bin_and(&["~/.local/share/"])
        ));
        let script = "echo \"${ACCOUNT-unset}\"; cat \"$ACCOUNT/auth\" 2>/dev/null; grep -rhs 'account[-]' ~/.local/share";
        let script =
            format!("{script}; (echo a > \"$ACCOUNT/state\") 2>/dev/null && echo writable; true");
        let profile: Vec<&str> = profile
            .iter()
            .flat_map(|name| ["--profile", name])
            .collect();
        let args = [&["run"][..], &profile, &["--", "sh", "-c", &script]].concat();
        let start = fx.ab(&args).dir(&project);
        let start = token
            .into_iter()
            .fold(start, |start, name| start.env(name, fx.secret("token")));
        start.go().exits(0).stdout
    };
    for (listed, profile, token, name, logins) in [
        // The one that starts counts, and then the first one of the list.
        (&["one", "two"][..], None, None, "one", 2),
        (&["two", "one"], None, None, "two", 2),
        (&["two", "one"], Some("one"), None, "one", 2),
        (&["own"], None, None, "own", 2),
        // A token hides the login, and no other account takes its place.
        (&["one", "two"], None, Some("ONE_TOKEN"), "one", 0),
        (&["one"], None, Some("ONE_TOKEN"), "one", 0),
        (&[], Some("one"), Some("ONE_TOKEN"), "one", 0),
        (&["two"], Some("one"), Some("ONE_TOKEN"), "one", 0),
        (&["own"], None, Some("ONE_TOKEN"), "own", 0),
        (&["one"], Some("shared"), Some("ONE_TOKEN"), "one", 0),
        (&["one"], Some("shared"), Some("SHARED_TOKEN"), "one", 0),
        // The token of a listed one that does not count hides no other account.
        (&["one"], Some("two"), Some("ONE_TOKEN"), "two", 2),
    ] {
        let folder = fx.path(format!("{CLIENTS}/{name}/login"));
        // A folder with no login for the session is read-only too.
        let login = format!("account-{name}\n").repeat(logins);
        let writable = if logins == 0 { "" } else { "writable\n" };
        let expected = format!("{}\n{login}{writable}", folder.display());
        let found = shows(listed, profile, token, "");
        assert_eq!(found, expected, "{listed:?}, {profile:?}, {token:?}");
    }
    // A value of the configuration wins over the folder, and also over one of the
    // caller that no line opens.
    let more = "env = { ACCOUNT = \"/made/up\" }\n";
    let own = fx.mkdir("~/own").display().to_string();
    let hidden = fx.mkdir("~/.codex").display().to_string();
    let home = fx.home.display().to_string();
    for of_caller in [
        None,
        Some(own.as_str()),
        Some(&hidden),
        Some(&home),
        Some(""),
        Some("relative"),
    ] {
        if let Some(value) = of_caller {
            fx.set_env("ACCOUNT", value);
        }
        for (listed, profile) in [(&["one"][..], None), (&[], Some("one"))] {
            let found = shows(listed, profile, None, more);
            assert!(
                found.starts_with("/made/up\n"),
                "{listed:?}, {of_caller:?}: {found}"
            );
        }
    }

    // A file that only extends the listed one gives the same folder.
    let claude = Agent::install(&fx, "claude");
    let (host, inside) = &claude.logins_of_the_sessions()[0];
    fx.write(host, "account-three\n");
    fx.catalog(
        "agents/wrapper",
        "description = \"A wrapper\"\nextends = \"claude\"\ncommand = \"wrapper\"\n",
    );
    fx.config(&format!("agents = [\"claude\"]\n{BIN}"));
    let read = format!("cat {inside}");
    let args = ["run", "--profile", "wrapper", "--", "sh", "-c", &read];
    let outcome = fx.ab(&args).dir(&project).go().exits(0);
    assert_eq!(outcome.stdout, "account-three\n");
}

/// VERIFIES agents:login-is-hidden-where-possible
#[test]
fn login_is_hidden_for_an_agent_file_that_nobody_uses() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    fx.write("~/.foo/login", &format!("{}\n", fx.secret("login")));
    fx.write("~/.foo/open", "open\n");
    let agent = |name: &str, more: &str| {
        fx.catalog(
            &format!("agents/{name}"),
            &format!("description = \"An agent\"\ncommand = \"{name}\"\nlogin.files = [\"~/.foo/login\"]\n{more}"),
        );
    };
    let reads = ["grep -q . ~/.foo/open", "grep -q . ~/.foo/login"];
    let lists = bin_and(&["~/.foo/"]);

    // The reason counts only where the file is in use or listed.
    agent(
        "first-one",
        "login.visible_reason = \"The agent renews it\"\n",
    );
    fx.config(&lists);
    assert_eq!(fx.can(&project, &reads), [true, false]);
    // There, no agent file that nobody uses hides the login.
    agent("second-one", "");
    for (config, args) in sessions("first-one") {
        fx.config(&config.replace(BIN, &lists));
        let mut session = keep(&fx, &project, &args);
        assert!(session.can(reads[1]), "{args:?}");
    }
    // The agent that hides the login starts, and the listed one shows it.
    // An agent file that extends the hiding one counts under its own name.
    fx.catalog("agents/wrapper", "extends = \"second-one\"\n");
    for name in ["second-one", "wrapper"] {
        let run = |lists: &str| {
            fx.config(lists);
            let read = format!("{RUNS}; ! {}", reads[1]);
            let args = ["run", "--profile", name, "--", "sh", "-c", &read];
            fx.ab(&args).dir(&project).go()
        };
        let outcome = run(&format!("agents = [\"first-one\"]\n{lists}"));
        let outcome = outcome.exits(78).never_says(&[RAN, "login.files"]);
        // The way out leaves the agent that the session starts.
        let outcome = outcome.stderr_says(&["first-one", name, "/.foo/login", "start"]);
        // The key `agents` is the place for the change, and no part of a path.
        let text = outcome
            .stderr
            .replace("agents/", "")
            .replace("agents-bunker", "");
        assert!(text.contains("agents"), "{outcome:#?}");
        run(&lists).exits(0).says(&[RAN]);
    }
}

/// VERIFIES agents:login-is-hidden-where-possible
#[test]
fn variable_of_the_caller_names_a_login_of_each_agent() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    // A wrong value or a missing folder of a file that nobody uses stops nothing.
    fx.catalog(
        "agents/odd",
        "description = \"Not in use\"\ncommand = \"odd\"\nlogin.files = [\"$ODD_DIR/auth\", \"~/none/auth\"]\n",
    );
    fx.config(BIN);
    let start = || fx.jail(&project, RUNS);
    start().go().exits(0).says(&[RAN]);
    for value in ["", "relative", "/srv/a/../b", "/no/such/folder"] {
        start().env("ODD_DIR", value).go().exits(0).says(&[RAN]);
    }

    let folder = fx.mkdir("~/state");
    fx.write(
        folder.join("auth.json"),
        &format!("{}\n", fx.secret("login")),
    );
    fx.write(folder.join("open"), "open\n");
    fx.set_env("CODEX_HOME", folder);
    let reads = ["grep -q . ~/state/open", "grep -q . ~/state/auth.json"];
    fx.config(&bin_and(&["~/state/"]));
    assert_eq!(fx.can(&project, &reads), [true, false]);
    // A session of Codex that uses the folder shows its login.
    fx.config(&format!("{BIN}write = [\"$CODEX_HOME/\"]\n"));
    let args = ["run", "--profile", "codex", "--", "keep"].map(str::to_owned);
    let mut session = keep(&fx, &project, &args);
    assert!(session.can(reads[1]));
}

/// VERIFIES agents:login-is-hidden-where-possible
#[test]
fn login_that_comes_later_stays_hidden() {
    // The default places of the logins of each agent on the host.
    for (name, folder, logins) in [
        (
            "claude",
            "~/.claude",
            &[
                "~/.claude/.credentials.json",
                "~/.config/anthropic/credentials/work.json",
            ][..],
        ),
        ("codex", "~/.codex", &["~/.codex/auth.json"]),
        ("pi", "~/.pi/agent", &["~/.pi/agent/auth.json"]),
        (
            "opencode",
            "~/.local/share/opencode",
            &[
                "~/.local/share/opencode/auth.json",
                "~/.local/share/opencode/opencode.db",
            ],
        ),
    ] {
        // The host has a folder of the agent with no login, no such folder, or a
        // link to a missing folder in a project where no session starts.
        let link = "a link";
        let folders = ["a folder", "no folder", link];
        let folders = &folders[..if name == "codex" { 3 } else { 2 }];
        for &host in folders {
            for (config, args) in sessions(name) {
                let fx = Fixture::new();
                let project = fx.repository("~/Projects/foo");
                fx.script(format!("bin/{name}"), "#!/bin/sh\nexec sh\n");
                let dots = fx.mkdir("~/Projects/dotfiles").join(name);
                if host == "a folder" {
                    fx.write(format!("{folder}/settings.json"), "{}\n");
                } else if host == link {
                    fx.link(&dots, folder);
                }
                fx.config(&config);
                let mut session = keep(&fx, &project, &args);
                assert!(session.can("true"));
                for login in logins {
                    let mut login = fx.path(login);
                    if host == link {
                        login = dots.join(login.file_name().expect("a name"));
                    }
                    fx.replace(login, &format!("{}\n", fx.secret("login")));
                }
                fx.follow(&project, &mut session);
                let check = stops_in_a_folder_of_the_host();
                let search = format!("{check}; grep -rls 'plante[d]-' ~ /tmp /run || true");
                let nothing = (0, String::new());
                assert_eq!(session.run(&search), nothing, "{name}, {host}: {args:?}");
            }
        }
    }

    // A list opens the folder of an agent that is neither in use nor listed.
    for args in [
        &["run", "--", "keep"][..],
        &["run", "--profile", "codex", "--", "keep"],
    ] {
        let fx = Fixture::new();
        let project = fx.repository("~/Projects/foo");
        fx.write("~/.claude/settings.json", "{}\n");
        fx.config(&bin_and(&["~/.claude/"]));
        let args: Vec<String> = args.iter().map(|&arg| arg.to_owned()).collect();
        let mut session = keep(&fx, &project, &args);
        fx.replace(
            "~/.claude/.credentials.json",
            &format!("{}\n", fx.secret("login")),
        );
        fx.follow(&project, &mut session);
        assert!(session.can("grep -q . ~/.claude/settings.json"), "{args:?}");
        let read = "grep -qs . ~/.claude/.credentials.json";
        assert!(!session.can(read), "{args:?}: the login shows");
    }
}

/// VERIFIES agents:login-is-hidden-where-possible
#[test]
fn hidden_login_behind_a_link_stays_hidden() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    fx.catalog(
        "agents/tool",
        "description = \"An agent\"\ncommand = \"tool\"\nlogin.files = [\"~/keys/auth\"]\n",
    );
    let login = || format!("{}\n", fx.secret("login"));
    let list = "jail.show = [\"{bin}/\", \"~/keys/\", \"~/place/\"]\n";
    let link = "~/keys/auth";
    let place = "~/place/auth";
    // The link leads to a login, or to nothing.
    for exists in [true, false] {
        // The host writes the place behind the link, or puts a file in the place
        // of the link itself.
        for changed in [place, link] {
            for (config, args) in [
                (
                    list.to_owned(),
                    &["run", "--profile", "tool", "--", "keep"][..],
                ),
                (
                    format!("agents = [\"tool\"]\n{list}"),
                    &["run", "--", "keep"],
                ),
            ] {
                let _ = std::fs::remove_dir_all(fx.path("~/place"));
                fx.write("~/place/open", "open\n");
                fx.write("~/keys/open", "open\n");
                fx.link(fx.path(place), link);
                if exists {
                    fx.write(place, &login());
                }
                fx.config(&config);
                let args: Vec<String> = args.iter().map(|&arg| arg.to_owned()).collect();
                let mut session = keep(&fx, &project, &args);
                let case = format!("{exists} {changed} {args:?}");
                let hidden = |session: &mut Session, when: &str| {
                    for path in [link, place] {
                        let read = format!("grep -q . {path}");
                        assert!(!session.can(&read), "{case}: {path} shows {when}");
                    }
                    assert!(
                        session.can("cat ~/keys/open ~/place/open"),
                        "{case}: {when}"
                    );
                };
                hidden(&mut session, "at the start");
                fx.replace(changed, &login());
                fx.follow(&project, &mut session);
                hidden(&mut session, "after the change");
            }
        }
    }

    // A place that the session can write stops the start, also with no file yet.
    for (folder, config) in [
        (
            "~/open",
            "[jail]\nshow = [\"{bin}/\"]\nwrite = [\"~/open/\"]\n",
        ),
        ("~/Projects/foo", BIN),
    ] {
        fx.mkdir(folder);
        fx.link(fx.path(folder).join("auth"), link);
        fx.config(config);
        for exists in [false, true] {
            if exists {
                fx.write(format!("{folder}/auth"), &login());
            }
            let start = fx.ab(&["run", "--profile", "tool", "--", "sh", "-c", RUNS]);
            let outcome = start.dir(&project).go().exits(78).never_says(&[RAN]);
            let named = ["/keys/auth".to_owned(), format!("{}/auth", &folder[1..])];
            assert!(
                named.iter().any(|name| outcome.stderr.contains(name)),
                "no file: {outcome:#?}"
            );
            outcome.stderr_says(&[&folder[1..], "move"]);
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
        "!cat /dev/fd/\"${pipe}\" > {}/login; test -z \"${variable}\" && echo removed; {}",
        claude.state,
        own_processes()
    );
    let outcome = fx
        .ab(&["run", "--", &claude.command, &script])
        .dir(&project)
        .env(&variable, &token)
        .go()
        .exits(0);

    outcome.says(&["answer 1\nremoved\n", "AGENTS_BUNKER_JAIL=1"]);
    assert_eq!(fx.read(format!("{}/login", claude.state)).trim_end(), token);

    // Codex and a plain command get neither this token nor the one of an agent file
    // that nobody uses. The search prints a word in place of what it finds, and no
    // pattern matches itself, because the search also reads its own text.
    let codex = Agent::install(&fx, "codex");
    fx.catalog(
        "agents/odd",
        "description = \"Not in use\"\ncommand = \"odd\"\nlogin.token_env = \"ODD_TOKEN\"\n",
    );
    let [other, own] = ["odd", "own"].map(|label| fx.secret(label));
    for (file, value) in [("one", &token), ("two", &other), ("three", &own)] {
        fx.write(project.join(file), value);
    }
    let (first, rest) = variable.split_at(1);
    let search = format!(
        "all=$({}); has() {{ printf '%s\\n' \"$all\" | grep -q \"$@\"; }}; \
         has '^[A]GENTS_BUNKER_JAIL=1' && echo searched; \
         has '^[{first}]{rest}=.' && echo name one; has '^[O]DD_TOKEN=' && echo name two; \
         for file in one two three; do has -F -f $file && echo value $file; done; true",
        own_processes()
    );
    let found = [
        vec!["run", "--", &codex.command, &format!("!{search}")],
        vec!["run", "--", "sh", "-c", &search],
    ]
    .map(|args| {
        let start = fx.ab(&args).dir(&project);
        let start = start.env(&variable, &token).env("ODD_TOKEN", &other);
        start.go().exits(0).stdout.replace("answer 1\n", "")
    });
    assert_eq!(found, ["searched\n", "searched\n"]);

    // Only the value of the caller leaves, and not one of the configuration.
    let set = |value: &str| fx.config(&format!("{BIN}env = {{ {variable} = \"{value}\" }}\n"));
    set(&own);
    let script = format!(
        "for file in one three; do [ \"${variable}\" = \"$(cat $file)\" ] && echo value $file; done; true"
    );
    let start = fx.jail(&project, &script).env(&variable, &token);
    assert_eq!(start.go().exits(0).stdout, "value three\n");

    // The agent gets the value of the configuration through the pipe. An empty one
    // counts as not set, so the one of the caller goes there.
    let file = format!("{}/login", claude.state);
    let script = format!("!cat /dev/fd/\"${pipe}\" > {file}; {search}");
    for (value, expected) in [(own.as_str(), &own), ("", &token)] {
        set(value);
        let start = fx
            .ab(&["run", "--", &claude.command, &script])
            .dir(&project);
        let outcome = start.env(&variable, &token).go().exits(0);
        assert!(outcome.stdout.ends_with("\nsearched\n"), "{outcome:#?}");
        let same = fx.read(&file).trim_end() == expected;
        assert!(same, "another token, empty: {}", value.is_empty());
    }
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
        let shown = opencode.login_files_in_the_jail();
        assert!(
            shown.iter().any(|file| expand(&fx, file) == path),
            "OpenCode names no {name}: {shown:?}"
        );
    }
    let opencode_reason = opencode.login("visible_reason").expect("a reason");
    let claude = Agent::install(&fx, "claude");
    let claude_reason = claude.login("visible_reason").expect("a reason");
    fx.config("agents = [\"claude\", \"codex\", \"opencode\"]\n");
    fx.setup();

    let text = fx.ab(&["doctor", "agents"]).go().exits(0).stdout;
    let report = fx.ab(&["doctor", "agents", "--json"]).go().exits(0).json();

    let mut expected = vec!["login-visible".to_owned(), reason, opencode_reason];
    expected.push(claude_reason);
    let own = claude.logins_of_the_sessions();
    let own = own.iter().map(|(host, _)| host);
    for file in codex.login_files().iter().chain(&files).chain(own) {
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
}

/// VERIFIES agents:needed-login-is-an-accepted-risk
#[test]
fn login_that_an_agent_renews_is_the_one_of_the_host() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    fx.catalog(
        "agents/tool",
        "description = \"An agent\"\ncommand = \"tool\"\nwrite = [\"~/.tool/\"]\n\
         session.folders = { TOOL_CACHE = \"cache\" }\n\
         login = { files = [\"~/.tool/auth\"], visible_reason = \"The tool renews it\" }\n",
    );
    fx.config(BIN);
    fx.write("~/.tool/auth", "first\n");
    let args = ["run", "--profile", "tool", "--", "keep"].map(str::to_owned);
    let mut session = keep(&fx, &project, &args);
    // An agent writes into the file, or puts a new one in its place.
    for (old, new, way) in [
        ("first", "second", "echo second > ~/.tool/auth"),
        (
            "second",
            "third",
            "echo third > ~/.tool/new && mv ~/.tool/new ~/.tool/auth",
        ),
    ] {
        let read = session.run("cat ~/.tool/auth");
        assert_eq!(read, (0, format!("{old}\n")));
        assert!(session.can(way), "{way}");
        assert_eq!(fx.read("~/.tool/auth"), format!("{new}\n"));
    }
}

/// VERIFIES agents:needed-login-is-an-accepted-risk
/// VERIFIES jail:missing-path-is-handled-by-its-kind
#[test]
fn reason_alone_opens_no_login_for_writing() {
    const FILE: &str = "~/.tool/auth";
    let line = |list: &str, path: &str| format!("{list} = [\"{path}\"]\n");
    for (in_file, in_configuration, writes) in [
        (String::new(), String::new(), false),
        (line("show", FILE), String::new(), false),
        (line("write", FILE), String::new(), true),
        (String::new(), line("write", FILE), true),
        (String::new(), line("write", "~/.tool/"), true),
        // The line of `show` for the login itself wins, except over one of `write`
        // for the login in the same file.
        (line("show", FILE), line("write", FILE), false),
        (
            line("show", FILE) + &line("write", "~/.tool/"),
            String::new(),
            false,
        ),
        (
            line("show", FILE) + &line("write", FILE),
            String::new(),
            true,
        ),
    ] {
        let case = format!("{in_file:?}, {in_configuration:?}");
        let fx = Fixture::new();
        let project = fx.repository("~/Projects/foo");
        fx.mkdir("~/.tool");
        fx.catalog(
            "agents/tool",
            &format!(
                "description = \"An agent\"\ncommand = \"tool\"\n{in_file}\
                 login = {{ files = [\"{FILE}\"], visible_reason = \"The tool renews it\" }}\n"
            ),
        );
        let args = ["run", "--profile", "tool", "--", "keep"].map(str::to_owned);
        // The program creates no login file on the host, also where a line names it.
        fx.config(&format!("{BIN}{in_configuration}"));
        assert!(keep(&fx, &project, &args).can("true"), "{case}");
        assert!(!fx.exists(FILE), "{case}");

        fx.write(FILE, "first\n");
        let mut session = keep(&fx, &project, &args);
        assert_eq!(
            session.run(&format!("cat {FILE}")),
            (0, "first\n".to_owned()),
            "{case}"
        );
        assert_eq!(
            session.can(&format!("echo second > {FILE}")),
            writes,
            "{case}"
        );
        if !writes {
            session.run("echo second > ~/.tool/new; mv -f ~/.tool/new ~/.tool/auth");
        }
        let expected = if writes { "second\n" } else { "first\n" };
        assert_eq!(fx.read(FILE), expected, "{case}");
    }
}

/// VERIFIES agents:login-is-hidden-where-possible
#[test]
fn reason_opens_no_login_in_a_hidden_folder() {
    // The agent file itself names the folder, or one that nobody uses.
    for name in ["tool", "other"] {
        let fx = Fixture::new();
        let project = fx.repository("~/Projects/foo");
        fx.write("~/.foo/login", &format!("{}\n", fx.secret("login")));
        for agent in ["tool", "other"] {
            let hidden = if agent == name {
                "hidden_folders = [\"~/.foo\"]\n"
            } else {
                ""
            };
            let login =
                "login = { files = [\"~/.foo/login\"], visible_reason = \"The tool renews it\" }\n";
            let login = if agent == "tool" { login } else { "" };
            fx.catalog(
                &format!("agents/{agent}"),
                &format!("description = \"An agent\"\ncommand = \"{agent}\"\n{hidden}{login}"),
            );
        }
        for (config, args) in sessions("tool") {
            fx.config(&config.replace(BIN, &bin_and(&["~/.foo/"])));
            let mut session = keep(&fx, &project, &args);
            assert!(session.can("true"), "{name}, {args:?}");
            assert!(!session.can("grep -qs . ~/.foo/login"), "{name}, {args:?}");
        }
    }
}

/// VERIFIES agents:needed-login-is-an-accepted-risk
/// VERIFIES agents:sessions-have-a-folder-of-their-own
#[test]
fn sessions_share_one_login() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    fx.catalog(
        "agents/foo",
        "description = \"An agent\"\ncommand = \"foo\"\nsession.folders = { FOO_HOME = \"data\" }\n\
         login = { files = [\"$FOO_HOME/auth\"], visible_reason = \"The agent renews it\" }\n",
    );
    // A line opens the folder above for each session.
    fx.write("~/.local/share/other", "beside\n");
    fx.config(&bin_and(&["~/.local/share/"]));
    let args = ["run", "--profile", "foo", "--", "keep"].map(str::to_owned);
    let mut plain = fx.session(&project);
    let mut first = keep(&fx, &project, &args);
    let mut second = keep(&fx, &project, &args);
    let way = "echo new-login > \"$FOO_HOME/new\" && mv \"$FOO_HOME/new\" \"$FOO_HOME/auth\"";
    assert!(first.can(way));
    assert_eq!(fx.read(format!("{CLIENTS}/foo/data/auth")), "new-login\n");
    let read = second.run("cat \"$FOO_HOME/auth\"");
    assert_eq!(read, (0, "new-login\n".to_owned()));
    // A session with no agent file finds it neither now nor after a new start.
    for plain in [&mut plain, &mut fx.session(&project)] {
        assert!(plain.can("cat ~/.local/share/other"));
        let check = stops_in_a_folder_of_the_host();
        let search = format!("{check}; grep -rls new-login ~ /tmp /run || echo none");
        assert_eq!(plain.run(&search), (0, "none\n".to_owned()));
    }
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

/// A server of `OpenCode` on the host, whose files name it in the two folders. A
/// variable can name them, and the user can open the state folder.
fn server_of_opencode(state: &str, config: &str, named: bool, opened: bool) {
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
            // Each terminal has a file of its own.
            fx.replace(
                format!("{}/pty/one/service.json", folders[0]),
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
    let check = stops_in_a_folder_of_the_host();
    let start = fx.start(&["sh", "-c", &check]);
    start.go().exits(9).says(&["/run is that of the host"]);
    fx.script(
        "bin/look",
        &format!(
            "#!/bin/sh\nif [ -z \"$FOLDERS\" ]; then {check}; fi\n\
             {command} run hello\necho == files\n\
             grep -rls 'plante[d]-server' \"$HOME\" \"$XDG_RUNTIME_DIR\" ${{FOLDERS:-/run /tmp}} | sort -u\n"
        ),
    );
    if named {
        fx.set_env("XDG_STATE_HOME", fx.mkdir(state));
        fx.set_env("XDG_CONFIG_HOME", fx.mkdir(config));
    }
    let configure = |text: &str| {
        let written = if opened {
            fx.config(&text.replace(BIN, &bin_and(&[&format!("{state}/")])))
        } else {
            fx.config(text)
        };
        if named {
            fx.write(
                format!("{config}/agents-bunker/config.toml"),
                &fx.read(written),
            );
        }
        fx.setup();
    };
    // Outside the jail, the agent uses the server, and the search finds all
    // files. There, /tmp also holds the files of other tests.
    let outside = |files: &[PathBuf; 3]| {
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

/// Makes a socket at the path of the argument. The socket stays after the end.
const LISTENS: &str = "import socket, sys; socket.socket(socket.AF_UNIX).bind(sys.argv[1])";

/// A shared server of Codex opens its socket during a session.
fn server_of_codex(home: &str, named: bool) {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    let folder = fx.mkdir(home).join("app-server-control");
    let socket = folder.join("app-server-control.sock");
    // The folder of the caller counts only where a list names it.
    let write = if named {
        fx.set_env("CODEX_HOME", fx.path(home));
        "write = [\"$CODEX_HOME/\"]\n"
    } else {
        ""
    };
    for (text, args) in sessions("codex") {
        fx.config(&format!("{text}{write}"));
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
            // A server in a second session, which only that session sees.
            let mut second = keep(&fx, &project, &args);
            let own = "\"$CODEX_HOME/app-server-control/own.sock\"";
            let start = format!(
                "mkdir -p \"$CODEX_HOME/app-server-control\" && python3 -c '{LISTENS}' {own}"
            );
            assert!(second.can(&start), "{args:?}: no server in a session");
            assert!(second.can(&format!("test -S {own}")), "{args:?}: no socket");
            assert!(
                !session.can(&format!("ls -d {own}")),
                "{args:?}: the jail shows the socket of another session"
            );
            drop((session, second, server));
            std::fs::remove_file(&socket).expect("the server is gone");
        }
    }
}

/// An own file extends the shipped one and opens the folder above the server.
fn own_line_opens_no_server_of_codex(name: &str, home: &str, named: bool) {
    const REACHES: &str = "import socket; socket.socket(socket.AF_UNIX).connect(\"app-server-control.sock\"); print(\"reached\")";
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    let home = fx.mkdir(home);
    let folder = fx.mkdir(home.join("app-server-control"));
    // The path of a socket has a short limit, so a link leads to its folder.
    let link = fx.link(&folder, "server");
    let _server = UnixListener::bind(link.join("app-server-control.sock")).expect("a socket");
    // Only a line of `write` opens the folder of the caller.
    let mut lines = "show = [\"$CODEX_HOME/\"]\n".to_owned();
    if named {
        fx.set_env("CODEX_HOME", &home);
        lines.push_str("write = [\"$CODEX_HOME/\"]\n");
    }
    fx.catalog(
        &format!("agents/{name}"),
        &format!("description = \"An agent\"\nextends = \"codex\"\ncommand = \"{name}\"\n{lines}"),
    );
    let reach = format!("cd \"$CODEX_HOME/app-server-control\" && python3 -c '{REACHES}'");
    let host = fx.start(&["sh", "-c", &reach]).env("CODEX_HOME", &home);
    assert_eq!(host.go().exits(0).stdout, "reached\n", "on the host");
    for (config, args) in sessions(name) {
        fx.config(&config);
        let mut session = keep(&fx, &project, &args);
        assert!(session.can("test -d \"$CODEX_HOME\""), "{args:?}");
        assert!(
            !session.can(&reach),
            "{args:?}: a session reached the server"
        );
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

    state_of_claude(&fx, "~/.claude");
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
    server_of_opencode("~/.local/state", "~/.config", false, false);
    server_of_opencode("~/kept/state", "~/kept/config", true, false);
    server_of_opencode("~/.local/state", "~/.config", false, true);
    supervisor_of_claude();
}

/// VERIFIES agents:agent-uses-no-server-outside
#[test]
fn codex_uses_no_server_outside() {
    server_of_codex("~/.codex", false);
    server_of_codex("~/kept/codex", true);
    let sessions = format!("{CLIENTS}/codex/data");
    own_line_opens_no_server_of_codex("own", &sessions, false);
    own_line_opens_no_server_of_codex("own", "~/kept", true);
    own_line_opens_no_server_of_codex("codex", &sessions, false);
}

/// The configuration that opens a folder for reading or for writing.
fn opens(list: &str, folder: &str) -> String {
    if list == "write" {
        format!("{BIN}write = [\"{folder}\"]\n")
    } else {
        bin_and(&[folder])
    }
}

/// VERIFIES agents:agent-uses-no-server-outside
#[test]
fn opened_home_shows_an_empty_folder_of_the_host_agent() {
    for (name, folder, login) in [
        ("codex", "~/.codex", "auth.json"),
        ("pi", "~/.pi", "agent/auth.json"),
    ] {
        for list in ["write", "show"] {
            // The host can have the agent, or no folder of it.
            for exists in [true, false] {
                let case = format!("{name}, {list}, {exists}");
                let fx = Fixture::new();
                let project = fx.repository("~/Projects/foo");
                std::fs::remove_file(fx.path("~/.config/git/credentials")).expect("no login");
                let agent = Agent::install(&fx, name);
                let login = format!("{folder}/{login}");
                let secret = format!("{}\n", fx.secret("login"));
                if exists {
                    fx.write(&login, &secret);
                }
                fx.config(&opens(list, "~/"));

                let script = format!("!stat -c %a {folder}; ls -A {folder}; echo end");
                for turn in 1..=2 {
                    let outcome = prompt(&fx, &project, &agent.command, &script).exits(0);
                    let expected = format!("answer {turn}\n700\nend\n");
                    assert_eq!(outcome.stdout, expected, "{case}");
                }
                if exists {
                    assert_eq!(fx.read(&login), secret, "{case}");
                } else {
                    let new = fx.path(folder);
                    let mode = new.metadata().expect("the folder").mode();
                    assert_eq!(mode & 0o777, 0o700, "{case}");
                    let count = std::fs::read_dir(&new).expect("the folder").count();
                    assert_eq!(count, 0, "{case}");
                }
            }
        }
    }
}

/// VERIFIES agents:agent-uses-no-server-outside
/// VERIFIES agents:sessions-have-a-folder-of-their-own
#[test]
fn folder_of_the_sessions_stands_on_a_hidden_folder() {
    // The file `own` extends `tool`, which names the folder too and is not in use.
    for command in ["opencode", "tool", "own"] {
        let name = if command == "own" { "tool" } else { command };
        for list in ["", "write", "show"] {
            let case = format!("{command}, {list}");
            let fx = Fixture::new();
            let project = fx.repository("~/Projects/foo");
            let folder = format!("~/.local/share/{name}");
            let (command, state) = if name == "opencode" {
                let agent = Agent::install(&fx, name);
                (agent.command, agent.state)
            } else {
                fx.catalog(
                    "agents/tool",
                    "description = \"A tool\"\ncommand = \"tool\"\n\
                     hidden_folders = [\"$XDG_DATA_HOME/tool\"]\n\
                     session.folders = { \"$XDG_DATA_HOME/tool\" = \"data\" }\n",
                );
                let script = format!(
                    "#!/bin/sh\necho one >> {folder}/prompts || exit 1\n\
                     echo \"answer $(grep -c . {folder}/prompts)\"\neval \"${{1#?}}\"\n"
                );
                fx.catalog(
                    "agents/own",
                    "description = \"A tool\"\nextends = \"tool\"\ncommand = \"own\"\n",
                );
                fx.script(format!("bin/{command}"), &script);
                (command.to_owned(), format!("{CLIENTS}/tool/data"))
            };
            let secret = format!("{}\n", fx.secret("login"));
            let host = ["auth.json", "opencode.db"].map(|file| format!("{folder}/{file}"));
            for file in &host {
                fx.write(file, &secret);
            }
            fx.write("~/.local/share/other/note", "a note\n");
            fx.config(&if list.is_empty() {
                BIN.to_owned()
            } else {
                opens(list, "~/.local/share/")
            });

            let script = "!grep -rs 'plante[d]-' ~/.local/share || echo none";
            for turn in 1..=2 {
                let outcome = prompt(&fx, &project, &command, script).exits(0);
                let expected = format!("answer {turn}\nnone\n");
                assert_eq!(outcome.stdout, expected, "{case}");
            }
            for file in &host {
                assert_eq!(fx.read(file), secret, "{case}");
            }
            assert!(!fx.exists(format!("{folder}/prompts")), "{case}: the host");
            let prompts = fx.read(format!("{state}/prompts"));
            assert_eq!(prompts.lines().count(), 2, "{case}");
            let read = ["grep -q note ~/.local/share/other/note"];
            assert_eq!(fx.can(&project, &read), [!list.is_empty()], "{case}");
        }
    }
}

/// The user opens folders with no login of git in them.
fn without_git_login(fx: &Fixture) {
    std::fs::remove_file(fx.path("~/.config/git/credentials")).expect("no login of git");
}

/// The files of a server and a login of `OpenCode` on the host.
const SERVER: [&str; 4] = [
    "~/.local/share/opencode/auth.json",
    "~/.local/state/opencode/service.json",
    "~/.local/state/opencode/pty/one/service.json",
    "~/.config/opencode/service.json",
];

/// Starts such a server, or replaces its files. Each one holds the password.
fn server_files(fx: &Fixture) {
    let password = fx.secret("server");
    for file in SERVER {
        fx.replace(file, &format!("{{\"password\": \"{password}\"}}\n"));
    }
}

/// The configuration that opens the folders above these files.
const ABOVE: &str = "write = [\"~/.config/\", \"~/.local/share/\", \"~/.local/state/\"]\n";

/// Finds each planted secret in the opened folders.
const SEARCH: &str = "grep -rls 'plante[d]-' ~/.config ~/.local || true";

/// VERIFIES agents:agent-uses-no-server-outside
#[test]
fn each_session_hides_the_server_of_another_agent() {
    let nothing = || (0, String::new());
    // A line for the file or the folder itself opens nothing either.
    let lines = [
        ABOVE,
        "write = [\"~/.config/\", \"~/.local/\", \"~/.config/opencode/\", \"~/.local/share/opencode/\", \"~/.local/state/opencode/pty/\"]\n",
    ];
    for (case, args) in [
        ("no agent", &["run", "--", "keep"][..]),
        ("codex", &["run", "--profile", "codex", "--", "keep"]),
        ("a user file", &["run", "--profile", "mine", "--", "keep"]),
    ] {
        for line in lines {
            let fx = Fixture::new();
            let project = fx.repository("~/Projects/foo");
            without_git_login(&fx);
            fx.catalog(
                "agents/mine",
                "description = \"An agent\"\ncommand = \"mine\"\nwrite = [\"~/.config/mine/\"]\n",
            );
            fx.mkdir("~/.config/mine");
            server_files(&fx);
            fx.write("~/.config/opencode/opencode.json", &fx.secret("settings"));
            fx.config(&format!("{BIN}{line}"));
            let args: Vec<String> = args.iter().map(|&arg| arg.to_owned()).collect();
            let mut session = keep(&fx, &project, &args);
            assert_eq!(session.run(SEARCH), nothing(), "{case}: {line}");
            assert!(session.can("echo a > ~/.config/a"), "{case}: {line}");
            assert_eq!(fx.read("~/.config/a"), "a\n", "{case}: {line}");

            // The server replaces its files, and writes one more.
            server_files(&fx);
            fx.write("~/.local/state/opencode/more.json", &fx.secret("more"));
            fx.follow(&project, &mut session);
            assert_eq!(session.run(SEARCH), nothing(), "{case}, later: {line}");
        }
    }
}

/// VERIFIES agents:agent-uses-no-server-outside
#[test]
fn missing_hidden_folder_stops_nothing() {
    const FOLDERS: [&str; 5] = [
        "~/.config/opencode",
        "~/.local/state/opencode",
        "~/.local/share/opencode",
        "~/.codex",
        "~/.pi",
    ];
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    without_git_login(&fx);
    fx.mkdir("~/.local/share");
    fx.mkdir("~/.local/state");
    let made = |when: &str, expected: &[&str]| {
        let found = FOLDERS.iter().filter(|folder| fx.exists(folder));
        let found: Vec<&str> = found.copied().collect();
        assert_eq!(found, expected, "{when}");
    };

    // Nothing opens a folder above.
    let quiet = |outcome: Outcome| {
        let outcome = outcome.exits(0).says(&[RAN]);
        outcome.never_says(&["opencode", ".codex", ".pi", "anthropic"]);
    };
    quiet(fx.jail(&project, RUNS).go());
    let read = FOLDERS.map(|folder| format!("ls -d {folder}"));
    let read = read.each_ref().map(String::as_str);
    assert_eq!(fx.can(&project, &read), [false; 5]);
    made("with no list", &[]);

    // A list makes those in the opened folders, for the server that starts later.
    // A variable can name a folder that does not exist.
    fx.config(&format!("[jail]\n{ABOVE}"));
    let gone = fx.path("~/gone");
    quiet(
        fx.jail(&project, RUNS)
            .env("ANTHROPIC_CONFIG_DIR", &gone)
            .go(),
    );
    assert!(!gone.exists(), "a new folder for the variable");
    made("with a list", &FOLDERS[..3]);
    for folder in &FOLDERS[..3] {
        let rights = fx.path(folder).metadata().expect("the folder").mode();
        assert_eq!(rights & 0o777, 0o700, "{folder}");
        std::fs::remove_dir(fx.path(folder)).expect("an empty folder");
    }
    let mut session = fx.session(&project);
    server_files(&fx);
    fx.follow(&project, &mut session);
    assert_eq!(session.run(SEARCH), (0, String::new()));

    // Such a folder that cannot come could show the files of a later server.
    let shut = fx.mkdir("~/shut");
    std::fs::set_permissions(&shut, std::fs::Permissions::from_mode(0o500)).expect("the mode");
    fx.catalog(
        "agents/mine",
        "description = \"An agent\"\ncommand = \"mine\"\nhidden_folders = [\"~/shut/mine\"]\n",
    );
    fx.config("[jail]\nshow = [\"~/shut/\"]\n");
    let outcome = fx.jail(&project, RUNS).go().exits(70);
    outcome.never_says(&[RAN]).stderr_says(&["/shut/mine"]);
    fx.config(&format!("[jail]\n{ABOVE}"));

    // The present rule on the value of a variable holds here too.
    let start = fx.jail(&project, RUNS).env("ANTHROPIC_CONFIG_DIR", "docs");
    let outcome = start.go().exits(78).never_says(&[RAN]);
    outcome.stderr_says(&["ANTHROPIC_CONFIG_DIR"]);
}

/// VERIFIES agents:agent-uses-no-server-outside
/// VERIFIES jail:read-only-inside-writable
#[test]
fn hidden_folder_behind_a_link_stays_hidden() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    without_git_login(&fx);
    let real = fx.mkdir("~/Projects/dotfiles/opencode");
    fx.link(&real, "~/.config/opencode");
    let search = "grep -rls 'plante[d]-' ~/Projects ~/.config || true";
    for config in ["", "[jail]\nshow = [\"~/.config/\"]\n"] {
        fx.config(config);
        server_files(&fx);
        let mut session = fx.session(&project);
        assert_eq!(session.run(search), (0, String::new()), "{config}");
        server_files(&fx);
        fx.follow(&project, &mut session);
        assert_eq!(session.run(search), (0, String::new()), "{config}, later");
    }
    assert!(
        real.join("service.json").exists(),
        "the file is in its place"
    );

    // A session can change this link.
    fx.config("[jail]\nwrite = [\"~/.config/\"]\n");
    let outcome = fx.jail(&project, RUNS).go().exits(78).never_says(&[RAN]);
    outcome.stderr_says(&["/.config/opencode"]);
}

/// VERIFIES agents:agent-uses-no-server-outside
/// VERIFIES agents:sessions-have-a-folder-of-their-own
#[test]
fn list_or_variable_opens_no_hidden_folder() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    without_git_login(&fx);
    fx.write("~/.foo/login", "a login\n");
    fx.write("~/.foo/open", "open\n");
    fx.write("~/.foo/inner/b", "b\n");
    let run = "#!/bin/sh\nfor script; do :; done\neval \"$script\"\n";
    let agent = |name: &str, text: &str| {
        fx.script(format!("bin/{name}"), run);
        let text = format!("description = \"An agent\"\ncommand = \"{name}\"\n{text}\n");
        fx.catalog(&format!("agents/{name}"), &text);
    };
    let hides = "hidden_folders = [\"~/.foo\"]\n";
    agent(
        "first",
        &format!("{hides}session.folders = {{ FOO_HOME = \"data\" }}"),
    );
    agent("above", "extends = \"first\"\nshow = [\"~/\"]");
    // Only a line for a path inside the folder counts, with an agent in use that
    // names the folder.
    agent("inside", "extends = \"first\"\nshow = [\"~/.foo/open\"]");
    agent("whole", &format!("{hides}show = [\"~/.foo/\"]"));
    agent("other", "show = [\"~/.foo/\"]");
    fx.config(BIN);
    let script = "for file in login open inner/b; do cat ~/.foo/$file 2>/dev/null; done; true";
    for (name, shown) in [
        ("first", ""),
        ("above", ""),
        ("inside", "open\n"),
        ("whole", ""),
        ("other", ""),
    ] {
        let start = fx.ab(&["run", "--", name, script]).dir(&project);
        assert_eq!(start.go().exits(0).stdout, shown, "{name}");
    }
    // The line of another file in use opens nothing there.
    agent("part", "show = [\"~/.foo/open\"]");
    fx.config(&format!("agents = [\"part\"]\n{BIN}"));
    let start = fx.ab(&["run", "--", "first", script]).dir(&project);
    assert_eq!(start.go().exits(0).stdout, "", "another file");
    // The same holds for the lists of the configuration, where only a line with
    // no wildcard counts.
    for (lines, shown) in [
        (&["~/.foo/*"][..], ""),
        (&["~/.foo/"], ""),
        (&["~/"], ""),
        (&["~/.foo/open"], "open\n"),
        (&["~/", "~/.foo/", "~/.foo/inner/"], "b\n"),
    ] {
        fx.config(&bin_and(lines));
        for (args, shown) in [
            (&["run", "--", "sh", "-c", script][..], ""),
            (&["run", "--", "other", script], ""),
            (&["run", "--", "first", script], shown),
        ] {
            let outcome = fx.ab(args).dir(&project).go().exits(0);
            assert_eq!(outcome.stdout, shown, "{lines:?}, {args:?}");
        }
    }

    // The caller gives a session such a folder, or one inside it. No line helps.
    let line = "write = [\"$FOO_HOME/\"]\n";
    fx.link(fx.path("~/.foo"), "~/way");
    fx.link(fx.path("~/.foo/inner"), "~/inside");
    for config in [
        bin_and(&["~/.foo/"]),
        format!("{BIN}{line}"),
        format!("{BIN}write = [\"~/.foo/\", \"~/.foo/inner/\"]\n"),
    ] {
        fx.config(&config);
        for folder in ["~/.foo", "~/.foo/inner", "~/way", "~/inside"] {
            let start = fx.ab(&["run", "--", "first", RUNS]).dir(&project);
            let outcome = start.env("FOO_HOME", fx.path(folder)).go().exits(78);
            let outcome = outcome.never_says(&[RAN, "write = ", "show = "]);
            outcome.stderr_says(&["FOO_HOME", "unset", "another", "copy"]);
        }
    }
    // The same for the shipped files.
    for (name, variable, folder) in [
        ("codex", "CODEX_HOME", "~/.codex"),
        ("pi", "PI_CODING_AGENT_DIR", "~/.pi/agent"),
    ] {
        let agent = Agent::install(&fx, name);
        fx.config(&format!("{BIN}write = [\"${variable}/\"]\n"));
        let start = fx.ab(&["run", "--", &agent.command, "hello"]).dir(&project);
        let outcome = start.env(variable, fx.mkdir(folder)).go().exits(78);
        let outcome = outcome.never_says(&["answer", "write = "]);
        outcome.stderr_says(&[variable, "unset", "another", "copy"]);
    }
}

/// VERIFIES agents:sessions-have-a-folder-of-their-own
#[test]
fn folder_of_the_sessions_is_closed_to_another_agent() {
    for list in ["write", "show"] {
        let fx = Fixture::new();
        let project = fx.repository("~/Projects/foo");
        let codex = Agent::install(&fx, "codex");
        let other = Agent::install(&fx, "pi");
        fx.config(&opens(list, "~/.local/share/"));
        fx.mkdir("~/.local/share");
        let data = fx.path("~/.local/share/agents-bunker");
        // This session runs before the agent has its folder.
        let mut first = fx.session(&project);
        assert!(first.can("true"), "{list}");
        let mode = data.metadata().expect("the data folder").mode();
        assert_eq!(mode & 0o777, 0o700, "{list}");

        let ask = |agent: &Agent, script: &str| {
            let outcome = prompt(&fx, &project, &agent.command, &format!("!{script}"));
            outcome.exits(0).stdout
        };
        let part = codex.state.clone();
        first.run(&format!("mkdir -p {part}; echo new > {part}/hooks.json"));
        let secret = fx.secret("login");
        let make = format!("ls {part}/hooks.json 2>/dev/null; echo '{secret}' > {part}/auth.json");
        assert_eq!(ask(&codex, &make), "answer 1\n", "{list}: a planted file");
        let login = format!("{}/auth.json", codex.state);
        assert!(fx.read(&login).contains(&secret), "{list}: no login");
        let search = "grep -rls 'plante[d]-' ~/.local/share || true";
        assert_eq!(first.run(search), (0, String::new()), "{list}");
        drop(first);
        // A later start with a line for a part of the folder.
        for line in ["~/.local/share/", &format!("{part}/")] {
            fx.config(&opens(list, line));
            let case = format!("{list}, {line}");
            let plant = format!("mkdir -p {part}; echo new > {part}/hooks.json; true");
            let script = format!("{search}; {plant}");
            let plain = fx.jail(&project, &script).go().exits(0);
            assert_eq!(plain.stdout, "", "{case}");
            let answer = ask(&other, &script);
            assert_eq!(answer.lines().count(), 1, "{case}: {answer}");
            // The next session of the agent has its login, and no file of the others.
            fx.config(&opens(list, "~/.local/share/"));
            let look = format!("ls {part}/hooks.json 2>/dev/null; grep -c . {part}/auth.json");
            let answer = ask(&codex, &look);
            assert!(answer.ends_with("\n1\n"), "{case}: {answer}");
            assert_eq!(answer.lines().count(), 2, "{case}: {answer}");
        }
        assert_eq!(fx.read(&login), format!("{secret}\n"), "{list}");
        assert!(!fx.exists(format!("{part}/hooks.json")), "{list}");
    }

    let logins = format!("{CLIENTS}/claude/data");
    variable_opens_no_folder_of_the_program(&logins, "~/.local/share");
}

/// VERIFIES agents:sessions-have-a-folder-of-their-own
/// VERIFIES jail:read-only-inside-writable
#[test]
fn folder_of_the_sessions_stays_writable_below_a_protected_one() {
    let own = format!("{CLIENTS}/tool/data");
    // The key in the agent file, the folder in the jail, the protected folder, and
    // whether a session can write its own folder.
    for (key, place, protected, writes) in [
        ("TOOL_HOME", own.as_str(), "~/.local/share", true),
        ("TOOL_HOME", &own, &own, false),
        ("~/.tool/data", "~/.tool/data", "~/.tool", true),
        ("~/.tool/data", "~/.tool/data", "~/.tool/data", false),
    ] {
        let fx = Fixture::new();
        let project = fx.repository("~/Projects/foo");
        agent_with_a_folder(&fx, key);
        for folder in ["~/.local/share", "~/.tool"] {
            fx.mkdir(folder);
        }
        fx.config(&format!(
            "{BIN}write = [\"~/.local/\", \"~/.tool/\"]\nprotected = [\"{protected}\"]\n"
        ));
        let args = ["run", "--profile", "tool", "--", "keep"].map(str::to_owned);
        let mut session = keep(&fx, &project, &args);
        let case = format!("{key}, {protected}");
        assert!(session.can("echo a > ~/.local/new"), "{case}");
        let can = session.can(&format!("echo a > {place}/state"));
        assert_eq!(can, writes, "{case}");
        assert_eq!(fx.exists(format!("{own}/state")), writes, "{case}");
        // Only the folder of the sessions is open in the protected one.
        for folder in ["~/.local/share", "~/.tool"] {
            let can = session.can(&format!("echo a > {folder}/new"));
            assert_eq!(can, folder != protected, "{case}: {folder}");
        }
    }

    // A folder of the caller is no such folder, so the protected one wins.
    let fx = Fixture::new();
    let state = fx.write("~/.tool/data/state", "of the host\n");
    let lines = "write = [\"~/.tool/data/\"]\nprotected = [\"~/.tool\"]";
    start_in_a_folder_of_the_caller(&fx, "~/.tool/data", lines).exits(0);
    let mut session = fx.session(fx.path("~/Projects/foo"));
    assert!(!session.can("echo a > ~/.tool/data/new"), "a new file");
    assert!(
        !session.can("echo a > ~/.tool/data/state"),
        "a changed file"
    );
    assert_eq!(fx.read(state), "of the host\n");
}

/// VERIFIES agents:sessions-have-a-folder-of-their-own
#[test]
fn one_login_file_is_enough() {
    const REASON: &str = "The tool renews its login in this place";
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    fx.script("bin/tool", "#!/bin/sh\necho ran\n");
    fx.catalog(
        "agents/tool",
        &format!(
            "description = \"A tool\"\ncommand = \"tool\"\nsession.folders = {{ TOOL_HOME = \"home\" }}\n\
             login = {{ files = [\"$TOOL_HOME/auth\", \"$TOOL_HOME/servers\"], visible_reason = \"{REASON}\" }}\n"
        ),
    );
    fx.config(BIN);
    let own = format!("{CLIENTS}/tool/home");
    let start = || {
        let start = fx.ab(&["run", "--", "tool"]).dir(&project);
        start.go().exits(0).says(&["ran"])
    };
    let place = "agents-bunker/clients/tool/home";
    for name in ["servers", "auth"] {
        let file = fx.write(format!("{own}/{name}"), "a login\n");
        start().never_says(&[REASON]);
        std::fs::remove_file(file).expect("the login goes");
        start().stderr_says(&[REASON, place]);
    }

    // The shipped files name a second one for the logins of MCP servers.
    for (name, files) in [
        ("codex", ["auth.json", ".credentials.json"]),
        ("pi", ["auth.json", "mcp-auth.json"]),
    ] {
        let agent = Agent::install(&fx, name);
        let files = files.map(|file| format!("{}/{file}", agent.state));
        assert_eq!(agent.login_files(), files, "{name}");
    }
}

/// The content of each file below some paths of the host, and the folders. Two
/// equal values mean that no session changed one of them.
fn contents(fx: &Fixture, paths: &[&str]) -> Vec<(PathBuf, String)> {
    let paths: Vec<PathBuf> = paths.iter().map(|path| fx.path(path)).collect();
    let state = fx.home_state().into_keys();
    state
        .filter(|path| paths.iter().any(|root| path.starts_with(root)))
        .map(|path| {
            let text = std::fs::read_to_string(&path).unwrap_or_default();
            (path, text)
        })
        .collect()
}

/// Requires that a session changes no file and creates no file at the paths, and
/// that it goes on after each failed write.
#[track_caller]
fn changes_nothing(fx: &Fixture, session: &mut Session, roots: &[&str], paths: &[String]) {
    let before = contents(fx, roots);
    for path in paths {
        for way in [
            format!("echo changed >> {path}"),
            format!("mkdir -p $(dirname {path}); echo new > {path}.new && mv -f {path}.new {path}"),
            format!("mkdir -p {path} && echo new > {path}/planted"),
            format!("rm -rf {path}"),
        ] {
            session.run(&way);
            assert_eq!(contents(fx, roots), before, "after: {way}");
        }
    }
    assert!(
        session.can("echo a > after-the-writes"),
        "the session ended"
    );
}

/// The caller names the state folder. An own file extends the shipped one, and its
/// lines name that folder and one more place in it, which is possibly a link.
fn own_file_opens_a_place_in_the_state_folder(linked: bool) {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    let folder = "~/.claude-work";
    for folder in ["~/.claude", folder] {
        state_of_claude(&fx, folder);
    }
    fx.set_env("CLAUDE_CONFIG_DIR", fx.path(folder));
    let place = format!("{folder}/sessions");
    let login = format!("{folder}/.credentials.json");
    if linked {
        fx.link(fx.mkdir("~/kept/sessions"), &place);
        fx.write(&login, &format!("{}\n", fx.secret("login")));
    } else {
        fx.mkdir(&place);
    }
    let files = [
        "settings.json",
        "hooks/check",
        "statusline-command.sh",
        "statusline.sh",
    ];
    for file in files {
        fx.write(format!("{folder}/{file}"), "kept\n");
    }
    let own = |lines: &str| {
        let text = format!(
            "description = \"An agent\"\nextends = \"claude\"\ncommand = \"mine\"\n{lines}\n"
        );
        fx.catalog("agents/mine", &text);
    };
    own("write = [\"$CLAUDE_CONFIG_DIR/\", \"$CLAUDE_CONFIG_DIR/sessions/\"]");
    fx.config(BIN);
    let script = format!(
        "cd {folder}; for file in {}; do cat $file; (echo a >> $file) 2>/dev/null && echo changed; done
         for name in projects sessions; do echo a > $name/a; done 2>/dev/null; grep -qs . {login} && echo login; true",
        files.join(" ")
    );
    let token = fx.secret("token");
    for (name, token) in [("claude", None), ("mine", None), ("mine", Some(&token))] {
        let case = format!("{name}, {linked}, {}", token.is_some());
        let start = fx.ab(&["run", "--profile", name, "--", "sh", "-c", &script]);
        let start = token.into_iter().fold(start.dir(&project), |start, token| {
            start.env("CLAUDE_CODE_OAUTH_TOKEN", token)
        });
        let outcome = start.go().exits(0);
        assert_eq!(outcome.stdout, "kept\n".repeat(4), "{case}");
        let new = ["projects", "sessions"].map(|place| {
            let file = fx.path(format!("{folder}/{place}/a"));
            std::fs::remove_file(file).is_ok()
        });
        assert_eq!(new, [true, name == "mine"], "{case}: on the host");
    }

    // A line with a wildcard opens nothing in the folder that the shipped file closes.
    own("write = [\"~/.claude/*\"]");
    let files = ["settings.json", "hooks/check", "CLAUDE.md"].map(|name| {
        let file = format!("~/.claude/{name}");
        fx.write(&file, "kept\n");
        file
    });
    let script = format!(
        "for file in {}; do cat $file; echo a >> $file; done 2>/dev/null; true",
        files.join(" ")
    );
    let args = ["run", "--profile", "mine", "--", "sh", "-c", &script];
    let outcome = fx.ab(&args).dir(&project).go().exits(0);
    assert_eq!(outcome.stdout, "kept\n".repeat(3));
    let host = files.each_ref().map(|file| fx.read(file));
    assert_eq!(host, ["kept\n"; 3], "a file of the host changed");

    // The same holds for a line of the configuration, and of another file in use.
    // Of these, only the configuration opens a hook that it names with no wildcard.
    let hook = "~/.claude/hooks/check";
    let other = |from: &str, lines: &str| {
        let (list, key) = match from {
            "agent" => ("agents", "command = \"other\""),
            "tool" => ("tools", "kind = \"tool\""),
            _ => return fx.config(&format!("{BIN}{lines}")),
        };
        let text = format!("description = \"Another file\"\n{key}\n{lines}");
        fx.catalog(&format!("{list}/other"), &text);
        fx.config(&format!("{list} = [\"other\"]\n{BIN}"))
    };
    // An agent file can add its own arguments before the script.
    let last = "#!/bin/sh\nfor script; do :; done\neval \"$script\"\n";
    fx.script("bin/last", last);
    let run = |name: &str, script: &str| {
        let args = ["run", "--profile", name, "--", "last", script];
        fx.ab(&args).dir(&project).go().exits(0).stdout
    };
    for (line, from, changed) in [
        ("~/.claude/hooks/*", "configuration", "kept\n"),
        // The folder itself is no place inside it.
        (
            "~/.claude/\", \"~/.claude/hooks/*",
            "configuration",
            "kept\n",
        ),
        ("~/.claude/hooks/*", "agent", "kept\n"),
        ("~/.claude/hooks/*", "tool", "kept\n"),
        (hook, "agent", "kept\n"),
        (hook, "tool", "kept\n"),
        (hook, "configuration", "kept\na\n"),
    ] {
        other(from, &format!("write = [\"{line}\"]\n"));
        assert_eq!(run("claude", &script), "kept\n".repeat(3), "{from}: {line}");
        assert_eq!(fx.read(hook), changed, "{from}: {line}");
    }
    // A line of `show` in another file opens nothing that the shipped file closes.
    // Where both close the folder, what both open for writing stays writable.
    fx.write("~/.claude/note", "a note\n");
    let both =
        "show = [\"!~/.claude/\", \"~/.claude/projects/\"]\nwrite = [\"~/.claude/projects/\"]\n";
    for from in ["agent", "tool"] {
        other(from, "show = [\"~/.claude/note\"]\n");
        let seen = run("claude", "grep -qs . ~/.claude/note && echo seen; true");
        assert_eq!(seen, "", "{from}: a closed file");
        other(from, both);
        run("claude", "echo a > ~/.claude/projects/new; true");
        let new = std::fs::remove_file(fx.path("~/.claude/projects/new"));
        assert!(new.is_ok(), "{from}: no new file on the host");
    }
    // Two files in use extend the shipped one. A hook opens only where both open it.
    let line = format!("write = [\"{hook}\"]\n");
    for (started, listed, changed) in [
        (&*line, "", "kept\n"),
        ("", &*line, "kept\n"),
        (&*line, &*line, "kept\na\n"),
    ] {
        fx.write(hook, "kept\n");
        own(started);
        other("agent", &format!("extends = \"claude\"\n{listed}"));
        assert_eq!(run("mine", &script), "kept\n".repeat(3));
        assert_eq!(fx.read(hook), changed, "started: {started}listed: {listed}");
    }
    // The shipped file itself can be listed too. The own file still opens what it
    // names, but only in its own session.
    fx.config(&format!("agents = [\"claude\"]\n{BIN}"));
    own(&format!(
        "write = [\"{hook}\", \"$CLAUDE_CONFIG_DIR/sessions/\"]"
    ));
    for (name, changed) in [("mine", "kept\na\n"), ("codex", "kept\n")] {
        fx.write(hook, "kept\n");
        assert_eq!(run(name, &script), "kept\n".repeat(3), "{name}");
        assert_eq!(fx.read(hook), changed, "{name}: the shipped file is listed");
    }
    run("mine", &format!("echo a > {place}/new; true"));
    assert!(fx.exists(format!("{place}/new")), "no new file on the host");
    // An own file with the name of the shipped one closes the folder as well.
    fx.write(hook, "kept\n");
    let same = fx.catalog(
        "agents/claude",
        "description = \"My own\"\nextends = \"claude\"\n",
    );
    fx.config(&format!("{BIN}write = [\"~/.claude/\"]\n"));
    let seen = run(
        "claude",
        &format!("{script}; cat ~/.claude/note 2>/dev/null; true"),
    );
    let host = files.each_ref().map(|file| fx.read(file));
    assert_eq!(host, ["kept\n"; 3], "an own file with the same name");
    assert_eq!(seen, "kept\n".repeat(3), "an own file with the same name");
    std::fs::remove_file(same).expect("the own file goes");
    fx.config(BIN);

    // With a line of `show` for the whole folder, the session still has a client
    // file of its own, because the one of the user can hold a key.
    own("show = [\"$CLAUDE_CONFIG_DIR/\"]");
    let client = format!("{folder}/.claude.json");
    let text = format!("{{ \"key\": \"{}\" }}\n", fx.secret("key"));
    fx.write(&client, &text);
    let script = format!("test -s {client} && echo its own; grep -rls 'planted-ke[y]-' ~; true");
    let args = ["run", "--profile", "mine", "--", "sh", "-c", &script];
    let outcome = fx.ab(&args).dir(&project).go().exits(0);
    assert_eq!(outcome.stdout, "its own\n");
    assert!(fx.read(&client) == text, "the file of the host changed");
}

/// VERIFIES agents:session-changes-no-code-of-its-agent
#[test]
fn session_changes_no_code_of_its_agent() {
    for linked in [false, true] {
        own_file_opens_a_place_in_the_state_folder(linked);
    }
    // The user can also name the folder by a variable.
    for (folder, named) in [("~/.claude", false), ("~/kept/claude", true)] {
        let fx = Fixture::new();
        let project = fx.repository("~/Projects/foo");
        fx.script("bin/claude", "#!/bin/sh\nexec sh\n");
        // The program of the agent itself can stand in the home folder.
        let program = "~/.local/share/claude/versions/1";
        fx.script(program, "#!/bin/sh\nexec sh\n");
        fx.link(fx.path(program), "~/.local/bin/claude");
        if named {
            fx.set_env("CLAUDE_CONFIG_DIR", fx.mkdir(folder));
        }
        let path = |name: &str| format!("{folder}/{name}");
        let text = "{ \"kept\": true }\n";
        for name in [
            "settings.json",
            "skills/one/SKILL.md",
            "plugins/cache/one/run",
        ] {
            fx.write(path(name), text);
        }
        fx.write("~/.claude.json", text);
        let present = [
            path("settings.json"),
            path("skills/one/SKILL.md"),
            path("plugins/cache/one/run"),
        ];
        let missing = [
            "workflows/one.md",
            "hooks/run",
            "agents/one.md",
            "commands/one.md",
            "rules/one.md",
            "output-styles/one.md",
            "CLAUDE.md",
            "settings.local.json",
            "keybindings.json",
        ]
        .map(path);
        for (config, args) in sessions("claude") {
            fx.config(&config);
            fx.setup();
            for name in ["workflows", "hooks", "settings.local.json"] {
                assert!(!fx.exists(path(name)), "the setup made {name}");
            }
            let mut session = keep(&fx, &project, &args);
            for path in &present {
                assert!(session.can(&format!("grep -q kept {path}")), "{path}");
                assert!(!session.can(&format!("echo >> {path}")), "{path}");
            }
            let roots = [
                folder,
                "~/.claude.json",
                "~/.local/bin",
                "~/.local/share/claude",
            ];
            let own = ["~/.claude.json", "~/.local/bin/claude", program].map(str::to_owned);
            let paths = [&present[..], &missing, &own].concat();
            changes_nothing(&fx, &mut session, &roots, &paths);
        }
    }
}

/// Creates the state that a session of Claude Code keeps. With a part missing,
/// no session starts.
fn state_of_claude(fx: &Fixture, folder: &str) {
    for name in ["projects", "plans", "tasks"] {
        fx.mkdir(format!("{folder}/{name}"));
    }
    fx.write(format!("{folder}/history.jsonl"), "");
}

/// VERIFIES agents:session-changes-no-code-of-its-agent
#[test]
fn session_reads_the_scripts_of_its_agent() {
    for (folder, named) in [("~/.claude", false), ("~/.claude-work", true)] {
        let fx = Fixture::new();
        let project = fx.repository("~/Projects/foo");
        fx.script("bin/claude", "#!/bin/sh\nexec sh\n");
        // The agent file names the usual folder too.
        for folder in ["~/.claude", folder] {
            state_of_claude(&fx, folder);
        }
        let folder = fx.path(folder);
        if named {
            fx.set_env("CLAUDE_CONFIG_DIR", &folder);
        }
        let scripts = ["hooks/check", "statusline-command.sh", "statusline.sh"].map(|name| {
            let path = fx.script(folder.join(name), "#!/bin/sh\necho kept\n");
            path.display().to_string()
        });
        for (config, args) in sessions("claude") {
            fx.config(&config);
            let mut session = keep(&fx, &project, &args);
            for path in &scripts {
                assert_eq!(session.run(path), (0, "kept\n".to_owned()), "{path}");
                assert!(!session.can(&format!("echo >> {path}")), "{path}");
            }
            let root = folder.to_str().expect("a path of text");
            changes_nothing(&fx, &mut session, &[root], &scripts);
        }
    }
}

/// VERIFIES agents:sessions-have-a-folder-of-their-own
/// VERIFIES agents:session-changes-no-code-of-its-agent
/// VERIFIES agents:login-is-hidden-where-possible
#[test]
fn variable_of_another_agent_file_leaves_the_folder_of_the_caller_closed() {
    // The settings have a proof of their own, with no login beside them.
    for has_login in [true, false] {
        let fx = Fixture::new();
        let project = fx.repository("~/Projects/foo");
        let folder = "~/work/claude";
        for folder in ["~/.claude", folder] {
            state_of_claude(&fx, folder);
        }
        let login = format!("{folder}/.credentials.json");
        if has_login {
            fx.write(&login, &format!("{}\n", fx.secret("login")));
        }
        let settings = format!("{folder}/settings.json");
        fx.write(&settings, "{ \"kept\": true }\n");
        fx.catalog(
            "agents/work",
            "description = \"An agent\"\ncommand = \"work\"\nsession.folders = { CLAUDE_CONFIG_DIR = \"data\" }\n",
        );
        fx.set_env("CLAUDE_CONFIG_DIR", fx.path(folder));
        let value = fx.mkdir("~/other").display().to_string();
        for (agents, args) in [
            (
                "[\"claude\"]",
                &["run", "--profile", "work", "--", "keep"][..],
            ),
            ("[\"claude\", \"work\"]", &["run", "--", "keep"]),
        ] {
            let case = format!("{has_login}, {agents}");
            fx.config(&format!(
                "agents = {agents}\n{}env = {{ CLAUDE_CONFIG_DIR = \"{value}\" }}\n",
                opens("write", "~/work/")
            ));
            let args: Vec<String> = args.iter().map(ToString::to_string).collect();
            let mut session = keep(&fx, &project, &args);
            assert!(session.can("echo a > ~/work/open"), "{case}");
            assert!(!session.can(&format!("grep -qs . {login}")), "{case}");
            assert!(session.can(&format!("grep -q kept {settings}")), "{case}");
            assert!(!session.can(&format!("echo >> {settings}")), "{case}");
            // A failure prints the content of the folder, so it holds no login here.
            if !has_login {
                let paths = std::slice::from_ref(&settings);
                changes_nothing(&fx, &mut session, &[folder], paths);
            }
        }
    }
}

/// VERIFIES agents:session-changes-no-code-of-its-agent
#[test]
fn data_of_a_plugin_stays_on_its_side() {
    for (folder, named) in [("~/.claude", false), ("~/.claude-work", true)] {
        let fx = Fixture::new();
        let project = fx.repository("~/Projects/foo");
        fx.script("bin/claude", "#!/bin/sh\nexec sh\n");
        for folder in ["~/.claude", folder] {
            state_of_claude(&fx, folder);
        }
        if named {
            fx.set_env("CLAUDE_CONFIG_DIR", fx.path(folder));
        }
        let plugins = fx.path(format!("{folder}/plugins"));
        let script = plugins.join("cache/shop/one/hook");
        fx.script(&script, "#!/bin/sh\necho kept\n");
        let mut files = vec![script.display().to_string()];
        for name in [
            "marketplaces/shop/list.json",
            "installed_plugins.json",
            "known_marketplaces.json",
        ] {
            let file = fx.write(plugins.join(name), "kept\n");
            files.push(file.display().to_string());
        }
        // A plugin can keep a login of its own, and only the four parts show.
        let token = format!("{}\n", fx.secret("plugin"));
        let login = fx.write(plugins.join("data/one/token"), &token);
        fx.write(plugins.join("other.json"), &token);
        for (config, args) in sessions("claude") {
            fx.config(&config);
            fx.setup();
            let mut session = keep(&fx, &project, &args);
            for file in &files {
                assert!(session.can(&format!("grep -q kept {file}")), "{file}");
            }
            assert_eq!(session.run(&files[0]), (0, "kept\n".to_owned()));
            let root = plugins.display().to_string();
            changes_nothing(&fx, &mut session, &[&root], &files);

            let search = format!("grep -rls 'plante[d]' {root} || true");
            assert_eq!(session.run(&search), (0, String::new()), "{args:?}");
            assert!(!session.can(&format!("test -e {root}/data/one/token")));
            let data = format!("{root}/data/one");
            let write = format!("mkdir -p {data} && echo new > {data}/state && cat {data}/state");
            assert_eq!(session.run(&write), (0, "new\n".to_owned()), "{args:?}");
            drop(session);
            assert_eq!(fx.read(&login), token);
            assert!(!plugins.join("data/one/state").exists(), "{args:?}");
        }
    }
}

/// VERIFIES agents:session-changes-no-code-of-its-agent
#[test]
fn sessions_leave_the_folders_of_the_host_agents() {
    // The files from which each agent on the host starts a command or loads code.
    // A session of the last one can read its files.
    for (name, folder, files, shown) in [
        (
            "codex",
            "~/.codex",
            &[
                "config.toml",
                "hooks.json",
                "rules/default.rules",
                "auth.json",
            ][..],
            false,
        ),
        (
            "pi",
            "~/.pi",
            &[
                "agent/settings.json",
                "agent/extensions/one.ts",
                "agent/trust.json",
                "agent/auth.json",
            ],
            false,
        ),
        (
            "opencode",
            "~/.config/opencode",
            &["opencode.json", "plugins/one.ts", "agents/one.md"],
            true,
        ),
    ] {
        let fx = Fixture::new();
        let project = fx.repository("~/Projects/foo");
        let agent = Agent::install(&fx, name);
        fx.script(format!("bin/{}", agent.command), "#!/bin/sh\nexec sh\n");
        let path = |file: &&str| format!("{folder}/{file}");
        for file in files.iter().map(path) {
            fx.write(file, "kept\n");
        }
        let missing = ["plugin/one.ts", "tools/one.ts", "hooks/run"].map(|file| path(&file));
        for (config, args) in sessions(name) {
            fx.config(&config);
            fx.setup();
            let mut session = keep(&fx, &project, &args);
            for file in files.iter().map(path) {
                let reads = session.can(&format!("grep -q kept {file}"));
                assert_eq!(reads, shown, "{name}: {file}");
            }
            let paths: Vec<String> = files.iter().map(path).chain(missing.clone()).collect();
            changes_nothing(&fx, &mut session, &[folder], &paths);
        }
    }
}

/// VERIFIES agents:sessions-have-a-folder-of-their-own
#[test]
fn sessions_have_a_folder_of_their_own() {
    const REASON: &str = "The tool renews its login in this place";
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    let other = fx.repository("~/Projects/bar");
    for name in ["tool", "wrapper", "placed"] {
        let run = "#!/bin/sh\nfor script; do :; done\neval \"$script\"\n";
        fx.script(format!("bin/{name}"), run);
    }
    let tool = |more: &str| {
        let text = format!(
            "description = \"A tool\"\ncommand = \"tool\"\n{more}show = [\"!$TOOL_HOME/run/\"]\n\
             session.folders = {{ TOOL_HOME = \"home\" }}\n\
             login = {{ files = [\"$TOOL_HOME/auth\"], visible_reason = \"{REASON}\", token_env = \"TOOL_TOKEN\", pipe_env = \"TOOL_PIPE\" }}\n"
        );
        fx.catalog("agents/tool", &text);
    };
    tool("");
    fx.catalog(
        "agents/wrapper",
        "description = \"A wrapper\"\nextends = \"tool\"\ncommand = \"wrapper\"\n",
    );
    fx.catalog(
        "agents/placed",
        "description = \"A tool\"\ncommand = \"placed\"\n\
         session.folders = { \"$XDG_DATA_HOME/placed\" = \"data\" }\n",
    );
    fx.config(BIN);
    // The agent of the host has a folder of its own, with a login.
    for folder in ["~/.tool", "~/.local/share/placed"] {
        fx.write(
            format!("{folder}/auth"),
            &format!("{}\n", fx.secret("login")),
        );
    }
    let run = |folder: &Path, command: &str, script: &str| {
        fx.ab(&["run", "--", command, script]).dir(folder)
    };

    // The first session makes the folder, and says why it needs a login there.
    let own = format!("{CLIENTS}/tool/home");
    let place = fx.path(&own).display().to_string();
    let start = |script: &str| run(&project, "tool", script).go().exits(0);
    let first = start(
        "echo \"$TOOL_HOME\"; ls -A \"$TOOL_HOME\" | grep -v '^run$'; ls -d ~/.tool 2>/dev/null; echo one > \"$TOOL_HOME/state\"",
    );
    assert_eq!(first.stdout, format!("{place}\n"));
    first.stderr_says(&[REASON, "agents-bunker/clients/tool/home"]);
    let mode = fx.path(&own).metadata().expect("the folder").mode();
    assert_eq!(mode & 0o777, 0o700, "the mode of the folder");
    assert_eq!(fx.read(format!("{own}/state")), "one\n");

    // The next ones share it, also those of another project, of a file that
    // extends this one, and of a command where the configuration lists the agent.
    fx.write(format!("{own}/auth"), "{ \"kind\": \"login\" }\n");
    let show = "echo \"$TOOL_HOME\"; cat \"$TOOL_HOME/state\"; grep -q login \"$TOOL_HOME/auth\" && echo login";
    let shown = format!("{place}\none\nlogin\n");
    for (folder, command) in [(&project, "tool"), (&other, "tool"), (&other, "wrapper")] {
        let outcome = run(folder, command, show).go().exits(0);
        assert_eq!(outcome.stdout, shown, "{command}");
        outcome.never_says(&[REASON]);
    }
    fx.config(&format!("agents = [\"tool\"]\n{BIN}"));
    assert_eq!(fx.jail(&project, show).go().exits(0).stdout, shown);
    fx.config(BIN);

    // The variable stands for the folder in each path of the file, and a hidden
    // path wins over the folder.
    for name in ["run/socket", "private"] {
        fx.write(format!("{own}/{name}"), "planted\n");
    }
    fx.config(&bin_and(&[&format!("!{own}/private")]));
    let search = "grep -rs planted \"$TOOL_HOME\" || echo none";
    assert_eq!(start(search).stdout, "none\n");
    fx.config(BIN);

    // For a path in place of the variable, the jail shows the folder there.
    let data = "~/.local/share/placed";
    let script = format!("ls -A {data}; echo two > {data}/state");
    for expected in ["", "state\n"] {
        let outcome = run(&project, "placed", &script).go().exits(0);
        assert_eq!(outcome.stdout, expected);
    }
    assert_eq!(fx.read(format!("{CLIENTS}/placed/data/state")), "two\n");
    assert!(
        !fx.exists(format!("{data}/state")),
        "the folder of the host"
    );

    // The caller sets the variable. Its folder counts only where a list names it.
    let foo = fx.mkdir("~/foo");
    let line = "write = [\"$TOOL_HOME/\"]";
    let write = format!("{RUNS}; echo three > \"$TOOL_HOME/file\"");
    let with = |value: &str| {
        let start = run(&project, "tool", &write).env("TOOL_HOME", value);
        start.go()
    };
    let foo_name = foo.to_str().expect("a path of text");
    let stops = |outcome: Outcome| {
        let outcome = outcome.exits(78).never_says(&[RAN]);
        outcome.stderr_says(&["TOOL_HOME"])
    };
    stops(with(foo_name)).stderr_says(&[line, "agents/tool.toml", "unset"]);
    fx.config(&format!("agents = [\"tool\"]\n{BIN}"));
    let listed = fx.jail(&project, RUNS).env("TOOL_HOME", foo_name).go();
    stops(listed).stderr_says(&[line]);
    assert!(!foo.join("file").exists(), "the command wrote");

    let in_file = || {
        tool(&format!("{line}\n"));
        fx.config(BIN);
    };
    let in_configuration = || {
        tool("");
        fx.config(&format!("{BIN}{line}\n"));
    };
    for lists in [&in_file as &dyn Fn(), &in_configuration] {
        lists();
        with(foo_name).exits(0);
        assert_eq!(fx.read(foo.join("file")), "three\n");
        std::fs::remove_file(foo.join("file")).expect("the file goes");
        // These values never count.
        for value in ["", "foo", fx.home.to_str().expect("a path of text")] {
            stops(with(value));
        }
    }
    // The agent on the host shares the login of the folder that the line opens.
    in_file();
    for folder in ["~/foo", "~/bar"] {
        fx.write(
            format!("{folder}/auth"),
            &format!("{}\n", fx.secret("login")),
        );
    }
    let renew = format!("echo new > ~/foo/auth && ! grep -qs . ~/bar/auth && {RUNS}");
    let start = run(&project, "tool", &renew).env("TOOL_HOME", foo_name);
    start.go().exits(0).says(&[RAN]);
    assert_eq!(fx.read(foo.join("auth")), "new\n");
    // With a token and no login there, the folder stays writable.
    std::fs::remove_file(foo.join("auth")).expect("the login goes");
    let start = run(&project, "tool", "echo a > ~/foo/state").env("TOOL_HOME", foo_name);
    start.env("TOOL_TOKEN", fx.secret("token")).go().exits(0);
    assert_eq!(fx.read(foo.join("state")), "a\n");
    // No line opens the folder of the sessions for a caller that names it.
    run(&project, "tool", "true").go().exits(0);
    stops(with(&place)).never_says(&["write = "]);

    // A hidden path wins over the list too.
    fx.write(foo.join("private"), "planted\n");
    fx.config(&format!("{}{line}\n", bin_and(&["!~/foo/private"])));
    let outcome = run(&project, "tool", search)
        .env("TOOL_HOME", foo_name)
        .go();
    assert_eq!(outcome.exits(0).stdout, "none\n");

    // The same for each folder of the program, also through a link. Only a start with
    // no variable finds the login there.
    let fx = Fixture::new();
    let own = format!("{CLIENTS}/foo/data");
    let login = fx.write(format!("{own}/login"), "of the agent\n");
    fx.link(fx.path(&own), "~/way");
    for folder in [
        "~/way",
        &own,
        "~/.local/share/agents-bunker",
        "~/.local/state/agents-bunker",
    ] {
        let line = format!("write = [\"{folder}/\"]");
        stops_for_the_variable(start_in_a_folder_of_the_caller(&fx, folder, &line));
        assert_eq!(fx.read(&login), "of the agent\n");
    }
    let start = fx.jail(fx.path("~/Projects/foo"), "cat \"$FOO_HOME/login\"");
    let outcome = start.without("FOO_HOME").go().exits(0);
    assert_eq!(outcome.stdout, "of the agent\n");
    // A value under `env` wins over the one of the caller, so nothing stops.
    let lines = format!("write = [\"{own}/\"]\nenv = {{ FOO_HOME = \"/of-env\" }}");
    start_in_a_folder_of_the_caller(&fx, &own, &lines).exits(0);
    let start = fx.jail(fx.path("~/Projects/foo"), "echo \"$FOO_HOME\"");
    assert_eq!(start.go().exits(0).stdout, "/of-env\n");

    // The same for its real place, where the data folder is behind a link.
    let fx = Fixture::new();
    fx.mkdir("~/.local");
    fx.link(fx.mkdir("disk"), "~/.local/share");
    let own = fx.path("disk/agents-bunker/clients/foo/data");
    let login = fx.write(own.join("login"), "of the agent\n");
    let own = own.to_str().expect("a path of text");
    let line = format!("write = [\"{own}/\"]");
    stops_for_the_variable(start_in_a_folder_of_the_caller(&fx, own, &line));
    assert_eq!(fx.read(login), "of the agent\n");
}

/// An agent that starts a shell, with a folder of its sessions at a path or in a
/// variable.
fn agent_with_a_folder(fx: &Fixture, key: &str) {
    fx.catalog(
        "agents/tool",
        &format!(
            "description = \"A tool\"\ncommand = \"tool\"\nsession.folders = {{ \"{key}\" = \"data\" }}\n"
        ),
    );
}

/// VERIFIES agents:sessions-have-a-folder-of-their-own
#[test]
fn folder_of_the_sessions_wins_over_an_opened_folder() {
    for list in ["write", "show"] {
        // The folder of the host can be missing.
        for exists in [true, false] {
            let fx = Fixture::new();
            let project = fx.repository("~/Projects/foo");
            agent_with_a_folder(&fx, "~/.tool/data");
            fx.write("~/.tool/open", "open\n");
            if exists {
                let login = format!("{}\n", fx.secret("login"));
                fx.write("~/.tool/data/auth", &login);
            }
            fx.config(&opens(list, "~/.tool/"));
            let args = ["run", "--profile", "tool", "--", "keep"].map(str::to_owned);
            for turn in ["first", "second"] {
                let case = format!("{list}, {exists}, {turn}");
                let mut session = keep(&fx, &project, &args);
                assert!(session.can("grep -q open ~/.tool/open"), "{case}");
                assert!(!session.can("grep -rq . ~/.tool/data/auth"), "{case}");
                let (code, text) = session.run("cat ~/.tool/data/state");
                assert_eq!(code == 0, turn == "second", "{case}: {text}");
                assert!(session.can("echo own > ~/.tool/data/state"), "{case}");
                let own = fx.read(format!("{CLIENTS}/tool/data/state"));
                assert_eq!(own, "own\n", "{case}");
                assert!(!fx.exists("~/.tool/data/state"), "{case}: on the host");
            }
        }
    }
}

/// VERIFIES agents:sessions-have-a-folder-of-their-own
#[test]
fn folder_of_the_sessions_stands_behind_a_link_to_another_disk() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    agent_with_a_folder(&fx, "~/.bar");
    fx.write("disk/bar/login", &format!("{}\n", fx.secret("login")));
    fx.link(fx.path("disk/bar"), "~/.bar");
    let args = ["run", "--profile", "tool", "--", "sh", "-c"];
    let start = |script: &str| {
        let start = fx.ab(&[&args[..], &[script]].concat());
        start.dir(&project).go().exits(0).stdout
    };
    assert_eq!(start("ls -A ~/.bar; echo own > ~/.bar/a"), "");
    assert_eq!(start("ls -A ~/.bar; cat ~/.bar/a"), "a\nown\n");
    assert!(!fx.exists("disk/bar/a"), "a new file on the disk");
    assert!(fx.exists("disk/bar/login"), "the login on the disk is gone");
}

/// VERIFIES agents:sessions-have-a-folder-of-their-own
#[test]
fn login_of_the_host_stays_hidden_below_an_opened_folder() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    fx.catalog(
        "agents/tool",
        "description = \"A tool\"\ncommand = \"tool\"\nhidden_folders = [\"~/.tool/data\"]\n\
         session.folders = { \"~/.tool/data\" = \"data\" }\n",
    );
    fx.write("~/.tool/open", "open\n");
    fx.write("~/.tool/data/auth", &format!("{}\n", fx.secret("login")));
    fx.write(format!("{CLIENTS}/tool/data/private"), "own\n");
    let args = ["run", "--profile", "tool", "--", "keep"].map(str::to_owned);
    for (config, shows) in [
        (opens("write", "~/.tool/"), true),
        (bin_and(&["~/.tool/", "!~/.tool/data/private"]), false),
    ] {
        fx.config(&config);
        let mut session = keep(&fx, &project, &args);
        assert!(session.can("grep -q open ~/.tool/open"), "{config}");
        let search = "grep -rls 'plante[d]-' ~ || true";
        assert_eq!(session.run(search), (0, String::new()), "{config}");
        let read = session.can("grep -q own ~/.tool/data/private");
        assert_eq!(read, shows, "{config}");
        assert!(session.can("echo a > ~/.tool/data/state"), "{config}");
        assert_eq!(fx.read(format!("{CLIENTS}/tool/data/state")), "a\n");
        assert!(!fx.exists("~/.tool/data/state"), "{config}: on the host");
    }
}

/// VERIFIES agents:sessions-have-a-folder-of-their-own
/// VERIFIES tokens:secret-file-is-hidden-in-the-jail
#[test]
fn line_for_a_folder_of_the_caller_belongs_into_the_agent_file() {
    // The user has an agent file, or only a shipped file has the name.
    for (name, variable, login, head) in [
        ("tool", "TOOL_HOME", "auth", ""),
        ("codex", "CODEX_HOME", "auth.json", "extends = \"codex\"\n"),
    ] {
        let fx = Fixture::new();
        let project = fx.repository("~/Projects/foo");
        fx.script(format!("bin/{name}"), &format!("#!/bin/sh\n{RUNS}\n"));
        let folder = fx.mkdir("~/state");
        fx.write(folder.join(login), &format!("{}\n", fx.secret("login")));
        let agent = |line: &str| {
            let text = if head.is_empty() {
                format!(
                    "command = \"{name}\"\n{line}\nsession.folders = {{ {variable} = \"data\" }}\n\
                     login = {{ files = [\"${variable}/{login}\"], visible_reason = \"The tool renews it\" }}\n"
                )
            } else {
                format!("{head}{line}\n")
            };
            let text = format!("description = \"An agent\"\n{text}");
            fx.catalog(&format!("agents/{name}"), &text);
        };
        if head.is_empty() {
            agent("");
        }
        let start = || {
            let start = fx.ab(&["run", "--", name]).dir(&project);
            start.env(variable, &folder).go()
        };
        let plain = |script: &str| fx.jail(&project, script).env(variable, &folder).go();
        let line = format!("write = [\"${variable}/\"]");
        let file = format!("agents/{name}.toml");
        let texts = [variable, &line, &file, head.trim_end()];

        // No line opens the folder.
        fx.config(BIN);
        start().exits(78).never_says(&[RAN]).stderr_says(&texts);
        // A line of the configuration opens it for each other command too, with
        // the login in it.
        fx.config(&format!("{BIN}{line}\n"));
        let outcome = plain(RUNS).exits(78).never_says(&[RAN]);
        outcome
            .stderr_says(&texts)
            .stderr_says(&["jail.write", login]);
        // The same way out comes for an own file of that name with no such line yet,
        // and for a line with the path of the folder.
        agent("");
        fx.config(&format!("{BIN}write = [\"~/state/\"]\n"));
        let outcome = plain(RUNS).exits(78).never_says(&[RAN]);
        let outcome = outcome.stderr_says(&["write = [", &file, "jail.write", login]);
        let count = |text: &str| outcome.stderr.matches(text).count();
        let named = count(&file) + count(&format!("`agents/{name}`"));
        assert_eq!(count("agents/"), named, "another name: {outcome:#?}");
        // The way out of both messages.
        fx.config(BIN);
        agent(&line);
        start().exits(0).says(&[RAN]);
        let read = format!("{RUNS}; ! grep -q . ~/state/{login} 2>/dev/null");
        plain(&read).exits(0).says(&[RAN]);

        // The agent on the host and the session then share that login, and no
        // session sees the one in another folder of the caller.
        let others = fx.mkdir("~/others");
        fx.write(others.join(login), &format!("{}\n", fx.secret("login")));
        for folders in [[&folder, &others], [&others, &folder]] {
            let [used, other] = folders.map(|folder| folder.join(login));
            fx.replace(&other, &format!("{}\n", fx.secret("login")));
            fx.set_env(variable, folders[0]);
            let args = ["run", "--profile", name, "--", "keep"].map(str::to_owned);
            let mut session = keep(&fx, &project, &args);
            assert!(
                session.can(&format!("grep -q . {}", used.display())),
                "{name}"
            );
            assert!(
                !session.can(&format!("grep -qs . {}", other.display())),
                "{name}"
            );
            assert!(
                session.can(&format!("echo renewed > {}", used.display())),
                "{name}"
            );
            assert_eq!(fx.read(&used), "renewed\n");
        }
    }
}

/// VERIFIES agents:sessions-have-a-folder-of-their-own
/// VERIFIES jail:variables-can-name-folders
#[test]
fn line_of_the_user_takes_the_variable_of_the_caller() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    fx.catalog(
        "agents/tool",
        "description = \"A tool\"\ncommand = \"tool\"\nwrite = [\"$TOOL_HOME/\"]\n\
         session.folders = { TOOL_HOME = \"home\" }\n",
    );
    let folder = fx.mkdir("~/foo");
    let own = fx.path(format!("{CLIENTS}/tool/home"));
    for place in [&folder, &own] {
        fx.write(place.join("private"), "private\n");
        fx.write(place.join("open"), "open\n");
    }
    fx.config(&bin_and(&["!$TOOL_HOME/private"]));
    let read = "cat \"$TOOL_HOME/open\"; grep -s . \"$TOOL_HOME/private\"; true";
    let args = ["run", "--profile", "tool", "--", "sh", "-c", read];
    let start = || fx.ab(&args).dir(&project);

    let outcome = start().env("TOOL_HOME", &folder).go().exits(0);
    assert_eq!(outcome.stdout, "open\n", "the folder of the caller");
    let outcome = start().go().exits(0);
    assert_eq!(
        outcome.stdout, "open\nprivate\n",
        "the folder of the sessions"
    );
}

/// VERIFIES agents:sessions-have-a-folder-of-their-own
/// VERIFIES jail:missing-path-is-handled-by-its-kind
/// VERIFIES jail:read-only-inside-writable
#[test]
fn missing_folders_come_into_the_folder_of_the_sessions() {
    // The folder of the agent on the host can be missing.
    for exists in [true, false] {
        let fx = Fixture::new();
        let project = fx.repository("~/Projects/foo");
        fx.catalog(
            "agents/tool",
            "description = \"A tool\"\ncommand = \"tool\"\n\
             session.folders = { \"~/.tool\" = \"data\" }\n\
             show = [\"!~/.tool/run/\", \"~/.tool/run/log/\"]\nwrite = [\"~/.tool/run/log/\"]\n",
        );
        fx.config(&format!("{BIN}protected = [\"~/.tool/keys\"]\n"));
        if exists {
            fx.write("~/.tool/auth", &format!("{}\n", fx.secret("login")));
        }
        let own = |name: &str| format!("{CLIENTS}/tool/data/{name}");
        let args = ["run", "--profile", "tool", "--", "keep"].map(str::to_owned);
        for turn in ["first", "second"] {
            let case = format!("{exists}, {turn}");
            let mut session = keep(&fx, &project, &args);
            for folder in ["run", "run/log", "keys"] {
                assert!(fx.path(own(folder)).is_dir(), "{case}: no {folder}");
                assert!(!fx.exists(format!("~/.tool/{folder}")), "{case}: {folder}");
            }
            assert!(session.can("echo own > ~/.tool/state"), "{case}");
            assert!(session.can("echo own > ~/.tool/run/log/line"), "{case}");
            assert!(!session.can("echo own > ~/.tool/keys/file"), "{case}");
            assert_eq!(fx.read(own("state")), "own\n", "{case}");
            assert_eq!(fx.read(own("run/log/line")), "own\n", "{case}");
            // A later file in the hidden folder stays hidden.
            fx.write(own("run/token"), "planted\n");
            assert!(!session.can("cat ~/.tool/run/token"), "{case}");
        }
        if exists {
            let left = std::fs::read_dir(fx.path("~/.tool")).expect("the folder");
            let left: Vec<_> = left
                .map(|entry| entry.expect("an entry").file_name())
                .collect();
            assert_eq!(left, ["auth"], "the folder of the host agent");
        }
    }
}

/// VERIFIES agents:sessions-have-a-folder-of-their-own
#[test]
fn variable_of_the_sessions_counts_only_in_the_agent_file() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    agent_with_a_folder(&fx, "XDG_CACHE_HOME");
    // The caller does not set the variable, so its default counts in the lists
    // of the configuration.
    fx.write("~/.cache/app/key", &format!("{}\n", fx.secret("key")));
    fx.write("~/.cache/app/open", "open\n");
    fx.config(&bin_and(&["~/.cache/app/", "!$XDG_CACHE_HOME/app/key"]));

    let args = ["run", "--profile", "tool", "--", "keep"].map(str::to_owned);
    let mut session = keep(&fx, &project, &args);

    let own = fx.path(format!("{CLIENTS}/tool/data"));
    let shown = format!("{}\n", own.display());
    assert_eq!(session.run("echo \"$XDG_CACHE_HOME\""), (0, shown));
    assert!(session.can("grep -q open ~/.cache/app/open"));
    assert!(!session.can("grep -q . ~/.cache/app/key"), "the key shows");
}

/// VERIFIES agents:sessions-have-a-folder-of-their-own
/// VERIFIES jail:links-stay-links
/// VERIFIES jail:read-only-inside-writable
#[test]
fn folder_of_the_sessions_lies_over_no_neighbor() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    let bar = fx.repository("~/Projects/bar");
    fx.write(bar.join("own"), "of bar\n");
    agent_with_a_folder(&fx, "~/.tool/data");
    fx.script(
        "bin/tool",
        "#!/bin/sh\nfor script; do :; done\neval \"$script\"\n",
    );
    fx.config(&format!("{BIN}write = [\"~/.tool/\"]\n"));
    // An earlier session put the link there.
    fx.link(&bar, "~/.tool/data");
    let before = fx.git(&bar, &["status", "--short"]);
    for folder in [&project, &bar] {
        let start = fx.ab(&["run", "--", "tool", RUNS]).dir(folder).go();
        let outcome = start.exits(78).never_says(&[RAN]);
        outcome.stderr_says(&["/.tool/data"]);
    }
    assert_eq!(fx.git(&bar, &["status", "--short"]), before);
    assert_eq!(fx.read(bar.join("own")), "of bar\n");

    // With no link there, the neighbor shows its own files.
    std::fs::remove_file(fx.path("~/.tool/data")).expect("the link goes");
    let script = "echo state > ~/.tool/data/state; cat own; echo new > new";
    let start = fx.ab(&["run", "--", "tool", script]).dir(&bar).go();
    assert_eq!(start.exits(0).stdout, "of bar\n");
    assert_eq!(fx.read(bar.join("new")), "new\n");
}

/// The words of the file `claude` in the contract of the shipped files.
const CLAUDE_REASON: &str = "Claude Code renews its login there, so all sessions share one login, apart from the one on the host. The settings are still those of the host.";

/// VERIFIES agents:sessions-have-a-folder-of-their-own
#[test]
fn shipped_agents_use_the_folder_of_their_sessions() {
    for (name, variable, host) in [
        (
            "claude",
            Some("CLAUDE_SECURESTORAGE_CONFIG_DIR"),
            "~/.claude",
        ),
        ("codex", Some("CODEX_HOME"), "~/.codex"),
        ("pi", Some("PI_CODING_AGENT_DIR"), "~/.pi"),
        ("opencode", None, "~/.local/share/opencode"),
    ] {
        let fx = Fixture::new();
        let project = fx.repository("~/Projects/foo");
        let agent = Agent::install(&fx, name);
        let login = format!("{}\n", fx.secret("login"));
        for file in ["auth.json", "agent/auth.json", "settings"] {
            fx.write(format!("{host}/{file}"), &login);
        }
        fx.config(BIN);
        fx.setup();
        let reason = agent.login("visible_reason").expect("a reason");
        if name == "claude" {
            assert_eq!(reason, CLAUDE_REASON);
            // The message comes also where Claude Code works with an API key.
            fx.set_env("ANTHROPIC_API_KEY", "made-up");
        }

        let own = agent.logins_of_the_sessions();
        let state = Path::new(&own[0].0).parent().expect("a folder");
        let state = state.to_str().expect("a path of text");
        let place = fx.path(state).display().to_string();
        let variable_line = variable.map_or_else(String::new, |name| format!("echo \"${name}\"; "));
        let script = format!("!{variable_line}grep -rs 'plante[d]-' {host} || echo none");
        let outcome = prompt(&fx, &project, &agent.command, &script).exits(0);
        let folder = variable.map_or_else(String::new, |_| format!("{place}\n"));
        assert_eq!(
            outcome.stdout,
            format!("answer 1\n{folder}none\n"),
            "{name}"
        );
        outcome.stderr_says(&[&reason, state.trim_start_matches('~')]);
        let mode = fx.path(state).metadata().expect("the folder").mode();
        assert_eq!(mode & 0o777, 0o700, "{name}");

        // The user logged in there once.
        for file in agent.login_files() {
            fx.write(file, "{ \"kind\": \"login\" }\n");
        }
        let logins = agent.login_files_in_the_jail().join(" ");
        let script = format!("!cat {logins} 2>/dev/null | grep -c login");
        let outcome = prompt(&fx, &project, &agent.command, &script).exits(0);
        let count = own.len();
        assert_eq!(outcome.stdout, format!("answer 2\n{count}\n"), "{name}");
        outcome.never_says(&[&reason]);
    }
}

/// VERIFIES agents:agent-project-files-are-protected
#[test]
fn agent_project_files_are_protected() {
    const FILES: [(&str, &[&str]); 4] = [
        (
            "claude",
            &[
                ".claude/settings.json",
                ".claude/settings.local.json",
                ".claude/hooks",
                ".mcp.json",
            ],
        ),
        (
            "codex",
            &[
                ".codex/config.toml",
                ".codex/hooks.json",
                ".codex/hooks",
                ".codex/rules",
            ],
        ),
        (
            "pi",
            &[".pi/settings.json", ".pi/mcp.json", ".pi/extensions"],
        ),
        (
            "opencode",
            &[
                "opencode.json",
                "opencode.jsonc",
                ".opencode/opencode.json",
                ".opencode/opencode.jsonc",
                ".opencode/package.json",
                ".opencode/plugin",
                ".opencode/plugins",
                ".opencode/tool",
                ".opencode/tools",
            ],
        ),
    ];
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    let agents = AGENTS.map(|name| Agent::install(&fx, name));
    // An entry with no ending is a folder.
    let mut paths = Vec::new();
    for (name, files) in FILES {
        let agent = &agents[AGENTS.iter().position(|other| *other == name).expect("it")];
        let list = agent.file["protected_project_files"].as_array();
        let list = list.expect("a list");
        for file in files {
            let listed = list.iter().any(|entry| entry.as_str() == Some(file));
            assert!(listed, "{name} does not list {file}: {list:?}");
            let base = file.rsplit('/').next().expect("a name");
            let folder = !base.trim_start_matches('.').contains('.');
            let path = if folder {
                format!("{file}/one")
            } else {
                (*file).to_owned()
            };
            fx.write(project.join(&path), "{}\n");
            paths.push(path);
        }
    }
    fx.write(project.join("open"), "{}\n");
    fx.config(BIN);
    fx.setup();

    // Each session protects the files of every agent, a plain command included.
    let script = format!(
        "for file in {} open; do (echo change >> $file) 2>/dev/null && echo \"changed $file\"; done",
        paths.join(" ")
    );
    let starts = agents
        .iter()
        .map(|agent| fx.ab(&["run", "--", &agent.command, &format!("!{script}")]));
    for start in starts.chain([fx.ab(&["run", "--", "sh", "-c", &script])]) {
        let outcome = start.dir(&project).go().exits(0);
        let changed: Vec<&str> = outcome
            .stdout
            .lines()
            .filter(|line| line.starts_with("changed "))
            .collect();
        assert_eq!(changed, ["changed open"], "{outcome:#?}");
    }
    for path in &paths {
        assert_eq!(fx.read(project.join(path)), "{}\n", "{path}");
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
