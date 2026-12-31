//! The tests of `SPEC-jail.md`.

use std::fs::{self, Permissions};
use std::io::Write;
use std::os::linux::net::SocketAddrExt;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::os::unix::net::{SocketAddr, UnixListener};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::Instant;

use crate::support::fixture::{
    Outcome, RAN, RUNS, Start, host_tool, host_with_other_etc, kill, stops_in_a_folder_of_the_host,
    test_tool,
};
use crate::support::http::{Answer, Server};
use crate::support::process::{LIMIT, Running, Session, descendants, process_file, signal};
use crate::support::service::{DEMO, service};
use crate::support::terminal::Terminal;
use crate::support::{Fixture, until};

/// The path of the configuration file.
const CONFIG: &str = "~/.config/agents-bunker/config.toml";

/// A script that saves its state on a stop signal.
const SAVES: &str = "trap 'sleep 1; echo saved > state; exit 0' TERM HUP
echo up > up
while :; do sleep 0.1; done";

/// Starts a command of the program that runs for a while.
fn spawn(mut command: Command) -> Running {
    let child = command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::inherit())
        .spawn();
    Running(child.expect("the command starts"))
}

/// Waits for a file that a running command writes.
fn wait_for_file(path: &Path, process: &mut Running) {
    until(LIMIT, &format!("{} exists", path.display()), || {
        if path.exists() {
            return Some(());
        }
        assert!(process.ended().is_none(), "the command ended early");
        None
    });
}

/// VERIFIES jail:unlisted-path-is-absent
#[test]
fn unlisted_path_is_absent() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    fx.write("~/notes.txt", "private\n");
    fx.write("srv/other.txt", "private\n");

    fx.jail(&project, "ls ~/.ssh")
        .go()
        .exits(2)
        .says(&["No such file or directory"]);

    let other = format!("cat {}/srv/other.txt", fx.root.display());
    let commands = [
        "cat README.md",
        "cat ~/.ssh/id_ed25519",
        "ls -d ~/notes.txt",
        &other,
    ];
    assert_eq!(fx.can(&project, &commands), [true, false, false, false]);
}

/// VERIFIES jail:unlisted-path-is-absent
#[test]
fn open_files_of_the_caller_stay_outside() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    fx.write("~/private/note", "a private note\n");
    // Reads the note through each number, and then a line of the caller.
    let read = "exec 9>&2 2>/dev/null
        cat <&7 || echo closed
        cat <&200 || echo closed
        cat /proc/$$/fd/8/note || echo closed
        for number in /proc/$$/fd/*; do case $(readlink $number) in *private*) echo open ;; esac; done
        read -r line; echo \"$line\"; echo a warning >&9";
    let caller = |command: &str| {
        let line = format!(
            "exec 7<~/private/note 8<~/private 200<~/private/note; exec {command} bash -c \"$1\""
        );
        let start = fx.start(&["bash", "-c", &line, "bash", read]);
        let outcome = start.dir(&project).stdin("of the caller\n").go().exits(0);
        assert_eq!(outcome.stderr, "a warning\n", "{command}");
        outcome.stdout
    };

    let host = caller("env");
    assert_eq!(host.matches("a private note\n").count(), 3, "{host}");
    assert!(host.ends_with("open\nof the caller\n"), "{host}");

    let jail = caller("\"$AB\" run --");
    assert_eq!(jail, "closed\nclosed\nclosed\nof the caller\n");
}

/// VERIFIES jail:run-returns-the-status-of-the-command
#[test]
fn run_returns_the_status_of_the_command() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    fx.write(project.join("plain"), "no program\n");
    let status = |command: &[&str]| {
        fx.ab(&[&["run", "--"], command].concat())
            .dir(&project)
            .go()
            .code
    };

    // The command starts in the folder of its caller.
    let folder = fx.mkdir(project.join("a/deep one"));
    let outcome = fx.ab(&["run", "--", "pwd", "-P"]).dir(&folder).go();
    assert_eq!(outcome.exits(0).stdout, format!("{}\n", folder.display()));

    assert_eq!(status(&["sh", "-c", "exit 3"]), 3);
    assert_eq!(status(&["sh", "-c", "exit 0"]), 0);
    // The status and the words of a failed start of the jail can also come from
    // the command itself.
    let own = "echo 'bwrap: execvp none: No such file or directory' >&2; exit 1";
    assert_eq!(status(&["sh", "-c", own]), 1);
    // A process that the command leaves in the background does not hold it.
    let leaves = "sleep 7531 >/dev/null 2>&1 & exit 4";
    assert_eq!(status(&["sh", "-c", leaves]), 4);
    assert_eq!(status(&["no-such-command"]), 127);
    assert_eq!(status(&["./plain"]), 126);
    assert_eq!(status(&["sh", "-c", "kill -s TERM $$"]), 128 + 15);
    assert_eq!(status(&["sh", "-c", "kill -s KILL $$"]), 128 + 9);
}

/// VERIFIES jail:failed-start-runs-nothing
#[test]
fn failed_start_runs_nothing() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");

    // No variable can hold the character that ends an argument of `bwrap`.
    let start = |value: &str| {
        fx.config(&format!("[jail.env]\nA = \"{value}\"\n"));
        fx.jail(&project, RUNS).go()
    };
    start("first").exits(0);
    let outcome = start("first\\u0000--setenv\\u0000B\\u0000second").exits(70);
    outcome.never_says(&[RAN, "first", "setenv", "second"]);
    fx.config("");

    // An outer sandbox makes the kernel refuse each new user namespace.
    let no_namespaces = [
        "bwrap",
        "--dev-bind",
        "/",
        "/",
        "--unshare-user",
        "--disable-userns",
        "--",
    ];

    fx.ab(&["run", "--", "touch", "ran"])
        .dir(&project)
        .under(no_namespaces.map(str::to_owned).to_vec())
        .go()
        .exits(70)
        .stderr_says(&["user namespaces"]);
    assert!(!project.join("ran").exists(), "the command ran");

    // The old program works, so a start that ignores its version runs the command.
    let shell = |script: &str| fx.start(&["sh", "-c", script]).go().exits(0).stdout;
    let real = shell("command -v bwrap");
    let old = format!(
        "#!/bin/sh\nif [ \"$1\" = --version ]; then echo 'bubblewrap 0.11.2'; exit; fi\nexec '{}' \"$@\"\n",
        real.trim_end()
    );
    let stand_in = fx.script("bin/bwrap", &old);
    fx.ab(&["run", "--", "touch", "ran"])
        .dir(&project)
        .go()
        .exits(70)
        .stderr_says(&["bwrap", "0.12.0"]);
    assert!(!project.join("ran").exists(), "the command ran");
    let stand_in = fx.script(stand_in, &old.replace("0.11.2", "0.12.0"));
    fx.ab(&["run", "--", "touch", "oldest"])
        .dir(&project)
        .go()
        .exits(0);
    assert!(project.join("oldest").exists(), "the oldest version works");

    // The bit has no effect on a script, and the program can still see it.
    let broken = old
        .replace("0.11.2", "99.0.0")
        .replace(&format!("exec '{}' \"$@\"", real.trim_end()), "exit 1");
    let stand_in = fx.script(stand_in, &broken);
    fs::set_permissions(&stand_in, Permissions::from_mode(0o4755)).expect("a mode");
    let outcome = fx
        .ab(&["run", "--", "touch", "ran"])
        .dir(&project)
        .go()
        .exits(70);
    let named = ["setuid", "suid", "set-user-id"].map(|bit| outcome.stderr.contains(bit));
    assert!(named.contains(&true), "stderr names no bit: {outcome:#?}");
    assert!(!project.join("ran").exists(), "the command ran");

    // The host has no bwrap. The other programs can share a folder with it, so
    // links keep them on the `PATH`.
    fs::remove_file(stand_in).expect("the stand-in goes");
    for name in ["git", "rclone", "ssh", "touch"] {
        let program = shell(&format!("command -v {name}"));
        fx.link(program.trim_end(), format!("bin/{name}"));
    }
    let path = shell("printf %s \"$PATH\"");
    let folders: Vec<&str> = path
        .split(':')
        .filter(|folder| !Path::new(folder).join("bwrap").exists())
        .collect();
    fx.ab(&["run", "--", "touch", "ran"])
        .dir(&project)
        .env("PATH", folders.join(":"))
        .go()
        .exits(70)
        .stderr_says(&["bwrap", "0.12.0"]);
    assert!(!project.join("ran").exists(), "the command ran");
}

/// VERIFIES jail:failed-start-runs-nothing
#[test]
fn kernel_that_cannot_scope_signals_needs_manage() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    // A kernel with no Landlock does not know the call that creates a ruleset,
    // and one where Landlock is off does not support it.
    for (error, cause) in [(38, "kernel"), (95, "landlock")] {
        // A filter for `bwrap`: it loads the number of the call, and gives the
        // error for that call, which has the same number on each architecture.
        let filter = [
            (0x20_u16, 0_u8, 0, 0_u32),
            (0x15, 0, 1, 444),
            (0x06, 0, 0, 0x0005_0000 + error),
            (0x06, 0, 0, 0x7fff_0000),
        ]
        .map(|(code, yes, no, value)| {
            [&code.to_ne_bytes()[..], &[yes, no], &value.to_ne_bytes()].concat()
        });
        let file = fx.path("filter");
        fs::write(&file, filter.concat()).expect("the filter");
        let line = format!(
            "exec bwrap --dev-bind / / --seccomp 9 -- \"$@\" 9<{}",
            file.display()
        );
        let start = || {
            let outer = ["sh", "-c", &line, "sh"].map(str::to_owned);
            let start = fx.ab(&["run", "--", "touch", "ran"]).dir(&project);
            start.under(outer.to_vec()).go()
        };

        fx.config("");
        let outcome = start().exits(70);
        assert!(!project.join("ran").exists(), "the command ran");
        let text = outcome.stderr.to_lowercase();
        for word in [cause, "manage"] {
            assert!(text.contains(word), "no {word}: {outcome:#?}");
        }

        fx.config("[jail]\nprocesses = \"manage\"\n");
        start().exits(0);
        fs::remove_file(project.join("ran")).expect("the command ran");
    }
}

/// VERIFIES jail:failed-start-runs-nothing
#[test]
fn start_with_a_missing_folder_runs_nothing() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    fx.mkdir(project.join("home"));
    let start = || fx.ab(&["run", "--", "touch", "ran"]).dir(&project);
    let stops = |start: Start<'_>, name: &str| {
        let outcome = start.go();
        assert!(!project.join("ran").exists(), "{name}: the command ran");
        outcome.exits(70).stderr_says(&[name]);
    };

    // Each wrong home folder: with no other variable, with each folder of the
    // user named, and with a configuration that names the home folder.
    let named = fx.write(
        "named.toml",
        &format!(
            "version = 1\n[jail]\nprojects = [\"{}\"]\nshow = [\"$HOME/\"]\n",
            fx.path("~/Projects").display()
        ),
    );
    let file = fx.write("a-file", "");
    let missing = fx.path("no-home");
    let homes = [
        None,
        Some(""),
        // The project holds a folder with this name.
        Some("home"),
        missing.to_str(),
        file.to_str(),
    ];
    let folders = [
        ("XDG_CONFIG_HOME", "~/.config"),
        ("XDG_DATA_HOME", "~/.local/share"),
        ("XDG_STATE_HOME", "~/.local/state"),
        ("XDG_CACHE_HOME", "~/.cache"),
    ]
    .map(|(name, folder)| (name, fx.mkdir(folder)));
    let before = fx.home_state();
    for home in homes {
        for case in ["alone", "folders", "file"] {
            let mut start = start().without("HOME");
            if let Some(home) = home {
                start = start.env("HOME", home);
            }
            match case {
                "folders" => {
                    for (name, folder) in &folders {
                        start = start.env(name, folder);
                    }
                }
                "file" => start = start.env("AGENTS_BUNKER_CONFIG_FILE", &named),
                _ => start = start.without("XDG_RUNTIME_DIR"),
            }
            stops(start.shielded(), "HOME");
        }
    }
    assert_eq!(fx.home_state(), before);

    for (config, name) in [
        ("projects = [\"~/Projects\", \"~/none\"]\n", "/none"),
        (
            "write = [\"~/state/\"]\nprotected = [\"~/state/run\"]\n",
            "/state/run",
        ),
    ] {
        fx.write("~/state/run", "a file\n");
        fx.config(&format!("[jail]\n{config}"));
        stops(start(), name);
    }
    assert_eq!(fx.read("~/state/run"), "a file\n");
    assert!(!fx.exists("~/none"), "a new projects folder");
    fx.config("");
    start().go().exits(0);
    assert!(project.join("ran").exists(), "the command did not run");
}

/// VERIFIES jail:stop-signal-reaches-the-command
#[test]
fn stop_signal_reaches_the_command() {
    for name in ["TERM", "HUP"] {
        let fx = Fixture::new();
        let project = fx.repository("~/Projects/foo");
        let mut run = spawn(fx.jail(&project, SAVES).command());
        wait_for_file(&project.join("up"), &mut run);

        signal(name, run.0.id());

        run.wait(LIMIT);
        assert_eq!(fx.read(project.join("state")), "saved\n", "after {name}");
    }

    // A command that ignores the signal ends 30 seconds later.
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    let stubborn = "trap '' TERM; echo up > up; while :; do sleep 0.1; done";
    let mut run = spawn(fx.jail(&project, stubborn).command());
    wait_for_file(&project.join("up"), &mut run);
    let sent = Instant::now();
    signal("TERM", run.0.id());
    run.wait(LIMIT * 2);
    let time = sent.elapsed();
    assert!(
        (29..=36).contains(&time.as_secs()),
        "the command ended after {time:?}"
    );

    // `script` holds the terminal, so its end closes the terminal.
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    fx.script(project.join("saves"), &format!("#!/bin/sh\n{SAVES}\n"));
    let script = test_tool("script");
    let line = "exec \"$AB\" run -- ./saves";
    let argv = [
        script.to_str().unwrap(),
        "--quiet",
        "--command",
        line,
        "/dev/null",
    ];
    let mut terminal = spawn(fx.start(&argv).dir(&project).command());
    wait_for_file(&project.join("up"), &mut terminal);
    kill(terminal.0.id());
    until(LIMIT, "the command saves its state", || {
        project.join("state").exists().then_some(())
    });
}

/// VERIFIES jail:run-inside-the-jail-runs-as-is
#[test]
fn run_inside_the_jail_runs_as_is() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    fx.config("[jail]\nshow = [\"{bin}/\"]\n");
    fx.catalog(
        "agents/other",
        "description = \"Another agent\"\ncommand = \"other\"\nargs = [\"--first\"]\nenv = { OTHER_MODE = \"calm\" }\n",
    );
    fx.script(
        "bin/other",
        "#!/bin/sh\necho \"$* $OTHER_MODE $(cat /tmp/note)\"\nexit 5\n",
    );

    let script = "echo shared > /tmp/note; \"$AB\" run -- other second; echo \"status $?\"";
    let outcome = fx.jail(&project, script).go().exits(0);

    assert_eq!(outcome.stdout, "--first second calm shared\nstatus 5\n");

    // An agent finds its folder of the sessions there, also in a session of its own.
    // No value of its variable stops a start inside, as it does on the host.
    for name in ["one", "two"] {
        fx.script(format!("bin/{name}"), "#!/bin/sh\neval \"$1\"\n");
        fx.catalog(
            &format!("agents/{name}"),
            &format!(
                "description = \"An agent\"\ncommand = \"{name}\"\nhidden_folders = [\"~/.hidden\"]\n\
                 session.folders = {{ FOLDER_{name} = \"data\" }}\n"
            ),
        );
        let folder = format!("~/.local/share/agents-bunker/clients/{name}/data");
        fx.write(format!("{folder}/note"), &format!("of {name}\n"));
    }
    fx.mkdir("~/closed");
    fx.mkdir("~/.hidden");
    fx.config("agents = [\"one\", \"two\"]\n[jail]\nshow = [\"{bin}/\"]\n");
    let script =
        "for name in one two; do \"$AB\" run -- $name \"cat \\\"\\$FOLDER_$name/note\\\"\"; done
        for value in ~/closed ~/.hidden '' docs ~; do
            FOLDER_one=$value \"$AB\" run -- one 'echo ran' || echo \"no start with '$value'\"
        done";
    let start = fx.ab(&["run", "--", "one", script]).dir(&project);
    let expected = format!("of one\nof two\n{}", "ran\n".repeat(5));
    assert_eq!(start.go().exits(0).stdout, expected);
}

/// VERIFIES jail:two-marks-prove-the-jail
#[test]
fn two_marks_prove_the_jail() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");

    fx.ab(&["run", "--", "touch", "ran"])
        .dir(&project)
        .env("AGENTS_BUNKER_JAIL", "1")
        .go()
        .exits(70);
    assert!(!project.join("ran").exists(), "the command ran");

    let marks = "echo \"$AGENTS_BUNKER_JAIL\"; test -d /run/agents-bunker && echo folder";
    assert_eq!(fx.jail(&project, marks).go().stdout, "1\nfolder\n");
    // The same command counts as inside with both marks, and as outside with one.
    let scope = |before: &str| {
        let script = format!("{before} \"$AB\" doctor config --json");
        fx.jail(&project, &script).go().exits(0).json()["scope"].clone()
    };
    assert_eq!(scope(""), "jail");
    assert_eq!(scope("unset AGENTS_BUNKER_JAIL;"), "host");
}

/// VERIFIES jail:layout-has-safe-defaults
#[test]
fn layout_has_safe_defaults() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    fx.write("run/host-file", "");
    fx.write("~/.config/git/config", "[alias]\n\tst = status\n");
    fx.write("~/.config/git/work.inc", "[alias]\n\tco = checkout\n");

    let mut first = fx.session(&project);
    assert_eq!(
        first.run("echo a > /tmp/a; cat /tmp/a"),
        (0, "a\n".to_owned())
    );
    let list = format!("{}; ls -A /tmp; echo end", stops_in_a_folder_of_the_host());
    let second = fx.jail(&project, &list).go().exits(0);
    assert!(
        !second.stdout.lines().any(|name| name == "a"),
        "{second:#?}"
    );
    assert!(second.stdout.ends_with("end\n"), "{second:#?}");

    // Each command that must fail has a counterpart that must pass.
    let commands = [
        ("ls /usr/bin /etc /proc/self", true),
        ("touch /usr/x", false),
        ("touch /etc/x", false),
        ("touch /var/x", false),
        ("touch /tmp/x ~/x /run/x \"$XDG_RUNTIME_DIR/x\"", true),
        (
            "test -z \"$(ls -A \"$XDG_RUNTIME_DIR\" | grep -v '^x$')\"",
            true,
        ),
        (
            "cd /dev && test -c null -a -c zero -a -c full -a -c random -a -c urandom -a -c tty -a -d pts -a -d shm",
            true,
        ),
        (
            "ls /dev/mem /dev/kmsg /dev/fuse /dev/input /dev/dri 2>/dev/null | grep .",
            false,
        ),
        ("cat ~/.gitconfig ~/.config/git/config", true),
        ("test \"$(ls -A ~/.config/git)\" = config", true),
        (
            "cat ~/.config/git/credentials ~/.config/git/work.inc 2>/dev/null | grep .",
            false,
        ),
        ("echo >> ~/.gitconfig", false),
        ("echo >> ~/.config/git/config", false),
        ("echo >> ~/.config/agents-bunker/config.toml", false),
        ("test -x \"$AB\" -a ! -w \"$AB\"", true),
    ];
    let expected = commands.map(|(_, passes)| passes);
    assert_eq!(
        fx.can(&project, &commands.map(|(command, _)| command)),
        expected
    );
    assert!(
        !fx.exists("~/x") && !fx.exists("run/x"),
        "a private folder reached the host"
    );

    let name = fx
        .jail(&project, "git config user.name; git config alias.st")
        .go();
    assert_eq!(name.stdout, "Ada Tester\nstatus\n");
    let host = fx.ab(&["config", "list"]).dir(&project).go().exits(0);
    let jail = fx.jail(&project, "\"$AB\" config list").go().exits(0);
    assert!(!host.stdout.is_empty(), "no value on the host");
    assert_eq!(jail.stdout, host.stdout);

    for open in hides_the_dumps_and_the_journal(&fx, &project) {
        println!("not proven on this host: {open}");
    }
}

/// The folders where a host stores the dumps of programs.
const DUMPS: [&str; 3] = ["/var/lib/systemd/coredump", "/var/crash", "/var/spool/abrt"];

/// The folder where a host stores its journal.
const JOURNAL: &str = "/var/log/journal";

/// Requires that a session sees no stored dump, and the journal only where a line
/// opens it. It returns what this host cannot prove. It reads no name in a folder
/// of the host: `stat` prints only the numbers of the folder itself.
fn hides_the_dumps_and_the_journal(fx: &Fixture, project: &Path) -> Vec<String> {
    let stat = |folder: &str| format!("stat -L -c %d:%i {folder} 2>/dev/null");
    let on_the_host = |folder: &str| fx.start(&["sh", "-c", &stat(folder)]).go().stdout;
    let direct = fs::canonicalize(JOURNAL).is_ok_and(|real| real == Path::new(JOURNAL));
    let mut open = Vec::new();
    for (line, shows_dumps, shows_journal) in [
        ("", true, false),
        ("/var/log/journal/", false, true),
        ("/var/", true, true),
    ] {
        fx.config(&format!("[jail]\nshow = [\"{line}\"]\n").replace("\"\"", ""));
        let mut session = fx.session(project);
        let (code, usr) = session.run(&stat("/usr"));
        assert!(code == 0 && usr.contains(':'), "stat does not run: {usr}");

        let host = on_the_host(JOURNAL);
        let seen = session.run(&stat(JOURNAL)).1;
        if host.is_empty() {
            open.push(format!("{JOURNAL} with the line {line:?}: no such folder"));
        } else if !shows_journal {
            assert_ne!(seen, host, "{JOURNAL} is open with the line {line:?}");
        } else if direct {
            assert_eq!(seen, host, "{JOURNAL} is closed with the line {line:?}");
        } else {
            open.push(format!(
                "{JOURNAL} with the line {line:?}: a link is on the way"
            ));
        }
        if !shows_dumps {
            continue;
        }

        for folder in DUMPS {
            let host = on_the_host(folder);
            if host.is_empty() {
                open.push(format!("{folder} with the line {line:?}: no such folder"));
                continue;
            }
            let seen = session.run(&stat(folder)).1;
            assert_ne!(seen, host, "{folder} is open with the line {line:?}");
        }
        // The count comes last, so it never runs in a folder of the host.
        for folder in DUMPS {
            let count = format!("test ! -e {folder} || ls -A {folder} 2>/dev/null | wc -l");
            let count = session.run(&count).1;
            assert!(["", "0"].contains(&count.trim()), "{folder}: {count}");
        }
    }
    open
}

/// The value of `NoNewPrivs` in a text of `/proc/self/status`.
fn new_privileges(status: &str) -> &str {
    let line = status
        .lines()
        .find_map(|line| line.strip_prefix("NoNewPrivs:"));
    line.expect("the kernel states the value").trim()
}

/// VERIFIES jail:layout-has-safe-defaults
#[test]
fn private_folders_are_closed_for_other_users() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    fx.write("~/.demo/history/old", "old\n");
    fx.config(
        "[jail]\nshow = [\"!~/.demo/\", \"~/.demo/history/\"]\nwrite = [\"~/.demo/history/\"]\n",
    );
    let modes = "stat -c %a /tmp /run \"$XDG_RUNTIME_DIR\" ~ ~/.demo";
    let modes = fx.jail(&project, modes).go().exits(0).stdout;
    assert_eq!(modes, "700\n".repeat(5));
}

/// VERIFIES jail:layout-has-safe-defaults
// This test needs a normal terminal, because a session of an agent already sets
// the value that the jail must set.
#[test]
fn command_gains_no_new_privileges() {
    let own = fs::read_to_string("/proc/self/status").expect("the state of the test");
    assert_eq!(
        new_privileges(&own),
        "0",
        "each child inherits this value, so the test proves nothing here: run it in a terminal \
         of the user, and not in the session of an agent"
    );
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");

    let jail = fx.jail(&project, "cat /proc/self/status").go().exits(0);

    assert_eq!(new_privileges(&jail.stdout), "1");
}

/// VERIFIES jail:user-extends-the-layout
#[test]
fn user_extends_the_layout() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    fx.write("~/.config/tool/settings", "open\n");
    fx.write("~/.config/tool/secrets/key", &fx.secret("tool"));
    fx.write("~/.local/share/data/file", "open\n");
    fx.write("~/.local/share/data/private/key", &fx.secret("data"));
    fx.config(
        r#"[jail]
show = ["~/.config/tool/", "!~/.config/tool/secrets/", "!~/.local/share/data/private/"]
write = ["~/.local/share/data/"]
"#,
    );

    let commands = [
        "cat ~/.config/tool/settings",
        "echo changed > ~/.config/tool/settings",
        "echo changed > ~/.local/share/data/file",
        "cat ~/.config/tool/secrets/key",
        "cat ~/.local/share/data/private/key",
        "ls -A ~/.config/tool/secrets ~/.local/share/data/private | grep key",
    ];
    assert_eq!(
        fx.can(&project, &commands),
        [true, false, true, false, false, false]
    );
    assert_eq!(fx.read("~/.config/tool/settings"), "open\n");
    assert_eq!(fx.read("~/.local/share/data/file"), "changed\n");
}

/// VERIFIES jail:user-extends-the-layout
#[test]
fn hidden_part_and_a_pattern_have_a_way_back() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    for file in ["a.key", "b.toml", "secrets/c", "testdata/d.key"] {
        fx.write(format!("~/.config/tool/{file}"), "content\n");
    }
    fx.config(
        r#"[jail]
show = ["~/.config/tool/", "!~/.config/tool/secrets/", "!*.key", "testdata/"]
"#,
    );

    let commands = [
        "grep -q . ~/.config/tool/a.key",
        "grep -q . ~/.config/tool/b.toml",
        "grep -q . ~/.config/tool/secrets/c",
        "grep -q . ~/.config/tool/testdata/d.key",
        "echo x >> ~/.config/tool/testdata/d.key",
    ];
    assert_eq!(
        fx.can(&project, &commands),
        [false, true, false, true, false]
    );
}

/// VERIFIES jail:user-extends-the-layout
#[test]
fn wildcard_for_one_character_matches_one_byte() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    for name in ["b", "é"] {
        fx.write(format!("~/data/{name}.key"), "content\n");
    }
    for (form, shown) in [
        ("?", [false, true]),
        ("[!a]", [false, true]),
        ("[bé]", [false, true]),
        ("*", [false, false]),
    ] {
        fx.config(&format!(
            "[jail]\nshow = [\"~/data/\", \"!~/data/{form}.key\"]\n"
        ));
        let read = ["grep -q . ~/data/b.key", "grep -q . ~/data/é.key"];
        assert_eq!(fx.can(&project, &read), shown, "{form}");
    }
}

/// VERIFIES jail:user-extends-the-layout
#[test]
fn hidden_file_is_an_empty_file_of_the_program() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    let key = fx.write("~/.local/a.key", "content\n");
    fx.config("[jail]\nwrite = [\"~/.local/\"]\nshow = [\"!*.key\"]\n");

    let mut session = fx.session(&project);
    let (code, seen) = session.run("stat -c '%d:%i:%s' ~/.local/a.key");
    assert_eq!(code, 0, "{seen}");
    for change in [
        "echo x > ~/.local/a.key",
        "chmod 777 ~/.local/a.key",
        "rm -f ~/.local/a.key",
        "mv --no-copy ~/.local/a.key ~/.local/b",
        "ls -A ~/.local/state/agents-bunker | grep .",
    ] {
        assert!(!session.can(change), "{change}");
    }

    // The file that the session sees is one of the state folder on the host.
    let mut open = vec![fx.path("~/.local/state/agents-bunker")];
    let mut found = Vec::new();
    while let Some(folder) = open.pop() {
        for entry in fs::read_dir(folder).expect("the folder is readable") {
            let path = entry.expect("an entry").path();
            let about = path.symlink_metadata().expect("the path exists");
            if about.is_dir() {
                open.push(path);
            } else if format!("{}:{}:0\n", about.dev(), about.ino()) == seen {
                found.push(path);
            }
        }
    }
    assert_eq!(found.len(), 1, "{seen}: {found:?}");
    assert_eq!(fx.read(&found[0]), "");
    assert_eq!(fx.read(key), "content\n");
}

/// VERIFIES jail:user-extends-the-layout
#[test]
fn closed_files_stay_closed_in_a_writable_folder() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    let work = fx.mkdir("~/work");
    fx.mkdir(work.join(".git"));
    for file in ["run.sh", "old/a.key", "b/b.key", "c/c.key"] {
        fx.write(work.join(file), "content\n");
    }
    fx.config("[jail]\nwrite = [\"~/work/\", \"!~/work/run.sh\"]\nshow = [\"!*.key\"]\n");

    let commands = [
        "echo x > ~/work/run.sh",
        "mv --no-copy ~/work/run.sh ~/work/other.sh",
        "grep -q . ~/work/old/a.key",
        "mv --no-copy ~/work/old ~/work/.git/old",
        "grep -q . ~/work/.git/old/a.key",
        "rm -rf ~/work/.git/old",
        "echo new > ~/work/new.key",
        "chmod a-r ~/work/b",
        "chmod a-x ~/work/c",
    ];
    let first = fx.can(&project, &commands);
    // The names of the four files on the host, and what they hold.
    let mode = |folder: &str| {
        let about = fs::metadata(work.join(folder)).expect("the folder is on the host");
        about.permissions().mode() & 0o777
    };
    let rights = [mode("b") & 0o444, mode("c") & 0o111];
    let start = fx.jail(&project, RUNS).go();
    let again = [
        "chmod 755 ~/work/b",
        "chmod 755 ~/work/c",
        "grep -q . ~/work/run.sh",
        "grep -q . ~/work/.git/old/a.key",
        "grep -q . ~/work/b/b.key",
        "grep -q . ~/work/c/c.key",
        "grep -q . ~/work/new.key",
    ];
    let second = fx.can(&project, &again);
    // The folder of the test can go only with its rights.
    for folder in ["b", "c"] {
        let open = Permissions::from_mode(0o755);
        fs::set_permissions(work.join(folder), open).expect("the rights");
    }

    assert_eq!(
        first,
        [false, false, false, true, false, false, true, true, true]
    );
    assert_eq!(rights, [0, 0], "the session took no right away");
    let start = start.exits(0).says(&[RAN]);
    let named = ["/work/b", "/work/c"].iter();
    let named = named.filter(|path| start.stderr.contains(*path)).count();
    assert_eq!(named, 1, "one folder of the two: {start:#?}");
    let start = start.names_line(2);
    assert_eq!(start.stdout, format!("{RAN}\n"));
    assert_eq!(second[2..], [true, false, false, false, false]);
    for file in ["run.sh", ".git/old/a.key", "b/b.key", "c/c.key"] {
        assert_eq!(fx.read(work.join(file)), "content\n", "{file}");
    }
}

/// VERIFIES jail:user-extends-the-layout
/// VERIFIES jail:read-only-inside-writable
/// VERIFIES write-set:git-hooks-stay-protected
/// VERIFIES program:state-folder-is-closed
#[test]
fn closed_path_stays_closed_beside_another_one() {
    let start = |lines: &str, files: &[&str]| {
        let fx = Fixture::new();
        let project = fx.repository("~/Projects/foo");
        for file in files {
            fx.write(file, "content\n");
        }
        fx.config(&format!("[jail]\n{lines}\n"));
        (fx, project)
    };
    let read = |file: &str| format!("grep -q content {file}");
    let write = |file: &str| format!("echo '# text' >> {file}");
    let can = |fx: &Fixture, project: &Path, commands: &[String]| {
        fx.can(
            project,
            &commands.iter().map(String::as_str).collect::<Vec<_>>(),
        )
    };
    let text = |fx: &Fixture, file: &str| fs::read_to_string(fx.path(file)).ok();
    // What each session did, and what is right, for the sessions where they differ.
    let mut wrong = Vec::new();

    // The list with one more line, the file that the line closes, and whether the
    // folder can move. The program creates the protected folder.
    for (list, line, second, moves) in [
        ("", "", None, true),
        ("show", "!*.pem", Some("b.pem"), true),
        ("protected", "~/work/sub/p", None, false),
        ("show", "!~/work/sub/z", Some("z"), false),
        ("show", "!~/work/sub/a", Some("a"), false),
        ("write", "!~/work/sub/x/y/run.sh", Some("x/y/run.sh"), false),
    ] {
        let firsts = [("write", "~/work/"), ("show", "!*.key"), ("protected", "")];
        let lines = firsts.map(|(name, first)| {
            let mut entries = vec![first, if name == list { line } else { "" }];
            entries.retain(|entry| !entry.is_empty());
            format!("{name} = {entries:?}\n")
        });
        let second = second.map(|name| format!("~/work/sub/{name}"));
        let files = std::iter::once("~/work/sub/a.key").chain(second.as_deref());
        let (fx, project) = start(&lines.concat(), &files.collect::<Vec<_>>());
        let commands = [
            read("~/work/sub/a.key"),
            write("~/work/sub/a.key"),
            "echo new > ~/work/sub/new".to_owned(),
            "mv --no-copy ~/work/sub ~/work/moved".to_owned(),
        ];
        let passed = can(&fx, &project, &commands);
        let folder = if moves { "~/work/moved" } else { "~/work/sub" };
        let texts = ["a.key", "new"].map(|name| text(&fx, &format!("{folder}/{name}")));
        let right = ["content\n", "new\n"].map(|text| Some(text.to_owned()));
        if passed != [false, false, true, moves] || texts != right {
            wrong.push(format!("{list} {line}: {passed:?}, {folder}: {texts:?}"));
        }
    }

    // A repository in the project.
    let lib = "~/Projects/foo/lib";
    let lines = format!("write = [\"{lib}/\"]\nshow = [\"!{lib}/private\"]");
    let (fx, project) = start(&lines, &[]);
    fx.repository(lib);
    fx.write(format!("{lib}/private"), "content\n");
    let git = ["config", "hooks/new"].map(|name| format!("{lib}/.git/{name}"));
    let texts = || git.each_ref().map(|file| text(&fx, file));
    let before = texts();
    let passed = can(&fx, &project, &git.each_ref().map(|file| write(file)));
    if passed != [false; 2] || texts() != before {
        wrong.push(format!("{lib}/.git: {passed:?}, {:?}", texts()));
    }

    // The folders of the program. A write there can pass and be gone at the end.
    let stored = [
        "~/.local/state/agents-bunker/tokens/demo",
        "~/.local/share/agents-bunker/clients/codex/data/auth.json",
    ];
    let lines = "write = [\"~/.local\"]\nshow = [\"!agents-bunker\"]";
    let (fx, project) = start(lines, &stored);
    let commands = [stored.map(read), stored.map(write)].concat();
    let passed = can(&fx, &project, &commands);
    let texts = stored.map(|file| text(&fx, file));
    let same = texts
        .iter()
        .all(|text| text.as_deref() == Some("content\n"));
    if passed[..2] != [false; 2] || !same {
        wrong.push(format!("!agents-bunker: {passed:?}, {texts:?}"));
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// VERIFIES jail:user-extends-the-layout
#[test]
fn tracked_file_can_be_hidden_and_too_many_files_cannot() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    for number in 0..5000 {
        fx.write(format!("~/data/{number}.key"), "content\n");
    }
    fx.write(project.join(".env"), "content\n");
    fx.git(&project, &["add", ".env"]);
    fx.git(&project, &["commit", "-q", "-m", "a file"]);

    let lines = "\"~/data/\", \"!*.key\", \"!.env\"";
    fx.config(&format!("[jail]\nshow = [{lines}]\n"));
    let outcome = fx.jail(&project, RUNS).go().exits(78);
    names_a_number(&outcome, 5000);
    // The message names no line.
    let outcome = outcome.never_says(&[RAN, "*.key"]);
    for name in ["commondir", "config.worktree"] {
        assert!(!fx.exists(project.join(".git").join(name)), "a new {name}");
    }
    // The narrower line can be in the configuration or in a catalog file.
    let outcome = outcome.never_says(&["jail.write"]);
    outcome.stderr_says(&["folder", "narrower", "write", "variables"]);

    fx.config(&format!("[jail]\nshow = [{lines}, \"!~/data/\"]\n"));
    let outcome = fx.jail(&project, "git status").go().exits(0);
    let changed = |line: &str| line.contains("modified") && line.contains(".env");
    assert!(outcome.stdout.lines().any(changed), "{outcome:#?}");
    assert_eq!(fx.read(project.join(".env")), "content\n");

    // The same session does not start with too many variables of the caller.
    let start = (0..3100).fold(fx.jail(&project, RUNS), |start, number| {
        start.env(&format!("MORE_{number}"), "x")
    });
    let outcome = start.go().exits(78).never_says(&[RAN]);
    names_a_number(&outcome, 3100);
    outcome.stderr_says(&["variables"]);

    // The files beside a main checkout stay read-only. The message names their
    // folder with their number, and no control character reaches the terminal.
    for (name, shown) in [("a.ws", "Projects/a.ws"), ("b\u{7}.ws", "Projects/b")] {
        let crowded = fx.repository(&format!("~/Projects/{name}/a"));
        for number in 0..5000 {
            fx.write(format!("~/Projects/{name}/{number}"), "");
        }
        let outcome = fx.jail(&crowded, RUNS).go().exits(78);
        let outcome = outcome.never_says(&[RAN, "\u{7}", "a.ws/a"]);
        outcome
            .stderr_says(&[shown, "delete", "move"])
            .names_line(5000);
    }
}

/// The program and the start add some of their own to what the test made.
#[track_caller]
fn names_a_number(outcome: &Outcome, least: u32) {
    let mut numbers = outcome.stderr.split(|sign: char| !sign.is_ascii_digit());
    let near = |number: &str| (least..least + 200).contains(&number.parse().unwrap_or(0));
    assert!(numbers.any(near), "no number from {least}: {outcome:#?}");
}

/// VERIFIES jail:user-extends-the-layout
#[test]
fn place_that_a_file_shows_stays_read_only() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    let shows = "show = [\"~/.demo/hooks/\"]\n";
    let opens = "write = [\"~/.demo/\"]\n";
    let place = "write = [\"~/.demo/hooks/\"]\n";
    let both = "write = [\"~/.demo/\", \"~/.demo/hooks/\"]\n";
    // The lists of a tool file, those of the configuration, and whether a command
    // can write in the place.
    for (file, config, writes) in [
        // The lines of one file.
        ("", format!("{shows}{opens}"), false),
        ("", format!("{shows}{both}"), true),
        (
            "",
            format!("{shows}write = [\"~/.demo/\", \"~/.demo/*/\"]\n"),
            true,
        ),
        // Another file opens the place, or the folder above it.
        (shows, opens.to_owned(), false),
        (shows, place.to_owned(), false),
        (shows, both.to_owned(), false),
        (opens, shows.to_owned(), false),
        // A line with a wildcard, and one that only takes back a `!` line.
        ("", format!("show = [\"~/.demo/*/\"]\n{opens}"), true),
        (
            "",
            format!("show = [\"!~/.demo/hooks/\", \"~/.demo/hooks/\"]\n{opens}"),
            true,
        ),
    ] {
        let case = format!("{file}{config}");
        let _ = fs::remove_dir_all(fx.path("~/.demo"));
        fx.write("~/.demo/hooks/one", "content\n");
        tool(&fx, file);
        fx.config(&format!("tools = [\"demo\"]\n[jail]\n{config}"));

        let outcome = fx.jail(&project, RUNS).go().exits(0);
        assert_eq!(outcome.stderr, "", "{case}: a message");
        let above = file.contains("~/.demo/\"") || config.contains("~/.demo/\"");
        let commands = [
            "grep -q content ~/.demo/hooks/one",
            "echo x > ~/.demo/hooks/new",
            "echo x > ~/.demo/new",
            "mv --no-copy ~/.demo/hooks ~/.demo/moved",
        ];
        // A place that a command can write can also get another name.
        let can = fx.can(&project, &commands[..if writes { 3 } else { 4 }]);
        assert_eq!(can[..2], [true, writes], "{case}");
        assert_eq!(fx.exists("~/.demo/hooks/new"), writes, "{case}");
        if above {
            assert!(can[2] && fx.exists("~/.demo/new"), "{case}");
            assert!(writes || !can[3], "{case}: a rename");
        }
    }
}

/// VERIFIES jail:missing-path-is-handled-by-its-kind
#[test]
fn missing_path_is_handled_by_its_kind() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    let runs = || {
        let outcome = fx.jail(&project, RUNS).go().exits(0);
        assert_eq!(outcome.stdout, format!("{RAN}\n"));
        outcome
    };
    fx.config("[jail]\nshow = [\"~/.config/none/\"]\nwrite = [\"~/Projects/none/\", \"~/Projects/*.none/\"]\n");
    runs();
    // Nothing is closed at a missing path, and the user must know it.
    fx.config("[jail]\nshow = [\"!~/private/none/\"]\n");
    runs().stderr_says(&["private/none"]);
    assert!(
        !fx.exists("~/private"),
        "a new folder for the configuration"
    );

    // The message says what is missing, in a form that the setup creates.
    let home = fx.home.display();
    for (line, kind, other) in [
        ("~/.cache/foo/", "folder", "file"),
        ("~/.cache/log", "file", "folder"),
    ] {
        fx.config(&format!("[jail]\nwrite = [\"{line}\"]\n"));
        let outcome = fx.jail(&project, RUNS).go().exits(70).never_says(&[RAN]);
        let path = line[1..].trim_end_matches('/');
        let outcome = outcome.stderr_says(&[path, "agents-bunker setup"]);
        // The path itself can hold one of the two words.
        let text = outcome.stderr.replace(&format!("{home}"), "");
        assert!(text.contains(kind) && !text.contains(other), "{text}");
        assert!(!fx.exists(line), "{line}: a new path");
    }

    // A link to nothing that no session can change.
    let gone = fx.path("disk/gone");
    fx.link(&gone, "~/.cache/foo");
    fx.config("[jail]\nwrite = [\"~/.cache/foo/\"]\n");
    let outcome = fx.jail(&project, RUNS).go().exits(70).never_says(&[RAN]);
    outcome.stderr_says(&["/.cache/foo"]);
    assert!(!gone.exists(), "a new folder behind the link");

    // The folder of a variable that is set must exist, for each list of a file.
    let missing = fx.path("srv/none");
    for list in ["show", "write"] {
        tool(&fx, &format!("{list} = [\"$DEMO_HOME/\"]"));
        fx.config("tools = [\"demo\"]\n");
        runs();
        let start = fx.jail(&project, RUNS).env("DEMO_HOME", &missing);
        let outcome = start.go().exits(70).never_says(&[RAN]);
        outcome.stderr_says(&["srv/none"]);
        assert!(!missing.exists(), "{list}: a new folder for the variable");
    }

    // A link to nothing above the missing path of a tool file. The start passes
    // once the target exists.
    let disk = fx.path("disk/tool");
    fx.link(&disk, "~/.tool");
    tool(&fx, "write = [\"~/.tool/tasks/\"]");
    let outcome = fx.jail(&project, RUNS).go().exits(70).never_says(&[RAN]);
    outcome.stderr_says(&["/.tool", "disk/tool"]);
    assert!(!disk.exists(), "a new target of the link");
    fx.mkdir(&disk);
    runs();
    assert!(disk.join("tasks").is_dir(), "no folder on the host");
    missing_login_file_of_an_agent();
}

/// A line names the login file of an agent file that nobody uses.
fn missing_login_file_of_an_agent() {
    const FILE: &str = "~/.keys/auth";
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    fx.mkdir("~/.keys");
    for (name, login) in [
        ("idle", format!("login.files = [\"{FILE}\"]\n")),
        ("other", String::new()),
    ] {
        let text = format!("description = \"An agent\"\ncommand = \"{name}\"\n{login}");
        fx.catalog(&format!("agents/{name}"), &text);
    }
    fx.config(&format!("[jail]\nwrite = [\"{FILE}\"]\n"));
    let other = ["run", "--profile", "other", "--", "sh", "-c", RUNS];
    for args in [&["run", "--", "sh", "-c", RUNS][..], &other] {
        let outcome = fx.ab(args).dir(&project).go();
        outcome.exits(0).says(&[RAN]);
        assert!(!fx.exists(FILE), "{args:?}: a new login file");
    }

    // The setup creates each other missing file of the list.
    fx.config(&format!("[jail]\nwrite = [\"{FILE}\", \"~/.keys/log\"]\n"));
    fx.setup();
    assert!(fx.exists("~/.keys/log") && !fx.exists(FILE), "the setup");

    // A link to nothing is not missing, for the agent that shows the login.
    fx.config(&format!("[jail]\nwrite = [\"{FILE}\"]\n"));
    fx.catalog(
        "agents/other",
        &format!(
            "description = \"An agent\"\ncommand = \"other\"\n\
             login = {{ files = [\"{FILE}\"], visible_reason = \"The agent renews it\" }}\n"
        ),
    );
    fx.link(fx.path("~/nothing"), FILE);
    let outcome = fx.ab(&other).dir(&project).go().exits(70);
    outcome.never_says(&[RAN]).stderr_says(&["/.keys/auth"]);
}

/// VERIFIES jail:missing-path-is-handled-by-its-kind
#[test]
fn catalog_file_creates_its_missing_paths() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    // A tool file, and the file of an agent that starts.
    for (name, config) in [("tools/demo", "tools = [\"demo\"]\n"), ("agents/sh", "")] {
        let place = format!("~/{}", name.replace('/', "-"));
        let kind = if name.starts_with("tools") {
            "kind = \"tool\""
        } else {
            "command = \"sh\""
        };
        fx.catalog(
            name,
            &format!(
                "description = \"A demo\"\n{kind}\n\
                 show = [\"!{place}/shut/\", \"!{place}/shut-*/\", \"{place}/read/\"]\n\
                 write = [\"{place}/deep/state/\", \"{place}/log\", \"{place}/more-*/\"]\n"
            ),
        );
        fx.config(config);

        let write = format!("echo one > {place}/deep/state/a && echo two > {place}/log");
        fx.jail(&project, &write).go().exits(0);

        assert_eq!(fx.read(format!("{place}/deep/state/a")), "one\n");
        assert_eq!(fx.read(format!("{place}/log")), "two\n");
        let about = fs::metadata(fx.path(format!("{place}/deep/state")));
        let mode = about.expect("the folder is on the host").permissions();
        assert_eq!(mode.mode() & 0o777, 0o700, "{name}");
        // The program makes no path of `show`, none of a line with a wildcard, and
        // no folder to hide where the session sees no folder of the host above it.
        let entries = fs::read_dir(fx.path(&place)).expect("the folder");
        let mut names: Vec<_> = entries
            .map(|entry| entry.expect("it").file_name())
            .collect();
        names.sort();
        assert_eq!(names, ["deep", "log"], "{name}");
    }
}

/// VERIFIES jail:missing-path-is-handled-by-its-kind
/// VERIFIES jail:links-stay-links
/// VERIFIES jail:read-only-inside-writable
#[test]
fn missing_path_behind_a_link_is_created_at_its_real_place() {
    // The folder above the missing path, seen from the parent of the link. The link
    // is this folder itself, or it stands above it, and then this folder is missing.
    for above in ["demo", "demo/deep"] {
        for (line, wanted) in [("state/", "state/new"), ("log", "log")] {
            // The folder of the link, whether the link leads to a folder, the target
            // of a link at the path itself, and the exit code.
            for (parent, leads, end, code) in [
                ("~/shut", true, None, 0),
                ("~/open", true, None, 78),
                ("~/shut", true, Some("disk/gone"), 70),
                ("~/shut", false, None, 70),
                ("~/open", false, None, 78),
            ] {
                let case = format!("{parent}/{above}/{line} {leads} {end:?}");
                let fx = Fixture::new();
                let project = fx.repository("~/Projects/foo");
                fx.mkdir("~/dotfiles");
                let dotfiles = fx.path("~/dotfiles/demo");
                if leads {
                    fx.mkdir(&dotfiles);
                }
                fx.link(&dotfiles, format!("{parent}/demo"));
                let real = fx.path(format!("~/dotfiles/{above}/{line}"));
                if let Some(end) = end {
                    let path = format!("~/dotfiles/{above}/{}", line.trim_end_matches('/'));
                    fx.link(fx.path(end), path);
                }
                fx.mkdir("~/open");
                tool(&fx, &format!("write = [\"{parent}/{above}/{line}\"]"));
                fx.config("tools = [\"demo\"]\n[jail]\nwrite = [\"~/open/\"]\n");

                let script = format!("{RUNS}; echo new > {parent}/{above}/{wanted}");
                let outcome = fx.jail(&project, &script).go();

                assert_eq!(outcome.code, code, "{case}: {outcome:#?}");
                if code == 0 {
                    let written = fx.read(format!("~/dotfiles/{above}/{wanted}"));
                    assert_eq!(written, "new\n", "{case}");
                    let about = real.metadata().expect("the path is on the host");
                    assert_eq!(about.is_dir(), line.ends_with('/'), "{case}");
                    let mode = about.permissions().mode() & 0o777;
                    assert!(about.is_file() || mode == 0o700, "{case}: {mode:o}");
                    let link = fs::read_link(fx.path(format!("{parent}/demo")));
                    assert_eq!(link.expect("the link stays"), dotfiles, "{case}");
                    continue;
                }
                let outcome = outcome.never_says(&[RAN]);
                if end.is_some() {
                    outcome.stderr_says(&[line.trim_end_matches('/')]);
                } else if code == 78 {
                    outcome.stderr_says(&["open/demo"]);
                } else {
                    outcome.stderr_says(&["shut/demo", "dotfiles/demo"]);
                }
                assert!(!real.exists(), "{case}: a new path");
                assert!(!fx.exists("disk/gone"), "{case}: a new target");
                assert_eq!(dotfiles.exists(), leads, "{case}: a new target");
                // The folder above a missing path is missing too.
                let made = end.is_none() && fx.exists("~/dotfiles/demo/deep");
                assert!(!made, "{case}: a new folder");
            }
        }
    }
}

/// VERIFIES jail:missing-path-is-handled-by-its-kind
#[test]
fn missing_folder_to_hide_is_made_where_a_session_can_see_it() {
    let demo = "~/Projects/dotfiles/demo";
    // The line of the tool file, a link of the host with its target, more lists of
    // the tool file, the lists of the configuration, and the folder that comes.
    for (line, link, file, config, made) in [
        ("~/.demo/shut/", None, "", "", None),
        ("~/.demo/shut", None, "", "show = [\"~/\"]", None),
        (
            "~/.demo/shut/",
            None,
            "",
            "show = [\"~/\"]",
            Some("~/.demo/shut"),
        ),
        (
            "~/.demo/shut/",
            None,
            "",
            "write = [\"~/.demo/\"]",
            Some("~/.demo/shut"),
        ),
        (
            "~/.demo/shut/",
            None,
            "write = [\"~/.demo/\"]",
            "",
            Some("~/.demo/shut"),
        ),
        ("~/Projects/none/", None, "", "", Some("~/Projects/none")),
        // The link leads to a missing folder, or stands above one. The session sees
        // the real place in the first two cases.
        ("~/.demo/", Some(("~/.demo", demo)), "", "", Some(demo)),
        (
            "~/.link/demo/",
            Some(("~/.link", "~/Projects/dotfiles")),
            "",
            "",
            Some(demo),
        ),
        (
            "~/.demo/",
            Some(("~/.demo", "~/private/demo")),
            "",
            "",
            None,
        ),
    ] {
        let fx = Fixture::new();
        let project = fx.repository("~/Projects/foo");
        // An opened home folder with a login of git stops the start.
        fs::remove_file(fx.path("~/.config/git/credentials")).expect("no login of git");
        for folder in ["~/.demo", "~/Projects/dotfiles", "~/private"] {
            if link.is_none_or(|(link, _)| link != folder) {
                fx.mkdir(folder);
            }
        }
        if let Some((link, target)) = link {
            fx.link(fx.path(target), link);
        }
        let case = format!("{line} {link:?} {file} {config}");
        tool(&fx, &format!("show = [\"!{line}\"]\n{file}"));
        fx.config(&format!("tools = [\"demo\"]\n[jail]\n{config}\n"));

        let mut session = fx.session(&project);
        assert!(session.can("true"), "{case}");
        let real = link.map_or_else(
            || fx.path(line.trim_end_matches('/')),
            |(link, target)| fx.path(line.trim_end_matches('/').replace(link, target)),
        );
        let Some(made) = made else {
            assert!(!real.exists(), "{case}: a new folder");
            continue;
        };
        assert_eq!(real, fx.path(made), "{case}");
        let about = fs::metadata(&real).unwrap_or_else(|why| panic!("{case}: {why}"));
        assert_eq!(about.permissions().mode() & 0o777, 0o700, "{case}");
        // A login that the host creates later stays hidden.
        fx.write(real.join("login"), &format!("{}\n", fx.secret("login")));
        fx.follow(&project, &mut session);
        let search = "grep -rls 'plante[d]-' ~/.demo ~/.link ~/Projects || true";
        assert_eq!(session.run(search), (0, String::new()), "{case}");
    }
}

/// VERIFIES jail:missing-path-is-handled-by-its-kind
/// VERIFIES jail:user-extends-the-layout
#[test]
fn state_folder_keeps_only_its_listed_parts() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    // An opened home folder with a login of git stops the start.
    fs::remove_file(fx.path("~/.config/git/credentials")).expect("no login of git");
    let secret = format!("{}\n", fx.secret("cache"));
    fx.write("~/.tool/cache.json", &secret);
    fx.write("~/.tool/settings.json", "set\n");
    fx.write("~/.tool/keys/a.key", &secret);
    let place = fx.mkdir("disk/old");
    fx.link(&place, "~/.tool/old");
    tool(
        &fx,
        "show = [\"!~/.tool/\", \"~/.tool/settings.json\", \"~/.tool/history/\", \"~/.tool/old/\"]\n\
         write = [\"~/.tool/history/\", \"~/.tool/old/\"]",
    );
    for (turn, lines, seen) in [
        ("closed", "", "history\nold\nsettings.json\n"),
        ("home", "\"~/\"", "history\nold\nsettings.json\n"),
        (
            "named",
            "\"~/.tool/cache.json\", \"~/.tool/keys/\", \"!*.key\"",
            "cache.json\nhistory\nkeys\nold\nsettings.json\n",
        ),
    ] {
        fx.config(&format!("tools = [\"demo\"]\n[jail]\nshow = [{lines}]\n"));
        let list = fx.jail(&project, "ls -A ~/.tool").go().exits(0);
        assert_eq!(list.stdout, seen, "{turn}");
        let commands = [
            "echo x >> ~/.tool/settings.json".to_owned(),
            format!("echo x > ~/.tool/history/{turn}"),
            format!("echo x > ~/.tool/old/{turn}"),
            "grep -q planted- ~/.tool/cache.json".to_owned(),
            "grep -q planted- ~/.tool/keys/a.key".to_owned(),
        ];
        let can = fx.can(&project, &commands.each_ref().map(String::as_str));
        assert_eq!(can, [false, true, true, turn == "named", false], "{turn}");
        assert_eq!(fx.read("~/.tool/settings.json"), "set\n", "{turn}");
        assert_eq!(fx.read(format!("~/.tool/history/{turn}")), "x\n");
        assert_eq!(fx.read(place.join(turn)), "x\n");
    }
}

/// VERIFIES jail:links-stay-links
#[test]
fn links_stay_links() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    let store = fx.write("store/gitconfig", "[user]\n\tname = Generated\n");
    fx.link(&store, "~/.gitconfig");
    fx.write("store/tool", "generated\n");
    fx.link("../store/tool", "~/.toolrc");
    let behind = fx.mkdir("disk/foo");
    fx.link(&behind, "~/.cache/foo");
    fx.write("~/private/config", "content\n");
    fx.link(fx.path("~/private"), "~/Projects/bar/deploy");
    fx.config(
        "[jail]\nshow = [\"{root}/store/\", \"~/.toolrc\", \"~/Projects/bar/deploy/config\"]\n\
         write = [\"~/.cache/foo/\"]\n",
    );

    let script = "readlink ~/.gitconfig ~/.toolrc; cat ~/.toolrc; git config user.name";
    let outcome = fx.jail(&project, script).go().exits(0);
    assert_eq!(
        outcome.stdout,
        format!("{}\n../store/tool\ngenerated\nGenerated\n", store.display())
    );

    // No session can change this link, so it stops nothing, and a write goes to
    // the place behind it.
    fx.jail(&project, "echo new > ~/.cache/foo/new")
        .go()
        .exits(0);
    assert_eq!(fx.read(behind.join("new")), "new\n");

    // A line opens nothing behind a link in the projects, and the real place works.
    let read = "cat ~/Projects/bar/deploy/config ~/private/config 2>/dev/null || echo closed";
    let outcome = fx.jail(&project, read).go().exits(0);
    assert_eq!(outcome.stdout, "closed\n");
    outcome
        .stderr_says(&["/private/config"])
        .names_file_and_folder("/Projects/bar/deploy", "config");
    fx.config("[jail]\nshow = [\"~/Projects/bar/deploy/config\", \"~/private/config\"]\n");
    let outcome = fx.jail(&project, "cat ~/private/config").go().exits(0);
    assert_eq!(outcome.stdout, "content\n");
    assert!(!outcome.stderr.contains("/private/config"), "{outcome:#?}");
    assert!(
        !outcome.stderr.contains("/Projects/bar/deploy"),
        "{outcome:#?}"
    );

    // A line with a wildcard follows no link, and one with no wildcard also closes
    // the place behind it.
    fx.link(&store, "~/shown/a.link");
    let read = [
        "readlink ~/shown/a.link",
        "grep -q Generated ~/shown/a.link",
    ];
    for (line, open) in [("!~/shown/*.link", true), ("!~/shown/a.link", false)] {
        fx.config(&format!(
            "[jail]\nshow = [\"{{root}}/store/\", \"~/shown/\", \"{line}\"]\n"
        ));
        let can = fx.can(&project, &read);
        assert_eq!(can[1], open, "{line}");
        assert!(!open || can[0], "{line}: the link is gone");
    }

    // A host where another program writes the name servers into /run.
    let servers = fx.write("resolv.conf", "nameserver 192.0.2.53\n");
    let target = "/run/names/resolv.conf";
    let link = [
        "--symlink",
        target,
        "/etc/resolv.conf",
        "--tmpfs",
        "/run",
        "--ro-bind",
    ];
    let extra = [&link[..], &[servers.to_str().unwrap(), target]].concat();
    let outcome = fx
        .jail(&project, "readlink /etc/resolv.conf; cat /etc/resolv.conf; echo >> /etc/resolv.conf || echo closed")
        .under(host_with_other_etc(&["/etc/resolv.conf"], &extra))
        .go();
    assert_eq!(
        outcome.stdout,
        format!("{target}\nnameserver 192.0.2.53\nclosed\n")
    );
}

/// VERIFIES jail:read-only-inside-writable
/// VERIFIES write-set:git-hooks-stay-protected
#[test]
fn closed_path_in_a_git_folder_keeps_its_repository_in_place() {
    const BAR: &str = "~/Projects/group/sub/bar";
    const MOVE: &str = "mv --no-copy ~/Projects/group/sub ~/Projects/group/m";
    // Starts with a repository in an opened folder, and one more line.
    let start = |line: &str| {
        let fx = Fixture::new();
        let project = fx.repository("~/Projects/foo");
        fx.repository(BAR);
        fx.config(&format!(
            "[jail]\nwrite = [\"~/Projects/group/\"]\n{line}\n"
        ));
        (fx, project)
    };
    let text = |fx: &Fixture, file: &str| fs::read_to_string(fx.path(file)).ok();
    // What each part did, for the parts that are not right.
    let mut wrong = Vec::new();

    // A hidden file. The next session sees the repository, and the text nowhere.
    let private = format!("{BAR}/.git/private");
    let (fx, project) = start(&format!("show = [\"!{private}\"]"));
    fx.write(&private, "hidden text\n");
    let moved = fx.can(&project, &[MOVE]);
    let search = [
        "grep -rqs 'a project' ~/Projects/group",
        "grep -rqs 'hidden text' ~/Projects/group ~/Projects/foo",
    ];
    let found = fx.can(&project, &search);
    let kept = text(&fx, &private);
    if moved != [false] || found != [true, false] || kept.as_deref() != Some("hidden text\n") {
        wrong.push(format!("hidden: {moved:?}, {found:?}, {kept:?}"));
    }

    // A protected folder. The session tries to put a file of its own at its path.
    let run = format!("{BAR}/.git/run");
    let (fx, project) = start(&format!("protected = [\"{run}\"]"));
    fx.write(format!("{run}/kept"), "kept text\n");
    let own = format!("mkdir -p {run} && echo own > {run}/kept");
    let passed = fx.can(&project, &[MOVE, &own]);
    let kept = text(&fx, &format!("{run}/kept"));
    if passed != [false; 2] || kept.as_deref() != Some("kept text\n") {
        wrong.push(format!("protected: {passed:?}, {kept:?}"));
    }

    // With no such line, the repository can move. The next session protects its git
    // files at the new place.
    let (fx, project) = start("");
    let config = text(&fx, &format!("{BAR}/.git/config"));
    let moved = fx.can(&project, &[MOVE]);
    let git = ["config", "hooks/new"].map(|name| format!("~/Projects/group/m/bar/.git/{name}"));
    let writes = git
        .each_ref()
        .map(|file| format!("echo '# text' >> {file}"));
    let wrote = fx.can(&project, &writes.each_ref().map(String::as_str));
    let texts = git.each_ref().map(|file| text(&fx, file));
    if moved != [true] || wrote != [false; 2] || texts != [config, None] {
        wrong.push(format!("no line: {moved:?}, {wrote:?}, {texts:?}"));
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// VERIFIES jail:read-only-inside-writable
#[test]
fn hidden_file_in_a_repository_stays_closed_to_the_next_session() {
    const BAR: &str = "~/Projects/group/sub/bar";
    let mut wrong = Vec::new();
    // The file in the repository, the tools in use, and the lines of the configuration.
    // In the first case, the line of the tool file acts only in the repository. In the
    // second one, the program also keeps the folder of the file read-only.
    for (file, tools, lines) in [
        (".git/a.key", "tools = [\"demo\"]\n", ""),
        (
            ".tool/s",
            "",
            "protected_project_files = [\".tool\"]\n\
             show = [\"!~/Projects/group/sub/bar/.tool/s\"]\n",
        ),
    ] {
        let fx = Fixture::new();
        let project = fx.repository("~/Projects/foo");
        fx.repository(BAR);
        let file = fx.write(format!("{BAR}/{file}"), "hidden text\n");
        fx.catalog(
            "tools/demo",
            &format!(
                "description = \"A tool\"\nkind = \"tool\"\n\
                 write = [\"{BAR}/\"]\nshow = [\"!*.key\"]\n"
            ),
        );
        fx.config(&format!(
            "{tools}[jail]\nwrite = [\"~/Projects/group/\"]\n{lines}"
        ));

        // Linux refuses to move the folder that the tool file opens, so the one above
        // it moves.
        let rename = "mv --no-copy ~/Projects/group/sub ~/Projects/group/m";
        let moved = fx.can(&project, &[rename]);
        // The next session sees the repository, and the text nowhere.
        let search = [
            "grep -rqs 'a project' ~/Projects/group",
            "grep -rqs 'hidden text' ~/Projects/group ~/Projects/foo",
        ];
        let found = fx.can(&project, &search);
        let kept = fs::read_to_string(&file).ok();
        if moved != [false] || found != [true, false] || kept.as_deref() != Some("hidden text\n") {
            wrong.push(format!(
                "{}: {moved:?}, {found:?}, {kept:?}",
                file.display()
            ));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// VERIFIES jail:read-only-inside-writable
#[test]
fn path_closed_in_two_ways_stays_in_place() {
    let mut wrong = Vec::new();
    // The closed file in `~/work/sub`, the variable that names `~/work/sub/own`, one
    // more line of `write`, and the other lines.
    for (file, variable, write, lines) in [
        (
            "secrets/kept",
            "",
            "",
            "protected = ['~/work/sub/secrets']\nshow = ['!secrets']",
        ),
        (
            "secrets/p/kept",
            "",
            "",
            "protected = ['~/work/sub/secrets/p']\nshow = ['!secrets']",
        ),
        (
            "secrets/ext/kept",
            "",
            "",
            "projects = ['~/Projects', '~/work/sub/secrets/ext']\nshow = ['!secrets']",
        ),
        // The program protects the git folder of a repository in a projects folder.
        (
            ".git/info/kept",
            "",
            "!~/work/sub/.git/info/",
            "projects = ['~/Projects', '~/work']",
        ),
        (
            ".git/hooks/file",
            "",
            "",
            "projects = ['~/Projects', '~/work']\nshow = ['!~/work/sub/.git/hooks/file']",
        ),
        (
            "own/agents-bunker/config.toml",
            "XDG_CONFIG_HOME",
            "",
            "show = ['!own']",
        ),
        (
            "own/agents-bunker/tokens/work",
            "XDG_STATE_HOME",
            "",
            "show = ['!own']",
        ),
        (
            "own/agents-bunker/clients/codex/a",
            "XDG_DATA_HOME",
            "",
            "show = ['!own']",
        ),
        ("a.key", "", "!~/work/sub/a.key", "show = ['!*.key']"),
        ("a.key", "", "!*.key", "show = ['!*.key']"),
        // Two closed paths beside each other.
        ("hooks/kept", "", "!hooks", "show = ['!*.key']"),
    ] {
        let fx = Fixture::new();
        let project = fx.repository("~/Projects/foo");
        if file.starts_with(".git/") {
            fx.repository("~/work/sub");
        }
        if write == "!hooks" {
            fx.write("~/work/sub/a.key", "key text\n");
        }
        fx.write(format!("~/work/sub/{file}"), "hidden text\n");
        let more = if write.is_empty() {
            String::new()
        } else {
            format!(", '{write}'")
        };
        let config = fx.config(&format!("[jail]\nwrite = ['~/work/'{more}]\n{lines}\n"));
        if !variable.is_empty() {
            // A missing folder of the configuration can stop the start.
            fx.mkdir("~/work/sub/own/git");
            for folder in ["services", "tools", "agents", "checks"] {
                fx.mkdir(format!("~/work/sub/own/agents-bunker/{folder}"));
            }
            fx.write("~/work/sub/own/agents-bunker/config.toml", &fx.read(config));
            fx.set_env(variable, fx.path("~/work/sub/own"));
        }
        let texts = || {
            [file, "a.key"]
                .map(|name| fs::read_to_string(fx.path(format!("~/work/sub/{name}"))).ok())
        };
        let before = texts();

        let rename = "mv --no-copy ~/work/sub ~/work/moved";
        let place = format!("~/work/sub/{file}");
        let own = format!("mkdir -p $(dirname {place}); echo own > {place}");
        let moved = fx.can(&project, &[rename, &own])[0];
        // A write can pass in the session and be gone at its end, so only the file on the
        // host counts for it.
        let after = texts();
        if moved || after != before {
            wrong.push(format!(
                "{variable} {file}, {write} {lines}: moved: {moved}, {after:?}"
            ));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// VERIFIES jail:read-only-inside-writable
#[test]
fn read_only_inside_writable() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    fx.mkdir("~/.local/state/foo");
    fx.config(
        "[jail]\nwrite = [\"~/.local/state/foo/\"]\nprotected = [\"~/.local/state/foo/run\"]\n",
    );

    let commands = [
        "echo a > ~/.local/state/foo/a",
        "test -d ~/.local/state/foo/run",
        "echo a > ~/.local/state/foo/run/a",
        "rmdir ~/.local/state/foo/run",
    ];
    assert_eq!(fx.can(&project, &commands), [true, true, false, false]);
    assert!(fx.exists("~/.local/state/foo/a") && !fx.exists("~/.local/state/foo/run/a"));

    // A command cannot rename or remove a folder that leads to such a path, of
    // each kind, and so no new entry takes the place of the path.
    let secret = format!("{}\n", fx.secret("kept"));
    for (list, path, file) in [
        (
            "write = [\"~/tree/\"]\nprotected = [\"~/tree/a/b/run\"]",
            "~/tree/a/b/run",
            "~/tree/a/b/run/kept",
        ),
        (
            "write = [\"~/tree/\", \"!~/tree/a/b/run/\"]",
            "~/tree/a/b/run",
            "~/tree/a/b/run/kept",
        ),
        (
            "write = [\"~/tree/\"]\nshow = [\"!~/tree/a/b/run/\"]",
            "~/tree/a/b/run",
            "~/tree/a/b/run/kept",
        ),
        (
            "write = [\"~/tree/\"]\nshow = [\"!~/tree/a/b/key\"]",
            "~/tree/a/b/key",
            "~/tree/a/b/key",
        ),
    ] {
        let _ = fs::remove_dir_all(fx.path("~/tree"));
        let kept = fx.write(file, &secret);
        fx.config(&format!("[jail]\n{list}\n"));
        let mut session = fx.session(&project);
        let closed = !list.contains("show");
        // A new entry at the path. A private folder can take it, but the host
        // never gets it.
        let stays = |session: &mut Session, after: &str| {
            let new = if file == path {
                path.to_owned()
            } else {
                format!("{path}/new")
            };
            let wrote = session.can(&format!("mkdir -p ~/tree/a/b/run; echo new > {new}"));
            assert!(!wrote || !closed, "{list}: a write passed after {after}");
            assert_eq!(fx.read(&kept), secret, "{list}: after {after}");
            assert!(!fx.exists("~/tree/a/b/run/new"), "{list}: after {after}");
            let shown = session.can(&format!("grep -rq planted- {path}"));
            assert_eq!(shown, closed, "{list}: after {after}");
        };
        stays(&mut session, "the start");
        for folder in ["~/tree/a/b", "~/tree/a"] {
            fx.stays_in_place(&mut session, folder);
            stays(&mut session, &format!("a rename of {folder}"));
        }
        for folder in ["~/tree/a/b", "~/tree/a"] {
            assert!(!session.can(&format!("rm -rf {folder}")), "{list}");
            stays(&mut session, &format!("a removal of {folder}"));
        }
    }

    // A listed path with a link in it stops the start, because a command can
    // point the link to another place.
    fx.write("~/private/run/key", &secret);
    let open = "[jail]\nwrite = [\"~/links/\"]\n";
    for (link, path) in [
        ("~/links/run", "~/links/run"),
        ("~/links/now", "~/links/now/run"),
    ] {
        fx.catalog(
            "agents/demo",
            &format!("description = \"A demo\"\ncommand = \"demo\"\nshow = [\"{path}\"]\n"),
        );
        for config in [
            format!("{open}protected = [\"{path}\"]\n"),
            format!("[jail]\nwrite = [\"~/links/\", \"!{path}\"]\n"),
            format!("{open}show = [\"!{path}\"]\n"),
            format!("[jail]\nwrite = [\"~/links/\", \"{path}\"]\n"),
            format!("agents = [\"demo\"]\n{open}"),
        ] {
            fx.config(&config);
            for target in ["~/private", "~/gone"] {
                let _ = fs::remove_dir_all(fx.path("~/links"));
                fx.link(fx.path(target), link);
                fx.jail(&project, "echo ran > ran")
                    .go()
                    .exits(78)
                    .stderr_says(&[path.trim_start_matches('~')]);
                assert!(!project.join("ran").exists(), "{config}: the command ran");
                assert!(!fx.exists("~/gone"), "{config}: a new folder");
            }
        }
    }

    // The skills folder of an agent file can be a link. It stays one, and the
    // jail opens nothing through it.
    let _ = fs::remove_dir_all(fx.path("~/links"));
    fx.link(fx.path("~/private/run"), "~/links/skills");
    fx.catalog(
        "agents/demo",
        "description = \"A demo\"\ncommand = \"demo\"\nskills = \"~/links/skills\"\n",
    );
    fx.config(&format!("agents = [\"demo\"]\n{open}"));
    let commands = [
        "echo a > ~/links/a",
        "test -L ~/links/skills",
        "cat ~/links/skills/key",
        "cat ~/private/run/key",
    ];
    assert_eq!(fx.can(&project, &commands), [true, true, false, false]);

    // Where a hidden path is a link, the place at its end is hidden too.
    let dots = fx.repository("~/Projects/dotfiles");
    fx.write(dots.join("foo/login"), &secret);
    fx.write(dots.join("foo/state/login"), &secret);
    fx.link(dots.join("foo/login"), "~/.foo/login");
    fx.link(dots.join("foo/state"), "~/.foo/state");
    for (list, place) in [
        ("show = [\"!~/.foo/login\"]", "login"),
        ("show = [\"!~/.foo/state/\"]", "state/login"),
    ] {
        fx.config(&format!("[jail]\n{list}\n"));
        let commands = [
            "cat ~/Projects/dotfiles/README.md".to_owned(),
            format!("grep planted- ~/Projects/dotfiles/foo/{place}"),
            format!("grep planted- ~/.foo/{place}"),
        ];
        let can = fx.can(&project, &commands.each_ref().map(String::as_str));
        assert_eq!(can, [true, false, false], "{list}");
    }
}

/// VERIFIES jail:read-only-inside-writable
#[test]
fn line_opens_no_part_of_a_protected_folder() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    let files = ["~/tree/run/f", "~/tree/run/sub/f"];
    for file in files {
        fx.write(file, "kept\n");
    }
    for (show, write) in [
        ("**/f", ""),
        ("**/sub/", ""),
        ("~/tree/run/*", ""),
        ("", "**/sub/"),
        ("", "**/f"),
        ("", "f"),
        ("", "~/tree/run/f"),
    ] {
        let line = |line: &str| match line {
            "" => String::new(),
            line => format!(", \"{line}\""),
        };
        fx.config(&format!(
            "[jail]\nshow = [\"~/tree/\"{}]\nwrite = [\"~/tree/\"{}]\n\
             protected = [\"~/tree/run\"]\n",
            line(show),
            line(write)
        ));
        let case = format!("show {show:?}, write {write:?}");
        let mut session = fx.session(&project);
        assert!(session.can("echo a > ~/tree/new"), "{case}");
        for file in files {
            assert!(session.can(&format!("grep -q kept {file}")), "{case}");
            for way in [
                format!("echo changed >> {file}"),
                format!("mv --no-copy -f ~/tree/new {file}"),
                format!("cp --remove-destination ~/tree/new {file}"),
                format!("echo new > {file}.new"),
            ] {
                assert!(!session.can(&way), "{case}: a command passed: {way}");
            }
            assert_eq!(fx.read(file), "kept\n", "{case}: {file}");
            assert!(!fx.exists(format!("{file}.new")), "{case}: {file}");
        }
    }

    // The program creates a missing folder, and no command puts something in it.
    for (number, line) in ["**/sub/", "**/f", "f"].iter().enumerate() {
        let folder = format!("~/tree/late-{number}");
        fx.config(&format!(
            "[jail]\nwrite = [\"~/tree/\", \"{line}\"]\nprotected = [\"{folder}\"]\n"
        ));
        let commands = [
            "echo a > ~/tree/new".to_owned(),
            format!("test -d {folder}"),
            format!("mkdir {folder}/sub"),
            format!("mkdir -p {folder}/sub && echo new > {folder}/sub/f"),
            format!("echo new > {folder}/f"),
        ];
        let can = fx.can(&project, &commands.each_ref().map(String::as_str));
        assert_eq!(can, [true, true, false, false, false], "{line}");
        let made = fs::read_dir(fx.path(&folder)).expect("the folder is on the host");
        assert_eq!(made.count(), 0, "{line}: something new in the folder");
    }
}

/// VERIFIES jail:read-only-inside-writable
#[test]
fn protected_folder_wins_over_each_opened_place() {
    // The main checkout and the place of a new worktree are in the folder.
    let fx = Fixture::new();
    let foo = fx.repository("~/Projects/g/foo");
    fx.git(&foo, &["worktree", "add", "-q", "-b", "out", "../../out"]);
    fx.config("[jail]\nprotected = [\"~/Projects/g\"]\n");
    let commands = [
        "echo a > ~/Projects/out/a",
        "echo a > ~/Projects/g/foo/a",
        "echo a > ~/Projects/g/foo/.git/a",
        "mkdir ~/Projects/g/new",
        "git worktree add ~/Projects/g/new",
    ];
    for start in [&foo, &fx.path("~/Projects/out")] {
        let can = fx.can(start, &commands);
        assert_eq!(can, [true, false, false, false, false], "{start:?}");
    }
    assert!(!fx.exists("~/Projects/g/new"), "a new worktree");

    // A tool file names a place in the folder. The program creates it.
    tool(&fx, "write = [\"~/.tool/\", \"~/.tool/kept/deep/\"]");
    fx.config("tools = [\"demo\"]\n[jail]\nprotected = [\"~/.tool/kept\"]\n");
    let commands = ["echo a > ~/.tool/a", "echo a > ~/.tool/kept/deep/a"];
    assert_eq!(fx.can(&foo, &commands), [true, false]);
    assert!(fx.path("~/.tool/kept/deep").is_dir(), "no folder");
}

/// VERIFIES jail:read-only-inside-writable
#[test]
fn protected_folder_shows_no_hidden_place() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    fx.write("~/tree/run/shut/key", &format!("{}\n", fx.secret("key")));
    fx.write("~/tree/run/open", "open\n");
    // The hidden place is in the protected folder, is that folder, or is above it.
    for (hidden, protected) in [
        ("~/tree/run/shut", "~/tree/run"),
        ("~/tree/run/shut", "~/tree/run/shut"),
        ("~/tree/run", "~/tree/run/shut"),
    ] {
        fx.config(&format!(
            "[jail]\nwrite = [\"~/tree/\"]\nshow = [\"!{hidden}/\"]\nprotected = [\"{protected}\"]\n"
        ));
        let commands = [
            "echo a > ~/tree/new",
            "grep -q open ~/tree/run/open",
            "grep -rq planted- ~/tree",
        ];
        let can = fx.can(&project, &commands);
        let shown = hidden != "~/tree/run";
        assert_eq!(can, [true, shown, false], "{hidden}, {protected}");
    }
}

/// VERIFIES jail:read-only-inside-writable
#[test]
fn link_to_a_folder_of_the_program_stops_the_start() {
    for link in ["~/.local/share", "~/.local/state"] {
        let fx = Fixture::new();
        let project = fx.repository("~/Projects/foo");
        fx.mkdir("~/.local");
        fx.link(fx.mkdir("~/other-disk"), link);
        fx.config("[jail]\nwrite = [\"~/*.log\"]\n");
        let outcome = fx.jail(&project, RUNS).go().exits(78).never_says(&[RAN]);
        let outcome = outcome.names_file_and_folder(&link[1..], "agents-bunker");
        // The user moves the real folder to the place of the link.
        outcome.stderr_says(&["who made", "session", "gateway", "move", "wildcard"]);
        fx.config("[jail]\nwrite = [\"~/logs/*.log\"]\n");
        fx.jail(&project, RUNS).go().exits(0).says(&[RAN]);
    }
}

/// VERIFIES jail:read-only-inside-writable
#[test]
fn message_on_a_changed_link_names_the_way_out() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    let run = "~/.local/state/foo/run";
    fx.mkdir("~/.local/state/foo");
    fx.write("~/private/key", &format!("{}\n", fx.secret("private")));
    fx.link(fx.path("~/private"), run);
    let stops = |start: Start<'_>| {
        let outcome = start.go().exits(78).never_says(&[RAN]);
        outcome.stderr_says(&["/.local/state/foo/run"])
    };
    let open = "[jail]\nwrite = [\"~/.local/state/foo/\"";
    for config in [
        format!("{open}]\nprotected = [\"{run}\"]\n"),
        format!("{open}, \"!{run}\"]\n"),
        format!("{open}]\nshow = [\"!{run}\"]\n"),
    ] {
        fx.config(&config);
        stops(fx.jail(&project, RUNS));
    }

    // Only the agent file opens the folder and names the link.
    fx.config("");
    let lists = |lists: &str| {
        let text = format!("description = \"A demo\"\ncommand = \"demo\"\n{lists}\n");
        fx.catalog("agents/demo", &text);
    };
    let start = || {
        let args = ["run", "--profile", "demo", "--", "sh", "-c", RUNS];
        fx.ab(&args).dir(&project)
    };
    for line in [format!("{run}/"), format!("{run}/key")] {
        lists(&format!(
            "write = [\"~/.local/state/foo/\"]\nshow = [\"{line}\"]"
        ));
        let outcome = stops(start());
        // The first way out is the real place in the line. The second one is to
        // open only the parts of the folder that do not hold the link.
        let line = line[1..].trim_end_matches('/');
        outcome.stderr_says(&[line, "/private", "part", "right place"]);
    }
    // Both ways work.
    lists("write = [\"~/.local/state/foo/\"]\nshow = [\"~/private/\"]");
    start().go().exits(0).says(&[RAN]);
    fx.mkdir("~/.local/state/foo/part");
    lists(&format!(
        "write = [\"~/.local/state/foo/part/\"]\nshow = [\"{run}/\"]"
    ));
    start().go().exits(0).says(&[RAN]);

    // For a login file, the way out is the agent file that names it, and not the
    // one that extends this file.
    fx.config("[jail]\nwrite = [\"~/.local/state/foo/\"]\n");
    let holder = |login: &str| {
        let text = "description = \"A demo\"\ncommand = \"holder\"\n";
        fx.catalog(
            "agents/holder",
            &format!("{text}login.files = [\"{login}\"]\n"),
        );
    };
    fx.catalog("agents/mine", "extends = \"holder\"\n");
    let start = || {
        let args = ["run", "--profile", "mine", "--", "sh", "-c", RUNS];
        fx.ab(&args).dir(&project)
    };
    holder(&format!("{run}/key"));
    let outcome = stops(start()).stderr_says(&["agents/holder", "/private/key"]);
    outcome.never_says(&["agents/mine"]);
    holder("~/private/key");
    start().go().exits(0).says(&[RAN]);
}

/// VERIFIES jail:read-only-inside-writable
#[test]
fn renamed_folder_hides_and_protects_as_before() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    let key = fx.write(
        "~/.tool/prod/keys/a.key",
        &format!("{}\n", fx.secret("key")),
    );
    fx.mkdir("~/.local/state/foo/a");
    tool(&fx, "write = [\"~/.tool/\"]");
    fx.config(
        "tools = [\"demo\"]\n[jail]\nwrite = [\"~/.tool/prod/\", \"~/.local/state/foo/\"]\n\
         show = [\"!*.key\"]\nprotected = [\"~/.local/state/foo/a/run\"]\n",
    );
    // The pattern acts in the folder of the configuration, and not in the one
    // above it, which only the tool file opens.
    let search = "grep -rls 'plante[d]-' ~/.tool || true";
    let nothing = (0, String::new());
    let mut session = fx.session(&project);
    assert!(session.can("echo a > ~/.local/state/foo/file"));
    fx.stays_in_place(&mut session, "~/.local/state/foo/a");
    assert!(!session.can("echo a > ~/.local/state/foo/a/run/file"));
    assert_eq!(session.run(search), nothing, "before the move");
    for (from, to) in [("prod/keys", "keys"), ("prod", "moved")] {
        session.run(&format!("mv ~/.tool/{from} ~/.tool/{to}"));
        assert_eq!(session.run(search), nothing, "{from}");
    }
    drop(session);
    assert_eq!(fx.session(&project).run(search), nothing, "the next one");
    assert!(key.exists(), "the key is in its place");

    // A line that leaves a path visible holds each folder above it.
    let hooks = fx.mkdir("demo/sub/hooks");
    let demo = fx.path("demo").display().to_string();
    fx.config(&format!(
        "[jail]\nwrite = [\"{demo}/\", \"!hooks\"]\nshow = [\"{demo}/sub/hooks/\"]\n"
    ));
    let mut session = fx.session(&project);
    assert!(session.can(&format!("echo a > {demo}/file")));
    fx.stays_in_place(&mut session, fx.path("demo/sub"));
    let write = format!("mkdir -p {demo}/sub/hooks && echo a > {demo}/sub/hooks/h");
    assert!(!session.can(&write), "a write of a new hook passed");
    assert!(!hooks.join("h").exists(), "the host has a new hook");
}

/// VERIFIES jail:read-only-inside-writable
#[test]
fn hidden_file_moves_into_no_folder_that_a_line_shows_again() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    let key = fx.write("~/tree/keys/a.key", &format!("{}\n", fx.secret("key")));
    fx.write("~/tree/testdata/d.key", "open\n");
    let search = "grep -rls 'plante[d]-' ~/tree || true";
    let nothing = (0, String::new());
    let moves = "mv --no-copy ~/tree/keys ~/tree/testdata/keys";
    let lists = |more: &str| {
        fx.config(&format!(
            "[jail]\nwrite = [\"~/tree/\"]\nshow = [\"!*.key\"{more}]\n"
        ));
    };

    lists(", \"testdata/\"");
    let mut session = fx.session(&project);
    assert!(session.can("grep -q open ~/tree/testdata/d.key"));
    assert!(session.can("echo a > ~/tree/testdata/new"));
    fx.stays_in_place(&mut session, "~/tree/keys");
    assert!(!session.can(moves), "the folder of the key moved");
    // Without the option, `mv` copies the empty file.
    session.run("mv ~/tree/keys ~/tree/testdata/keys");
    assert_eq!(session.run(search), nothing);
    drop(session);
    assert!(key.exists(), "the key is not in its place");
    assert_eq!(fx.session(&project).run(search), nothing, "the next one");
    let _ = fs::remove_dir_all(fx.path("~/tree/testdata/keys"));

    // With no such line, the key is hidden at each place.
    lists("");
    let mut session = fx.session(&project);
    assert!(session.can(moves), "the folder of the key did not move");
    assert_eq!(session.run(search), nothing, "after the move");
    drop(session);
    assert!(fx.exists("~/tree/testdata/keys/a.key") && !key.exists());
    assert_eq!(
        fx.session(&project).run(search),
        nothing,
        "at the new place"
    );
}

/// VERIFIES jail:links-stay-links
#[test]
fn line_that_opens_nothing_behind_a_link_is_named() {
    let fx = Fixture::new();
    let foo = fx.repository("~/Projects/foo");
    let bar = fx.repository("~/Projects/bar");
    fx.write("~/private/sub/file", "text\n");
    fx.mkdir("~/private/more");
    fx.write("~/Projects/other/sub/file", "text\n");
    for (name, target) in [
        ("deploy", "~/private"),
        ("other", "~/Projects/other"),
        ("own", "~/Projects/foo"),
        ("system", "/usr"),
    ] {
        fx.link(fx.path(target), bar.join(name));
    }
    fx.link(&bar, "~/.tool");
    fx.mkdir("~/state");
    // Each line of stderr that names a link of the neighbor.
    let notices = |user: bool, show: &str, write: &str| {
        let lists = format!("show = [{show}]\nwrite = [{write}]\n");
        if user {
            fx.config(&format!("[jail]\n{lists}"));
        } else {
            tool(&fx, &lists);
            fx.config("tools = [\"demo\"]\n");
        }
        let outcome = fx.jail(&foo, RUNS).go().exits(0);
        assert_eq!(outcome.stdout, format!("{RAN}\n"), "{lists}");
        let lines = outcome.stderr.lines();
        let named = [
            "/bar/deploy",
            "/bar/other",
            "/bar/own",
            "/bar/system",
            "/.tool/",
        ];
        lines
            .filter(|line| named.iter().any(|name| line.contains(name)))
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    // The line, the link, and the real place.
    let sub = ("Projects/bar/deploy/sub", "bar/deploy", "/private/sub");
    let far = (".tool/deploy/sub", "/deploy", "/private/sub");
    let other = ("Projects/bar/other/sub", "bar/other", "/Projects/other/sub");
    let (none, open) = ("", "\"~/private/\"");
    for user in [true, false] {
        for ((path, link, place), show, write) in [
            (sub, "\"~/Projects/bar/deploy/sub/\"", none),
            (sub, none, "\"~/Projects/bar/deploy/sub/\""),
            (far, "\"~/.tool/deploy/sub/\"", none),
            // The session can only read the real place.
            (sub, open, "\"~/Projects/bar/deploy/sub/\""),
            (other, none, "\"~/Projects/bar/other/sub/\""),
        ] {
            let case = format!("user: {user}, show: {show}, write: {write}");
            let lines = notices(user, show, write);
            assert_eq!(lines.len(), 1, "{case}: {lines:?}");
            assert!(lines[0].contains(path), "{case}: no path: {lines:?}");
            assert!(lines[0].contains(place), "{case}: no real place: {lines:?}");
            // The link stands apart from the path.
            let rest = lines[0].replace(path, "");
            assert!(rest.contains(link), "{case}: no link: {lines:?}");
        }
        for (show, write) in [
            // A line with a wildcard, and one that closes.
            ("\"~/Projects/bar/deploy/su*/\"", none),
            ("\"~/Projects/*/deploy/sub/\"", none),
            (none, "\"~/Projects/bar/deploy/su*/\""),
            ("\"!~/Projects/bar/deploy/sub/\"", none),
            // The session has the real place with the access of the line.
            ("\"~/private/\", \"~/Projects/bar/deploy/sub/\"", none),
            ("\"~/Projects/bar/deploy/sub/\"", open),
            (none, "\"~/private/\", \"~/Projects/bar/deploy/sub/\""),
            ("\"~/Projects/bar/other/sub/\"", none),
            ("\"~/Projects/bar/system/bin/\"", none),
            (none, "\"~/Projects/bar/own/\""),
        ] {
            let lines = notices(user, show, write);
            assert!(lines.is_empty(), "{user}, {show}, {write}: {lines:?}");
        }
    }

    // Each such line has its own message.
    let both = "\"~/Projects/bar/deploy/sub/\", \"~/Projects/bar/deploy/more\"";
    assert_eq!(notices(true, both, none).len(), 2);
}

/// Starts an agent with more lines in its file, in a project beside one with the
/// link `deploy` to a private folder. A command reads and writes behind the link,
/// and nothing of the host is read or changed there.
#[track_caller]
fn start_beside_a_link(more: &str) -> Outcome {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/b");
    let secret = format!("{}\n", fx.secret("login"));
    fx.write("~/private/login", &secret);
    fx.link(fx.path("~/private"), "~/Projects/a/deploy");
    let agent = "description = \"An agent\"\ncommand = \"sh\"\n";
    fx.catalog("agents/sh", &format!("{agent}{more}"));
    let host = || {
        let mut state = fx.home_state();
        state.retain(|path, _| path.starts_with(fx.path("~/private")));
        state
    };
    let before = host();
    let script = format!(
        "{RUNS}; cd ~/Projects/a/deploy; mkdir -p data
         for name in login client.toml data/a; do cat $name; echo new > $name; done; true"
    );
    // The output holds no secret, or this fails.
    let outcome = fx.jail(&project, &script).go();
    assert_eq!(host(), before, "{more}");
    outcome
}

/// Requires one line on stderr with the path, the link, and the real place.
#[track_caller]
fn names_the_place_behind_the_link(outcome: &Outcome, name: &str) {
    let (path, place) = (format!("a/deploy/{name}"), format!("/private/{name}"));
    let names = |line: &str| {
        let rest = line.replace(&path, "");
        line.contains(&path) && line.contains(&place) && rest.contains("a/deploy")
    };
    assert!(outcome.stderr.lines().any(names), "{name}: {outcome:#?}");
}

/// VERIFIES jail:links-stay-links
#[test]
fn login_and_client_file_behind_a_link_open_nothing() {
    let outcome = start_beside_a_link(
        "login = { files = [\"~/Projects/a/deploy/login\"], visible_reason = \"The agent renews it\" }\n\
         session_files = [{ path = \"~/Projects/a/deploy/client.toml\", content = \"a = 1\\n\" }]\n",
    );
    let outcome = outcome.exits(0).says(&[RAN]);
    names_the_place_behind_the_link(&outcome, "login");
}

/// VERIFIES jail:links-stay-links
#[test]
fn folder_of_the_sessions_has_no_place_in_a_project() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/b");
    fx.mkdir("~/private");
    fx.link(fx.path("~/private"), "~/Projects/a/deploy");
    fx.link(fx.mkdir("~/Projects/c/foo"), "~/.foo");
    let host = fx.home_state();
    let run = ["run", "--", "sh", "-c", RUNS];
    let profile = ["run", "--profile", "keyed", "--", "sh", "-c", RUNS];
    // The key, the link on its way, and its real place.
    for (key, link, place) in [
        (
            "~/Projects/a/deploy/data",
            "/Projects/a/deploy",
            "/private/data",
        ),
        ("~/.foo", "/.foo", "/Projects/c/foo"),
        ("~/Projects/c/bar", "", "/Projects/c/bar"),
    ] {
        fx.catalog(
            "agents/keyed",
            &format!("description = \"An agent\"\ncommand = \"keyed\"\nsession.folders = {{ \"{key}\" = \"data\" }}\n"),
        );
        // The agent starts, or it is listed.
        for (config, args) in [("", &profile[..]), ("agents = [\"keyed\"]\n", &run)] {
            fx.config(config);
            let outcome = fx.ab(args).dir(&project).go().exits(78).never_says(&[RAN]);
            outcome.stderr_says(&["keyed", &key[1..], link, place, "outside"]);
        }
        // An agent file that is not in use stops nothing.
        fx.config("");
        fx.ab(&run).dir(&project).go().exits(0).says(&[RAN]);
    }
    let mut after = fx.home_state();
    after.retain(|path, _| {
        ["~/Projects/a", "~/Projects/c", "~/private", "~/.foo"]
            .iter()
            .any(|root| path.starts_with(fx.path(root)))
    });
    for (path, state) in after {
        assert_eq!(host.get(&path), Some(&state), "{}", path.display());
    }
}

/// VERIFIES jail:links-stay-links
#[test]
fn link_that_no_session_can_change_opens_its_place() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    let disk = fx.mkdir("disk/foo");
    let write = |path: &str, name: &str, passes: bool| {
        let commands = [
            format!("cat {path}/old"),
            format!("echo new > {path}/{name}"),
        ];
        fx.write(disk.join("old"), "old\n");
        let can = fx.can(&project, &commands.each_ref().map(String::as_str));
        assert_eq!(can, [true, passes], "{path}");
        assert_eq!(disk.join(name).exists(), passes, "{path}/{name}");
    };

    // The path is a link, a folder above it is one, or a link leads to a link.
    fx.link(&disk, "~/.cache/foo");
    fx.link(fx.path("disk"), "~/way");
    fx.link(fx.path("~/.cache/foo"), "~/twice");
    for (index, path) in ["~/.cache/foo", "~/way/foo", "~/twice"].iter().enumerate() {
        fx.config(&format!("[jail]\nwrite = [\"{path}/\"]\n"));
        write(path, &format!("listed-{index}"), true);
    }

    // The same holds for a folder that a variable names, with each access.
    fx.set_env("TOOL_DIR", fx.path("~/.cache/foo"));
    for (list, passes) in [("write", true), ("show", false)] {
        fx.config(&format!("[jail]\n{list} = [\"$TOOL_DIR/\"]\n"));
        write("\"$TOOL_DIR\"", list, passes);
    }
}

/// VERIFIES jail:user-extends-the-layout
/// VERIFIES jail:links-stay-links
/// VERIFIES jail:read-only-inside-writable
#[test]
fn line_of_show_opens_nothing_behind_a_link_in_the_projects() {
    let fx = Fixture::new();
    let foo = fx.repository("~/Projects/foo");
    let bar = fx.repository("~/Projects/bar");
    let text = format!("{}\n", fx.secret("private"));
    for file in ["config", "sub/config", "other"] {
        fx.write(format!("~/private/{file}"), &text);
    }
    fx.write("~/shown/file", "text\n");
    fx.link(fx.path("~/private"), bar.join("deploy"));
    fx.write(bar.join("real/sub/config"), &text);
    fx.link(&bar, "~/.tool");
    let by_each_path = |file: &str| {
        ["~/Projects/bar/deploy", "~/private"]
            .map(|folder| format!("grep planted- {folder}/{file}"))
    };
    for user in [true, false] {
        let show = |lines: &str| {
            let lines = format!("show = [\"~/shown/\", {lines}]\n");
            if user {
                fx.config(&format!("[jail]\n{lines}"));
            } else {
                tool(&fx, &lines);
                fx.config("tools = [\"demo\"]\n");
            }
        };
        for (line, file) in [("config", "config"), ("sub/", "sub/config")] {
            let case = format!("{line}, user: {user}");
            show(&format!("\"~/Projects/bar/deploy/{line}\""));
            let [link, place] = by_each_path(file);
            // The first command shows that the list is in use.
            let can = fx.can(&foo, &["cat ~/shown/file", &link, &place]);
            assert_eq!(can, [true, false, false], "{case}");
            // This session can change the link.
            let outcome = fx.jail(&bar, RUNS).go().exits(78).never_says(&[RAN]);
            outcome.stderr_says(&["/Projects/bar/deploy"]);
        }

        // The line starts outside the projects, and its first link stays open.
        for (folder, opens) in [("deploy", false), ("real", true)] {
            show(&format!("\"~/.tool/{folder}/sub/\""));
            let read = format!("grep planted- ~/.tool/{folder}/sub/config");
            let can = fx.can(
                &foo,
                &["cat ~/shown/file", &read, &by_each_path("sub/config")[1]],
            );
            assert_eq!(can, [true, opens, false], "{folder}, user: {user}");
        }

        // The line still keeps the file read-only, where another line opens its place.
        for (line, writes) in [("other", true), ("config", false)] {
            show(&format!(
                "\"~/Projects/bar/deploy/{line}\"]\nwrite = [\"~/private/\""
            ));
            let can = fx.can(&foo, &["echo '# text' >> ~/private/config"]);
            assert_eq!(can, [writes], "{line}, user: {user}");
        }

        // A line that closes acts behind the link, where another line opens the place.
        let commands = [by_each_path("config"), by_each_path("other")].concat();
        let commands: Vec<&str> = commands.iter().map(String::as_str).collect();
        for (closes, sees) in [("", true), (", \"!~/Projects/bar/deploy/config\"", false)] {
            show(&format!("\"~/private/\"{closes}"));
            let can = fx.can(&foo, &commands);
            assert_eq!(can, [sees, sees, true, true], "{closes}, user: {user}");
        }
    }
}

/// VERIFIES jail:read-only-inside-writable
#[test]
fn link_that_a_session_can_change_stops_the_start() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    fx.write("~/private/run/key", &format!("{}\n", fx.secret("private")));
    fx.mkdir("~/open");
    let target = fx.path("~/private");
    // A place that a list opens, and one in the repository of the session.
    for place in ["~/open", "~/Projects/foo"] {
        fx.link(&target, format!("{place}/link"));
        fx.link(fx.path("~/gone"), format!("{place}/none"));
        for (number, behind) in ["link", "link/run", "none"].iter().enumerate() {
            // The first link stands where no session can change it.
            let safe = format!("~/safe-{number}");
            fx.link(fx.path(format!("{place}/{behind}")), &safe);
            // This link leads to the first one.
            let twice = format!("~/twice-{number}");
            fx.link(fx.path(&safe), &twice);
            for path in [&safe, &twice] {
                for (list, value) in [
                    ("write = [\"~/open/\", ", format!("\"{path}\"]")),
                    ("write = [\"~/open/\", ", "\"$TOOL_DIR/\"]".to_owned()),
                    ("write = [\"~/open/\"]\nshow = [", format!("\"!{path}\"]")),
                ] {
                    fx.config(&format!("[jail]\n{list}{value}\n"));
                    let case = format!("{path} to {place}/{behind}: {list}{value}");
                    let outcome = fx
                        .jail(&project, "echo ran > ran")
                        .env("TOOL_DIR", fx.path(path))
                        .go();
                    assert!(!project.join("ran").exists(), "{case}: the command ran");
                    assert_eq!(outcome.code, 78, "{case}: {outcome:#?}");
                    // The message can name the listed path or the link in it.
                    let inner = format!("{place}/{behind}");
                    let names = [path.as_str(), &safe, &inner, inner.trim_end_matches("/run")];
                    assert!(
                        names
                            .iter()
                            .any(|name| outcome.stderr.contains(name.trim_start_matches('~'))),
                        "{case}: no path: {outcome:#?}"
                    );
                    assert!(!fx.exists("~/gone"), "{case}: a new folder");
                }
            }
        }
    }
}

/// The paths of the home folder of the host.
fn home_paths(fx: &Fixture) -> Vec<PathBuf> {
    fx.home_state().into_keys().collect()
}

/// VERIFIES jail:read-only-inside-writable
#[test]
fn missing_place_that_a_session_can_write_stops_the_start() {
    let start = |fx: &Fixture, folder: &Path| fx.jail(folder, RUNS).go();
    // Stops with the name of the place, and creates neither this place nor a git
    // path. An empty hidden folder of an agent can be new.
    let stops = |fx: &Fixture, folder: &Path, says: &[&str]| {
        let before = home_paths(fx);
        let outcome = start(fx, folder).exits(78).never_says(&[RAN]);
        let mut outcome = outcome.stderr_says(says);
        // The message can use its own words for the kind of the missing path.
        for (kind, other) in [("file", "folder"), ("folder", "file")] {
            if says.contains(&kind) {
                let named = format!("the {other} {}", fx.home.display());
                let empty = format!("empty {other}");
                outcome = outcome
                    .stderr_says(&["empty"])
                    .never_says(&[&empty, &named]);
            }
        }
        let mut new = home_paths(fx);
        new.retain(|path| !before.contains(path));
        let wrong = new.iter().find(|path| {
            path.ends_with(".config/agents-bunker")
                || [".gitconfig", "git", "missing"]
                    .iter()
                    .any(|name| path.iter().any(|part| part == *name))
        });
        assert_eq!(wrong, None, "{says:?}: a new path");
    };
    // A user with no git settings. The first start makes the folders of the
    // program itself.
    let bare = || {
        let fx = Fixture::new();
        let dots = fx.repository("~/Projects/dotfiles");
        fx.repository("~/Projects/other");
        fs::remove_file(fx.path("~/.gitconfig")).expect("no settings");
        fs::remove_dir_all(fx.path("~/.config/git")).expect("no git folder");
        start(&fx, &dots).exits(0);
        (fx, dots)
    };

    // The private home folder is no place of the host. The open one is.
    let (fx, dots) = bare();
    let before = home_paths(&fx);
    start(&fx, &dots).exits(0);
    assert_eq!(home_paths(&fx), before);
    fx.config("[jail]\nwrite = [\"~/\"]\n");
    stops(&fx, &dots, &["/.gitconfig"]);
    fx.config("[jail]\nwrite = [\"{home}/\"]\n");
    fx.write("~/.gitconfig", "");
    stops(&fx, &dots, &["/.config/git", "folder"]);
    fs::remove_file(fx.path("~/.gitconfig")).expect("no settings");
    fx.mkdir("~/.config/git");
    stops(&fx, &dots, &["/.gitconfig", "file"]);

    // A link above the git folder leads into the repository of the session.
    let (fx, dots) = bare();
    fs::rename(fx.path("~/.config"), dots.join("config")).expect("a moved folder");
    fx.link(dots.join("config"), "~/.config");
    let other = fx.path("~/Projects/other");
    start(&fx, &other).exits(0);
    stops(&fx, &dots, &["/.config/git", "folder"]);
    fx.mkdir("~/.config/git");
    start(&fx, &dots).exits(0);

    // A link to nothing there, also behind a link that no session can change.
    for (path, kind) in [
        ("~/.gitconfig", "file"),
        ("~/.config/git", "folder"),
        ("~/.config/git/config", "file"),
        ("~/.config/git/ignore", "file"),
        ("~/.config/git/attributes", "file"),
        ("~/.config/git/hooks", "folder"),
        ("~/.config/git/allowed_signers", "file"),
    ] {
        for steps in [1, 2] {
            let (fx, dots) = bare();
            let mut target = dots.join("missing");
            if steps == 2 {
                target = fx.link(target, "store/link");
            }
            fx.link(target, path);
            stops(&fx, &dots, &[&path[1..], kind]);
            let place = dots.join("missing");
            if kind == "file" {
                fx.write(place, "");
            } else {
                fx.mkdir(place);
            }
            start(&fx, &dots).exits(0);
        }
    }

    // The folder of the configuration, where the file is in another one.
    let (fx, dots) = bare();
    fx.mkdir("~/.config/git");
    let file = fx.write(
        "elsewhere.toml",
        "version = 1\njail.write = [\"~/.config/\"]\n",
    );
    fs::remove_dir_all(fx.path("~/.config/agents-bunker")).expect("no folder");
    fx.set_env("AGENTS_BUNKER_CONFIG_FILE", file);
    stops(&fx, &dots, &["/.config/agents-bunker"]);
}

/// VERIFIES jail:read-only-inside-writable
/// VERIFIES jail:links-stay-links
#[test]
fn linked_git_file_stays_in_a_writable_configuration_folder() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    fs::remove_file(fx.path("~/.config/git/credentials")).expect("no login of git");
    let store = fx.write("store/config", "[alias]\n\tst = status\n");
    let link = fx.link(&store, "~/.config/git/config");
    let other = fx.write("other", "[alias]\n\tst = push\n");
    fx.config("[jail]\nwrite = [\"~/.config/\"]\n");

    // The git folder is closed for writing, so no command can change the link, and
    // it stops nothing.
    let mut session = fx.session(&project);
    assert!(
        session.can("echo a > ~/.config/new"),
        "the folder is closed"
    );
    let value = (0, "status\n".to_owned());
    assert_eq!(session.run("git config alias.st"), value);
    fx.stays_in_place(&mut session, "~/.config/git");
    for way in [
        format!("ln -sfn '{}' ~/.config/git/config", other.display()),
        "rm -f ~/.config/git/config".to_owned(),
        "echo '[user]' >> ~/.config/git/config".to_owned(),
        "rm -rf ~/.config/git".to_owned(),
    ] {
        session.run(&way);
        assert_eq!(fs::read_link(&link).expect("the link"), store, "{way}");
        assert_eq!(fx.read(&store), "[alias]\n\tst = status\n", "{way}");
    }
    drop(session);

    // A link to nothing in the opened folder still stops the start.
    fx.link(fx.path("~/.config/none"), "~/.config/git/ignore");
    let outcome = fx.jail(&project, RUNS).go().exits(78).never_says(&[RAN]);
    outcome.stderr_says(&["/.config/git/ignore", "empty", "file"]);
    assert!(!fx.exists("~/.config/none"), "a new file");
}

/// VERIFIES jail:read-only-inside-writable
/// VERIFIES tokens:secret-file-is-hidden-in-the-jail
#[test]
fn git_settings_in_the_repository_of_the_session_stay() {
    let fx = Fixture::new();
    let dots = fx.repository("~/Projects/dotfiles");
    fs::remove_dir_all(fx.path("~/.config/git")).expect("no git folder");
    let settings = fx.read("~/.gitconfig");
    for (path, text) in [
        ("gitconfig", settings.as_str()),
        ("sub/git/config", "[alias]\n\tst = status\n"),
        ("sub/git/work.inc", "[alias]\n\tco = checkout\n"),
        ("ignore-work", "*.tmp\n"),
    ] {
        fx.write(dots.join(path), text);
    }
    fx.link("../../ignore-work", dots.join("sub/git/ignore"));
    fx.git(&dots, &["add", "gitconfig", "sub", "ignore-work"]);
    fx.git(&dots, &["commit", "-q", "-m", "settings"]);
    fx.link(dots.join("gitconfig"), "~/.gitconfig");
    fx.link(dots.join("sub/git"), "~/.config/git");
    let files = [
        "gitconfig",
        "sub/git/config",
        "sub/git/work.inc",
        "ignore-work",
    ];
    let texts = || files.map(|file| fx.read(dots.join(file)));
    let before = texts();

    let mut session = fx.session(&dots);
    let status = (0, String::new());
    assert_eq!(session.run("git status --short"), status);
    assert!(session.can("echo a > new && rm new"), "no write passes");
    let name = (0, "Ada Tester\nstatus\n".to_owned());
    assert_eq!(
        session.run("git config user.name; git config alias.st"),
        name
    );
    assert!(session.can("grep -q checkout ~/.config/git/work.inc"));
    for file in files {
        for way in [
            format!("echo >> {file}"),
            format!("mv --no-copy {file} moved"),
            format!("rm -f {file}"),
            format!("echo > new-file && mv --no-copy -f new-file {file}"),
        ] {
            assert!(!session.can(&way), "a command passed: {way}");
        }
    }
    for path in [
        "~/.gitconfig",
        "~/.config/git/config",
        "~/.config/git/ignore",
    ] {
        assert!(!session.can(&format!("echo >> {path}")), "{path}");
    }
    for new in [
        "attributes",
        "allowed_signers",
        "hooks/post-checkout",
        "other",
    ] {
        let way = format!("cd sub/git && mkdir -p $(dirname {new}) && echo > {new}");
        assert!(!session.can(&way), "a command passed: {way}");
        assert!(!dots.join("sub/git").join(new).exists(), "{new}");
    }
    for folder in ["sub/git", "sub"] {
        fx.stays_in_place(&mut session, dots.join(folder));
        assert!(!session.can(&format!("rm -rf {folder}")), "{folder}");
    }
    // The probe of the writes left one file of its own.
    session.run("rm -f new-file");
    assert_eq!(session.run("git status --short"), status);
    assert_eq!(texts(), before);
}

/// VERIFIES tokens:secret-file-is-hidden-in-the-jail
/// VERIFIES write-set:session-writes-its-repository
#[test]
fn git_settings_change_in_a_linked_worktree() {
    // The git folder in the repository, and whether a session can commit there.
    // Where it is the root of the repository, its `.git` is closed too.
    for (place, commits) in [("sub/git", true), ("", false)] {
        let fx = Fixture::new();
        let dots = fx.repository("~/Projects/dotfiles");
        fs::remove_dir_all(fx.path("~/.config/git")).expect("no git folder");
        let settings = "[user]\n\tnickname = Planted\n";
        let file = Path::new(place).join("config");
        let main = fx.write(dots.join(&file), settings);
        fx.git(&dots, &["add", "."]);
        fx.git(&dots, &["commit", "-q", "-m", "settings"]);
        fx.git(&dots, &["worktree", "add", "-q", "-b", "edit", "../edit"]);
        fx.link(dots.join(place), "~/.config/git");
        let edit = fx.path("~/Projects/edit");
        let file = file.display();
        for start in [&edit, &dots] {
            let case = format!("{place:?}, {}", start.display());
            let commands = [
                "test \"$(git config user.nickname)\" = Planted".to_owned(),
                format!("echo '# new' >> ~/Projects/dotfiles/{file}"),
                format!("echo '# new' >> ~/Projects/edit/{file}"),
                "git -C ~/Projects/edit commit -q -a -m change".to_owned(),
            ];
            let can = fx.can(start, &commands.each_ref().map(String::as_str));
            assert_eq!([can[0], can[1], can[3]], [true, false, commits], "{case}");
            assert!(can[2] || !commits, "{case}: no edit in the worktree");
            assert_eq!(fx.read(&main), settings, "{case}");
            let last = fx.git(&dots, &["log", "-1", "--format=%s", "edit"]);
            assert_eq!(last == "change", commits, "{case}");
        }
    }
}

/// VERIFIES jail:read-only-inside-writable
#[test]
fn protected_file_stays_after_a_rename_above_it() {
    let fx = Fixture::new();
    let dots = fx.repository("~/Projects/dotfiles");
    let settings = fx.write("~/.config/git/config", "[alias]\n\tst = status\n");
    let real = fx.write(dots.join("conf/deep/config.toml"), &fx.read(CONFIG));
    fx.link(&real, CONFIG);
    let open = "version = 1\n[jail]\nwrite = [\"~/tree/\", \"!~/tree/a/b/list/\"]\n";
    let list = "protected = [\"~/tree/a/b/run\"]\n";
    fx.write(&real, &format!("{open}{list}"));
    let kept =
        ["list/kept", "run/kept"].map(|file| fx.write(format!("~/tree/a/b/{file}"), "kept\n"));

    // A folder to rename, and the path of the file in it.
    let cases = [
        ("~/tree/a", "b/list/kept", &kept[0]),
        ("~/tree/a", "b/run/kept", &kept[1]),
        ("~/tree/a/b", "list/kept", &kept[0]),
        ("~/tree/a/b", "run/kept", &kept[1]),
        ("~/Projects/dotfiles/conf", "deep/config.toml", &real),
        ("~/Projects/dotfiles/conf/deep", "config.toml", &real),
        // The home folder is private, so these renames can pass.
        ("~/.config", "git/config", &settings),
        ("~/.config/git", "config", &settings),
    ];
    for (folder, file, host) in cases {
        let text = fx.read(host);
        let mut session = fx.session(&dots);
        let moved = format!("{folder}-moved");
        let private = folder.starts_with("~/.config");
        let renamed = session.can(&format!("mv --no-copy -T {folder} {moved}"));
        assert!(private || !renamed, "a rename of {folder} passed");
        for place in [folder, &moved] {
            for way in [
                "echo changed >> FILE",
                "echo new > FILE.new && mv -f FILE.new FILE",
                "rm -f FILE",
            ] {
                session.run(&way.replace("FILE", &format!("{place}/{file}")));
                assert!(host.exists(), "{place}/{file}: gone after {way}");
                assert_eq!(fx.read(host), text, "{place}/{file}: after {way}");
            }
        }
    }
}

/// VERIFIES jail:variables-can-name-folders
#[test]
fn variables_can_name_folders() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    fx.config("[jail]\nshow = [\"{bin}/\"]\n");
    fx.catalog(
        "agents/demo",
        "description = \"A demo\"\ncommand = \"demo\"\nwrite = [\"$DEMO_HOME/\"]\n",
    );
    fx.script(
        "bin/demo",
        "#!/bin/sh\necho kept > \"${DEMO_HOME:-/tmp}/note\" && echo done\n",
    );
    let state = fx.mkdir("srv/state/7");

    let agent = || fx.ab(&["run", "--", "demo"]).dir(&project);
    assert_eq!(
        agent().env("DEMO_HOME", &state).go().exits(0).stdout,
        "done\n"
    );
    assert_eq!(fx.read(state.join("note")), "kept\n");
    assert_eq!(agent().go().exits(0).stdout, "done\n");

    // A relative value and one that climbs count for no list, also where a line
    // closes the folder. One folder of each kind exists, and one does not.
    fx.mkdir(project.join("docs"));
    fx.mkdir("srv/private");
    let climbs = |name: &str| fx.path("srv/state/..").join(name).display().to_string();
    for list in [
        "write = [\"$TOOL_DIR/\"]",
        "show = [\"$TOOL_DIR/\"]",
        "show = [\"!$TOOL_DIR/\"]",
    ] {
        fx.config(&format!("[jail]\n{list}\n"));
        let with = |value: &str| fx.jail(&project, RUNS).env("TOOL_DIR", value).go();
        with(state.to_str().unwrap()).exits(0);
        with("").exits(0);
        for value in ["docs", "none", &climbs("private"), &climbs("none")] {
            let outcome = with(value).exits(78).never_says(&[RAN]);
            outcome.stderr_says(&["TOOL_DIR"]);
        }
    }
}

/// VERIFIES jail:variables-can-name-folders
/// VERIFIES config:plain-files-on-standard-paths
#[test]
fn standard_folders_have_defaults() {
    let folders = [
        ("XDG_CONFIG_HOME", "~/.config"),
        ("XDG_DATA_HOME", "~/.local/share"),
        ("XDG_STATE_HOME", "~/.local/state"),
        ("XDG_CACHE_HOME", "~/.cache"),
    ];
    for (name, folder) in folders {
        let fx = Fixture::new();
        let project = fx.repository("~/Projects/foo");
        let config = format!("[jail]\nshow = [\"${name}/one/\"]\n");
        fx.config(&config);
        let other = fx.mkdir("other");
        fx.write(
            other.join("agents-bunker/config.toml"),
            &format!("version = 1\n{config}"),
        );
        fx.write(format!("{folder}/one/note"), "of the default\n");
        fx.write(other.join("one/note"), "of the caller\n");
        // A relative value could name this folder.
        fx.write(
            project.join("near/agents-bunker/config.toml"),
            "version = 1\n",
        );
        let script = format!(
            "cat {folder}/one/note {}/one/note 2>/dev/null; true",
            other.display()
        );
        let start = || fx.jail(&project, &script);

        for (case, start) in [
            ("unset", start().without(name)),
            ("empty", start().env(name, "")),
        ] {
            let shown = start.go().exits(0).stdout;
            assert_eq!(shown, "of the default\n", "{name}: {case}");
        }
        let shown = start().env(name, &other).go().exits(0).stdout;
        assert_eq!(shown, "of the caller\n", "{name}");
        let start = fx.jail(&project, RUNS).env(name, "near");
        let outcome = start.go().exits(78).never_says(&[RAN]);
        outcome.stderr_says(&[name]);
    }
}

/// VERIFIES jail:variables-can-name-folders
#[test]
fn only_the_caller_names_a_writable_folder() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    let [mine, other] = ["mine", "other"].map(|name| fx.mkdir(format!("srv/{name}")));
    let missing = fx.path("srv/none");
    let [mine_name, other_name, missing_name] =
        [&mine, &other, &missing].map(|path| path.display().to_string());

    // A value of the configuration never opens a folder for writing.
    let write = format!("echo a > {other_name}/a; echo a > {mine_name}/a; true");
    for table in ["jail", "projects.\"~/Projects/foo\""] {
        fx.config(&format!(
            "jail.write = [\"$TOOL_DIR/\"]\n[{table}.env]\nTOOL_DIR = \"{other_name}\"\n"
        ));
        fx.jail(&project, &write).go();
        assert!(
            !mine.join("a").exists(),
            "{table}: a folder that no value names"
        );
        let start = fx.jail(&project, &write).env("TOOL_DIR", &mine).go();
        start.exits(0);
        assert_eq!(fx.read(mine.join("a")), "a\n", "{table}");
        fs::remove_file(mine.join("a")).expect("the file goes");
        assert!(!other.join("a").exists(), "{table}: a write passed");

        // The same holds for a folder that a line shows.
        fx.write(mine.join("name"), "mine\n");
        fx.write(other.join("name"), "other\n");
        fx.config(&format!(
            "jail.show = [\"$TOOL_DIR/\"]\n[{table}.env]\nTOOL_DIR = \"{other_name}\"\n"
        ));
        let read = format!("cat {other_name}/name {mine_name}/name 2>/dev/null; true");
        let unset = fx.jail(&project, &read).go().exits(0);
        assert_eq!(unset.stdout, "", "{table}");
        let start = fx.jail(&project, &read).env("TOOL_DIR", &mine);
        assert_eq!(start.go().exits(0).stdout, "mine\n", "{table}");
    }

    // A missing folder stops the start with the variable and its value. Another
    // variable stays out of each message.
    for list in ["write", "show"] {
        fx.config(&format!("[jail]\n{list} = [\"$TOOL_DIR/\"]\n"));
        let start = fx.jail(&project, RUNS).env("TOOL_DIR", &missing);
        let outcome = start.env("OTHER_DIR", "/kept/apart").go().exits(70);
        outcome
            .stderr_says(&["TOOL_DIR", &missing_name])
            .never_says(&[RAN, "/kept/apart"]);
        let climbs = format!("{mine_name}/../other");
        let outcome = fx.jail(&project, RUNS).env("TOOL_DIR", climbs).go();
        outcome
            .exits(78)
            .stderr_says(&["TOOL_DIR"])
            .never_says(&[RAN]);
    }
}

/// Writes a tool file with the lists, for a configuration that names the tool.
fn tool(fx: &Fixture, lists: &str) {
    let text = format!("description = \"A tool\"\nkind = \"tool\"\n{lists}\n");
    fx.catalog("tools/demo", &text);
}

/// VERIFIES jail:user-extends-the-layout
/// VERIFIES jail:missing-path-is-handled-by-its-kind
#[test]
fn hidden_folder_holds_only_what_a_later_line_opens() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    fx.write("~/.demo/login.json", &fx.secret("login"));
    fx.write("~/.demo/history/old", "old\n");
    fx.write("~/.demo/settings.json", "set\n");
    fx.write("~/.demo/log", "old\n");
    fx.config(
        "[jail]\nshow = [\"!~/.demo/\", \"~/.demo/history/\", \"~/.demo/settings.json\", \"~/.demo/log\"]\n\
         write = [\"~/.demo/history/\", \"~/.demo/log\"]\n",
    );

    let script = "ls -A ~/.demo; cat ~/.demo/history/old; echo new > ~/.demo/history/new; echo x > ~/.demo/other";
    let outcome = fx.jail(&project, script).go().exits(0);
    assert_eq!(outcome.stdout, "history\nlog\nsettings.json\nold\n");
    assert_eq!(fx.read("~/.demo/history/new"), "new\n");
    assert!(
        !fx.exists("~/.demo/other"),
        "the hidden folder is not private"
    );
    let commands = [
        "grep -q set ~/.demo/settings.json",
        "echo x >> ~/.demo/settings.json",
        "echo new >> ~/.demo/log",
        "cat ~/.demo/login.json",
    ];
    assert_eq!(fx.can(&project, &commands), [true, false, true, false]);
    assert_eq!(fx.read("~/.demo/settings.json"), "set\n");
    assert_eq!(fx.read("~/.demo/log"), "old\nnew\n");

    // The same holds for the lines of a tool file in each kind of parent, also
    // while the host changes the folder during the session.
    for (list, parent) in [
        ("", "~"),
        ("[jail]\nwrite = [\"~/opened/\"]\n", "~/opened"),
        ("[jail]\nshow = [\"~/shown/\"]\n", "~/shown"),
    ] {
        fx.write(format!("{parent}/now/login.json"), &fx.secret("login"));
        fx.write(format!("{parent}/now/history/old"), "old\n");
        let later = fx.path(format!("{parent}/later"));
        tool(
            &fx,
            &format!(
                "show = [\"!{parent}/now/\", \"{parent}/now/history/\", \"!{parent}/later/\"]\n\
                 write = [\"{parent}/now/history/\"]"
            ),
        );
        fx.config(&format!("tools = [\"demo\"]\n{list}"));
        let mut session = fx.session(&project);
        // The program made the missing folder where the session sees the folder
        // above it, and a later login in it stays hidden.
        assert_eq!(later.exists(), parent != "~", "{parent}");
        fx.write(later.join("login.json"), &fx.secret("login"));
        fx.write(format!("{parent}/now/new.json"), &fx.secret("login"));
        fx.follow(&project, &mut session);
        let show = format!(
            "ls -A {parent}/now; cat {parent}/now/history/old; ls -A {parent}/later 2>/dev/null; true"
        );
        let shown = (0, "history\nold\n".to_owned());
        assert_eq!(session.run(&show), shown, "{parent}");
    }
}

/// VERIFIES jail:missing-path-is-handled-by-its-kind
/// VERIFIES jail:links-stay-links
#[test]
fn part_of_a_hidden_folder_can_be_a_link() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    fx.write("~/.demo/login.json", &fx.secret("login"));
    let place = fx.mkdir("disk/old");
    fx.link(&place, "~/.demo/old");
    tool(
        &fx,
        "show = [\"!~/.demo/\", \"~/.demo/history/\", \"~/.demo/old/\"]\n\
         write = [\"~/.demo/history/\", \"~/.demo/old/\"]",
    );
    let used = "tools = [\"demo\"]\n";
    fx.config(used);

    let script = "ls -A ~/.demo; echo one > ~/.demo/history/one; echo two > ~/.demo/old/two";
    let outcome = fx.jail(&project, script).go().exits(0);

    assert_eq!(outcome.stdout, "history\nold\n");
    assert_eq!(fx.read("~/.demo/history/one"), "one\n");
    assert_eq!(fx.read(place.join("two")), "two\n");

    // A hidden or a protected path wins behind the link too.
    fx.write(
        place.join("private/key"),
        &format!("{}\n", fx.secret("key")),
    );
    let private = place.join("private").display().to_string();
    fx.config(&format!("{used}[jail]\nshow = [\"!{private}/\"]\n"));
    let commands = ["echo a > ~/.demo/old/a", "grep -rq planted- ~/.demo/old"];
    assert_eq!(fx.can(&project, &commands), [true, false]);
    fx.config(&format!("{used}[jail]\nprotected = [\"{private}\"]\n"));
    let commands = ["echo a > ~/.demo/old/b", "echo a > ~/.demo/old/private/a"];
    assert_eq!(fx.can(&project, &commands), [true, false]);

    // The program creates no target of a link to nothing.
    let gone = fx.path("disk/gone");
    fx.link(&gone, "~/.demo/old");
    fx.config(used);
    let outcome = fx.jail(&project, RUNS).go().exits(70).never_says(&[RAN]);
    outcome.stderr_says(&[".demo/old"]);
    assert!(!gone.exists(), "a new folder behind the link");
}

/// Asks the socket at a path for its word. A name with `@` has no file.
const ASK: &str = "import socket, sys
name = sys.argv[1]
s = socket.socket(socket.AF_UNIX)
try:
    s.connect('\\0' + name[1:] if name[0] == '@' else name)
    print(s.recv(9).decode())
except OSError:
    print('closed')
";

/// Sends a word to each client of the socket.
fn says_open(listener: UnixListener) {
    thread::spawn(move || {
        while let Ok((mut client, _)) = listener.accept() {
            // A client can go at any time.
            let _ = client.write_all(b"open");
        }
    });
}

/// VERIFIES jail:layout-has-safe-defaults
#[test]
fn sockets_in_the_runtime_folder_are_closed() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    // An opened home folder with a login of git stops the start.
    fs::remove_file(fx.path("~/.config/git/credentials")).expect("no login of git");
    let folder = fx.mkdir(fx.runtime.join("demo"));
    let sockets = [fx.runtime.join("socket"), folder.join("socket")];
    for socket in &sockets {
        says_open(UnixListener::bind(socket).expect("a socket"));
    }

    for config in ["", "[jail]\nshow = [\"~/\"]\n"] {
        fx.config(config);
        for socket in &sockets {
            let ask = [
                "python3",
                "-c",
                ASK,
                socket.to_str().expect("a path of text"),
            ];
            assert_eq!(fx.start(&ask).go().exits(0).stdout, "open\n");
            let jail = [&["run", "--"], &ask[..]].concat();
            let shown = fx.ab(&jail).dir(&project).go().exits(0).stdout;
            assert_eq!(shown, "closed\n", "{config}: {}", socket.display());
        }
    }
}

/// VERIFIES jail:host-sockets-are-closed
#[test]
fn host_sockets_are_closed() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    // The configuration opens the folder of the socket, and the socket stays
    // closed.
    let socket = fx.mkdir("~/.agent").join("socket");
    fx.config("[jail]\nshow = [\"~/.agent/\"]\n");
    let agent = [
        test_tool("ssh-agent").to_str().unwrap(),
        "-D",
        "-a",
        socket.to_str().unwrap(),
    ]
    .map(str::to_owned);
    let mut agent = spawn(fx.start(&agent).command());
    wait_for_file(&socket, &mut agent);
    fx.set_env("SSH_AUTH_SOCK", &socket);
    let key = fx.path("key");
    let make = [
        "ssh-keygen",
        "-q",
        "-t",
        "ed25519",
        "-N",
        "",
        "-f",
        key.to_str().unwrap(),
    ];
    fx.start(&make).go().exits(0);
    fx.start(&["ssh-add", key.to_str().unwrap()]).go().exits(0);
    fx.start(&["ssh-add", "-l"])
        .go()
        .exits(0)
        .says(&["ED25519"]);

    let names = [
        "SSH_AUTH_SOCK",
        "GPG_AGENT_INFO",
        "DBUS_SESSION_BUS_ADDRESS",
        "DISPLAY",
        "WAYLAND_DISPLAY",
        "XAUTHORITY",
    ];
    for name in &names[1..] {
        fx.set_env(name, format!("{}/{name}", fx.runtime.display()));
        fx.write(format!("run/{name}"), "");
    }
    fx.set_env("KEPT", "kept");
    let outcome = fx
        .jail(&project, "env; ls -A \"$XDG_RUNTIME_DIR\"")
        .go()
        .exits(0);
    outcome.says(&["KEPT=kept"]).never_says(&names);
    // 2 is the status of ssh-add when it reaches no ssh-agent.
    fx.jail(&project, "ssh-add -l").go().exits(2);
    let direct = format!("SSH_AUTH_SOCK={} ssh-add -l", socket.display());
    fx.jail(&project, &direct).go().exits(2);

    // A socket with a name and no file. The folder of the test gives a name that
    // nobody else has.
    let name = format!("{}/socket", fx.root.display());
    let address = SocketAddr::from_abstract_name(&name).expect("a name");
    let listener = UnixListener::bind_addr(&address).expect("the name is free");
    says_open(listener);
    let name = format!("@{name}");
    let ask = ["python3", "-c", ASK, &name];
    assert_eq!(fx.start(&ask).go().exits(0).stdout, "open\n");
    let jail = [&["run", "--"], &ask[..]].concat();
    let shown = fx.ab(&jail).dir(&project).go().exits(0).stdout;
    // An older kernel cannot close the socket, and the session starts there too.
    if kernel() >= (6, 12) {
        assert_eq!(shown, "closed\n");
    }
}

/// The first two numbers of the version of the kernel.
fn kernel() -> (u32, u32) {
    let text = fs::read_to_string("/proc/sys/kernel/osrelease").expect("a version");
    let mut numbers = text
        .split(|sign: char| !sign.is_ascii_digit())
        .map(|number| number.parse().expect("a number"));
    let mut next = || numbers.next().expect("two numbers");
    (next(), next())
}

/// VERIFIES jail:host-sockets-are-closed
#[test]
fn key_store_of_the_kernel_is_closed() {
    // It makes a new keyring with one made-up key, reads the key, and then starts
    // the same script in the jail. It calls the kernel in the 64-bit form, and on
    // x86_64 in the 32-bit form too.
    const SCRIPT: &str = include_str!("support/keys.py");
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    let name = format!("ab-made-up{}", fx.root.display());
    let forms: &[&str] = if cfg!(target_arch = "x86_64") {
        &["64", "32"]
    } else {
        &["64"]
    };
    let calls = |answer: &str| {
        let calls =
            |form: &&str| ["read", "add", "search"].map(|call| format!("{form} {call} {answer}\n"));
        forms.iter().flat_map(calls).collect::<String>()
    };

    let start = fx.start(&["python3", "-c", SCRIPT, &name]);
    let outcome = start.dir(&project).env("SCRIPT", SCRIPT).go().exits(0);

    let expected = format!("{}{}end\n", calls("works"), calls("ENOSYS"));
    assert_eq!(outcome.stdout, expected);
}

/// VERIFIES jail:network-and-processes-are-shared
#[test]
fn network_and_processes_are_shared() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    let server = Server::start(|_| Answer::text(200, "hello from the host"));
    let memory = tempfile::Builder::new()
        .prefix("ab-")
        .tempfile_in("/dev/shm")
        .expect("a file");

    let script = r#"exec 3<>"/dev/tcp/127.0.0.1/$1"
printf 'GET / HTTP/1.1\r\nHost: a\r\nConnection: close\r\n\r\n' >&3
cat <&3; echo
cat "/proc/$2/comm"
ls "$3""#;
    let process = std::process::id().to_string();
    let port = server.port.to_string();
    let file = memory.path().to_str().unwrap();
    let outcome = fx
        .ab(&[
            "run", "--", "bash", "-c", script, "bash", &port, &process, file,
        ])
        .dir(&project)
        .go();

    let name = fs::read_to_string("/proc/self/comm").expect("the name of the test");
    outcome
        .exits(2)
        .says(&["hello from the host", &name, "No such file or directory"]);
}

/// VERIFIES jail:network-and-processes-are-shared
#[test]
fn processes_outside_the_jail_are_closed() {
    let fx = Fixture::new();
    let foo = fx.repository("~/Projects/foo");
    let bar = fx.repository("~/Projects/bar");
    let mut second = fx.session(fx.repository("~/Projects/other"));
    // A process that ended has no command line, also before its parent reads its
    // status.
    let runs = |pid: &str| {
        let pid = pid.parse().expect("a process id");
        !process_file(pid, "cmdline").is_empty()
    };

    // The value of a project replaces the one for all sessions in both directions.
    for config in [
        "[jail]\nprocesses = \"see\"\n[projects.\"~/Projects/bar\"]\nprocesses = \"manage\"\n",
        "[jail]\nprocesses = \"manage\"\n[projects.\"~/Projects/foo\"]\nprocesses = \"see\"\n",
    ] {
        fx.config(config);
        let host = spawn(fx.start(&["sleep", "7531"]).command());
        let (code, other) = second.run("sleep 7531 >/dev/null & echo $!");
        assert_eq!(code, 0, "{other}");
        let outside = [host.0.id().to_string(), other.trim().to_owned()];
        let session = |project: &Path, script: &str| {
            let argv = [
                "run",
                "--",
                "sh",
                "-c",
                script,
                "sh",
                &outside[0],
                &outside[1],
            ];
            fx.ab(&argv).dir(project).go()
        };

        // The test reads this link only, and opens no file of a process. The kernel
        // asks for the same access as for the environment and the open files.
        let see = "export LC_ALL=C; sleep 7531 & own=$!
            for process in $1 $2 $own; do readlink -v /proc/$process/ns/user 2>&1; done
            for process in $1 $2 $own; do kill -s TERM $process 2>&1 && echo sent; done
            wait $own; echo $?";
        let outcome = session(&foo, see);
        let lines: Vec<&str> = outcome.stdout.lines().collect();
        let [first, next, own, signals @ .., sent, status] = &lines[..] else {
            panic!("too few lines: {outcome:#?}");
        };
        for line in [first, next] {
            assert!(line.ends_with("Permission denied"), "{outcome:#?}");
        }
        assert!(own.starts_with("user:["), "{outcome:#?}");
        assert_eq!(signals.len(), 2, "{outcome:#?}");
        for line in signals {
            assert!(line.ends_with("Operation not permitted"), "{outcome:#?}");
        }
        assert_eq!([*sent, *status], ["sent", "143"], "{outcome:#?}");
        assert!(outside.iter().all(|pid| runs(pid)), "a process ended");

        // A start inside the jail keeps the mode, also in a project with another one.
        let manage =
            "kill -s TERM $1 && cd ~/Projects/foo && \"$AB\" run -- sh -c \"kill -s TERM $2\"";
        session(&bar, manage).exits(0);
        until(LIMIT, "both processes end", || {
            (!outside.iter().any(|pid| runs(pid))).then_some(())
        });
    }
}

/// VERIFIES jail:network-and-processes-are-shared
#[test]
fn signals_reach_the_own_session() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    let mut session = fx.session(&project);
    // The second command and the start inside the jail did not start the process.
    let (code, pid) = session.run("sleep 7531 >/dev/null & echo $!");
    assert_eq!(code, 0, "{pid}");
    let pid = pid.trim();
    for command in [
        format!("kill -s 0 {pid}"),
        format!("\"$AB\" run -- sh -c 'kill -s 0 {pid}'"),
    ] {
        assert_eq!(session.run(&command), (0, String::new()), "{command}");
    }
}

/// VERIFIES jail:network-and-processes-are-shared
#[test]
fn missing_command_keeps_signals_inside() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    // Where a shell of the program is bash, it runs this before each command.
    let signal = format!(
        "$(kill -s 0 {} 2>/dev/null; echo \"<$?>\" >> {}/ran)",
        std::process::id(),
        project.display()
    );
    let results = |mode: &str| {
        fx.config(&format!("[jail]\nprocesses = \"{mode}\"\n"));
        let start = fx.ab(&["run", "--", "no-such-command"]).dir(&project);
        let start = start.env("SHELLOPTS", "xtrace").env("PS4", &signal);
        start.go().exits(127);
        fs::read_to_string(project.join("ran")).unwrap_or_default()
    };
    // With no such shell, no code of the caller runs, and nothing is to test.
    if results("manage").contains("<0>") {
        fx.replace(project.join("ran"), "");
        let ran = results("see");
        assert!(!ran.contains("<0>"), "a signal reached the test: {ran}");
    } else {
        println!("no code of the caller ran");
    }
}

/// VERIFIES jail:network-and-processes-are-shared
#[test]
fn stopped_command_gives_the_terminal_back() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    // The program stops its own group, as an editor does after ctrl-z.
    let stops = "#!/bin/sh\necho up > up\nkill -s TSTP 0\necho on > on\n";
    fx.script(project.join("stops"), stops);
    let shell = "cd ~/Projects/foo && exec bash --noprofile --norc -i";
    let mut terminal = Terminal::shell(&fx, shell);
    terminal.type_line("\"$AB\" run -- ./stops");
    until(LIMIT, "the command runs", || {
        project.join("up").exists().then_some(())
    });

    // The shell reads this line only after the program stopped.
    terminal.type_line("echo back-$((6*7))");
    terminal.wait_for("back-42");
    // The shell sees only its own child, and the others can stop a moment later.
    until(LIMIT, "each process of the job stops", || {
        let mut job = fx.processes();
        job.retain(|(_, line)| line.ends_with("./stops"));
        let stopped = |pid| process_file(pid, "stat").contains(") T ");
        (job.len() > 1 && job.iter().all(|&(pid, _)| stopped(pid))).then_some(())
    });
    assert!(!project.join("on").exists(), "the command did not stop");

    terminal.type_line("fg");
    until(LIMIT, "the command goes on", || {
        project.join("on").exists().then_some(())
    });
    terminal.type_line("exit 0");
    assert_eq!(terminal.end().0, 0);
}

/// VERIFIES jail:jail-ends-with-its-parent
#[test]
fn jail_ends_with_its_parent() {
    let sleeps = |fx: &Fixture| fx.processes().iter().any(|(_, line)| line == "sleep 7531");
    let run = "\"$AB\" run -- sleep 7531 & echo $! > pid; wait";

    // First the program itself is killed, and then the shell that started it.
    for kills_program in [true, false] {
        let fx = Fixture::new();
        let project = fx.repository("~/Projects/foo");
        let mut shell = spawn(fx.start(&["sh", "-c", run]).dir(&project).command());
        until(LIMIT, "the command runs in the jail", || {
            assert!(shell.ended().is_none(), "the program ended early");
            sleeps(&fx).then_some(())
        });
        let program = fx
            .read(project.join("pid"))
            .trim()
            .parse()
            .expect("a process id");
        kill(if kills_program { program } else { shell.0.id() });
        until(LIMIT, "the command ends", || (!sleeps(&fx)).then_some(()));
    }

    // After a stop signal, the command keeps its 30 seconds to save its state.
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    let saves = SAVES.replace("sleep 1;", "sleep 8;");
    fx.script(project.join("saves"), &format!("#!/bin/sh\n{saves}\n"));
    let run = "\"$AB\" run -- ./saves & echo $! > pid; wait";
    let mut shell = spawn(fx.start(&["sh", "-c", run]).dir(&project).command());
    wait_for_file(&project.join("up"), &mut shell);
    let program = fx
        .read(project.join("pid"))
        .trim()
        .parse()
        .expect("a process id");
    signal("TERM", program);
    kill(shell.0.id());
    until(LIMIT, "the command saves its state", || {
        project.join("state").exists().then_some(())
    });
}

/// VERIFIES jail:configuration-sets-variables
#[test]
fn configuration_sets_variables() {
    let fx = Fixture::new();
    let foo = fx.repository("~/Projects/foo");
    fx.git(&foo, &["worktree", "add", "-q", "-b", "fix", "../foo@fix"]);
    let fix = fx.path("~/Projects/foo@fix");
    let bar = fx.repository("~/Projects/bar");
    let tool = |name: &str, value: &str| {
        let text = format!(
            "description = \"A tool\"\nkind = \"tool\"\nenv = {{ TOOL_MODE = \"{value}\" }}\n"
        );
        fx.catalog(&format!("tools/{name}"), &text);
    };
    tool("one", "first");
    tool("two", "second");
    let project = "[projects.\"~/Projects/foo\".env]\nTEST_SERVER = \"http://127.0.0.1:9000\"\n";
    let script = "echo \"${TEST_SERVER-unset} ${TOOL_MODE-unset} ${GENERAL-unset}\"";
    let values = |folder: &Path| fx.jail(folder, script).go().exits(0).stdout;

    fx.config(&format!(
        "tools = [\"one\"]\n[jail.env]\nGENERAL = \"yes\"\n{project}"
    ));
    for folder in [&foo, &fix] {
        assert_eq!(values(folder), "http://127.0.0.1:9000 first yes\n");
    }
    assert_eq!(values(&bar), "unset first yes\n");

    // A session can write the folder of the caller, so git runs in `/`.
    let folders = fx.path("folders");
    let git = format!(
        "#!/bin/sh\npwd -P >> '{}'\nexec '{}' \"$@\"\n",
        folders.display(),
        host_tool("git").display()
    );
    let git = fx.script("bin/git", &git);
    let below = fx.mkdir(foo.join("below"));
    assert_eq!(values(&below), "http://127.0.0.1:9000 first yes\n");
    let folders = fs::read_to_string(folders).unwrap_or_default();
    let other = folders.lines().find(|&folder| folder != "/");
    assert_eq!(other, None, "git ran in this folder");
    fs::remove_file(git).expect("the real git again");

    fx.config("tools = [\"one\"]\n[jail.env]\nTOOL_MODE = \"mine\"\n");
    assert_eq!(values(&bar), "unset mine unset\n");

    fx.config("tools = [\"one\", \"two\"]\n");
    fx.jail(&bar, RUNS)
        .go()
        .exits(78)
        .stderr_says(&["TOOL_MODE", "one", "two"])
        .never_says(&[RAN]);

    // Two forms of one path are the same value, and a path with a variable that is
    // not set is none.
    fx.config("tools = [\"one\", \"two\"]\n");
    let place = format!("{}\n", fx.path("~/a").display());
    for other in ["$HOME/a", "$NOT_SET/a"] {
        tool("one", "~/a");
        tool("two", other);
        let outcome = fx.jail(&bar, "echo \"$TOOL_MODE\"").go().exits(0);
        assert_eq!(outcome.stdout, place, "{other}");
    }

    // An agent file counts from the start of its agent.
    let agent = "description = \"An agent\"\ncommand = \"sh\"\nenv = { TOOL_MODE = \"third\" }\n";
    fx.catalog("agents/starter", agent);
    tool("one", "first");
    fx.config("tools = [\"one\"]\n");
    let args = ["run", "--profile", "starter", "--", "sh", "-c", RUNS];
    let outcome = fx.ab(&args).dir(&bar).go().exits(78);
    outcome
        .stderr_says(&["TOOL_MODE", "one", "starter"])
        .never_says(&[RAN]);
}

/// VERIFIES jail:configuration-sets-variables
#[test]
#[ignore = "proves that a service file and another file cannot set two values of a variable; needs the stop of `run` where both set another value"]
fn service_file_and_another_file_agree_on_a_variable() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    let of_service = |name: &str, value: &str| {
        let env = format!("{DEMO}\n[session.env]\nDEMO_MODE = \"{value}\"\n");
        service(&fx, name, "http://127.0.0.1:1", "", &env).table
    };
    let of_tool = |value: &str| {
        let text = format!(
            "description = \"A tool\"\nkind = \"tool\"\nenv = {{ DEMO_MODE = \"{value}\" }}\n"
        );
        fx.catalog("tools/hammer", &text);
        "tools = [\"hammer\"]\n".to_owned()
    };
    let first = of_service("lantern", "first");
    let script = format!("echo \"$DEMO_MODE\"; {RUNS}");

    for (other, name) in [
        (of_tool("second"), "hammer"),
        (of_service("compass", "second"), "compass"),
    ] {
        fx.config(&format!("{other}{first}"));
        fx.jail(&project, &script)
            .go()
            .exits(78)
            .stderr_says(&["DEMO_MODE", "lantern", name])
            .never_says(&[RAN]);
    }

    // A service with no client settings sets no variable.
    let quiet = format!("{}{first}client_settings = false\n", of_tool("second"));
    fx.config(&quiet);
    let outcome = fx.jail(&project, &script).go().exits(0);
    assert_eq!(outcome.stdout, format!("second\n{RAN}\n"));
    fx.config(&format!("{}{first}", of_tool("first")));
    let outcome = fx.jail(&project, &script).go().exits(0);
    assert_eq!(outcome.stdout, format!("first\n{RAN}\n"));
}

/// VERIFIES jail:read-only-inside-writable
#[test]
fn missing_protected_folder_behind_a_link_of_a_neighbor_stays_closed() {
    let fx = Fixture::new();
    let foo = fx.repository("~/Projects/foo");
    let bar = fx.repository("~/Projects/bar");
    let place = fx.mkdir("~/place");
    fx.link(&place, bar.join("deploy"));
    // Another line opens the real place.
    let write = |name: &str, protected: &str| {
        fx.config(&format!(
            "[jail]\nwrite = [\"~/place/\"]\nprotected = [{protected}]\n"
        ));
        let script = format!("mkdir -p ~/place/{name}; echo a > ~/place/{name}/new; {RUNS}");
        fx.jail(&foo, &script).go()
    };
    write("free", "").exits(0).says(&[RAN]);
    assert!(fx.exists("~/place/free/new"));

    // The session starts or not. In both cases, no command writes in the folder.
    write("run", "\"~/Projects/bar/deploy/run\"");
    assert!(!fx.exists("~/place/run/new"));
}

/// VERIFIES jail:configuration-sets-variables
/// VERIFIES jail:variables-of-the-caller-pass
#[test]
fn variables_stay_off_the_host() {
    let fx = Fixture::new();
    let foo = fx.repository("~/Projects/foo");
    fx.git(&foo, &["worktree", "add", "-q", "-b", "fix", "../foo@fix"]);
    let fix = fx.path("~/Projects/foo@fix");
    let bar = fx.repository("~/Projects/bar");
    // The loader refuses an empty library, so a `bwrap` that takes it fails.
    let library = foo.join("lib");
    let writes = "mkdir lib && : > lib/libcap.so.2";
    fx.jail(&foo, writes).go().exits(0);
    let bwrap = fx.start(&["bwrap", "--version"]);
    let outcome = bwrap.env("LD_LIBRARY_PATH", &library).go();
    assert_ne!(outcome.code, 0, "bwrap does not load the library");

    let library = library.to_str().unwrap();
    let values = ["value-of-foo", library, "value-of-caller", "value-of-tool"];
    tool(&fx, &format!("env = {{ TOOL_MODE = \"{}\" }}", values[3]));
    fx.config(&format!(
        "tools = [\"demo\"]\n[projects.\"~/Projects/foo\".env]\nTEST_SERVER = \"{}\"\nLD_LIBRARY_PATH = \"{}\"\n",
        values[0], values[1]
    ));
    let shows = "echo \"${TEST_SERVER-no} ${LD_LIBRARY_PATH-no} ${SESSION_NAME-no} $TOOL_MODE\"";
    let mut sessions = [&foo, &fix].map(|folder| {
        let start = fx.ab(&["run", "--", "sh"]).dir(folder);
        Session::start(start.env("SESSION_NAME", values[2]).command())
    });
    for session in &mut sessions {
        assert_eq!(session.run(shows), (0, values.join(" ") + "\n"));
    }
    let mut other = fx.session(&bar);
    assert_eq!(other.run(shows), (0, "no no no value-of-tool\n".to_owned()));

    // It reads the start commands of the test, and of no other process.
    let started = descendants();
    let files = started.iter().map(|pid| format!("/proc/{pid}/cmdline"));
    let files = files.collect::<Vec<_>>().join(" ");
    let (_, commands) = other.run(&format!("cat {files} | tr '\\0' ' '"));
    assert!(commands.contains("bwrap"), "{commands}");
    for value in values {
        assert!(!commands.contains(value), "{value} is in: {commands}");
    }
    let environments: Vec<_> = started
        .iter()
        .filter(|&&pid| process_file(pid, "comm").trim() == "bwrap")
        .filter_map(|pid| fs::read(format!("/proc/{pid}/environ")).ok())
        .collect();
    assert!(environments.len() >= 3, "a jail has no bwrap");
    for text in environments {
        assert_eq!(String::from_utf8_lossy(&text), "", "a variable of bwrap");
    }
}

/// VERIFIES jail:configuration-sets-variables
#[test]
fn place_that_one_side_names_gives_no_variable() {
    let fx = Fixture::new();
    fx.config("[projects.\"~/Projects/bar\".env]\nTEST_SERVER = \"of-bar\"\n");
    let bar = fx.repository("~/Projects/bar");
    let bar_git = bar.join(".git");
    fx.git(&bar, &["worktree", "add", "-q", "-b", "side", "../side"]);
    let session = |folder: &Path| {
        let outcome = fx.jail(folder, "echo \"${TEST_SERVER-unset}\"").go();
        outcome.exits(0).stdout.trim_end().to_owned()
    };
    for own in [&bar, &fx.path("~/Projects/side")] {
        assert_eq!(session(own), "of-bar", "{}", own.display());
    }

    // The checkout names the neighbor in one of the ways that git follows.
    for way in ["file", "entry", "link", "core.worktree"] {
        let folder = fx.repository(&format!("~/Projects/by-{way}"));
        let git = folder.join(".git");
        let name = |place: &Path| format!("gitdir: {}\n", place.display());
        if ["file", "entry", "link"].contains(&way) {
            fs::rename(&git, folder.join("old")).expect("no git folder");
        }
        match way {
            "file" => drop(fx.write(&git, &name(&bar_git))),
            "entry" => drop(fx.write(&git, &name(&bar_git.join("worktrees/side")))),
            "link" => drop(fx.link(&bar_git, &git)),
            _ => drop(fx.git(&folder, &["config", way, bar.to_str().expect("a path")])),
        }
        assert_eq!(session(&folder), "unset", "{way}");
    }

    // The neighbor names the checkout, which does not name it back.
    let named = fx.repository("~/Projects/named");
    let entry = bar_git.join("worktrees/named");
    fx.write(entry.join("HEAD"), "ref: refs/heads/new\n");
    fx.write(entry.join("commondir"), "../..\n");
    let back = format!("{}\n", named.join(".git").display());
    fx.write(entry.join("gitdir"), &back);
    assert_eq!(session(&named), "unset");

    // A separate git folder names no checkout, so each checkout stands alone.
    let apart = fx.mkdir("~/Projects/apart");
    fx.git(
        &apart,
        &["init", "-q", "--separate-git-dir", "../apart-data"],
    );
    fx.git(&apart, &["commit", "-q", "--allow-empty", "-m", "start"]);
    fx.git(&apart, &["worktree", "add", "-q", "../apart@fix"]);
    fx.config("[projects.\"~/Projects/apart\".env]\nTEST_SERVER = \"of-apart\"\n");
    assert_eq!(session(&apart), "of-apart");
    assert_eq!(session(&fx.path("~/Projects/apart@fix")), "unset");
}

/// VERIFIES jail:variables-of-the-caller-pass
#[test]
fn variables_of_the_caller_pass() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    // No program can start, because neither path exists.
    let missing = ["first", "second"].map(|name| fx.path(name).display().to_string());
    let configure = |more: &str| {
        fx.config(&format!(
            "[jail]\nremove_env = [\"MY_KEY\"]\nenv = {{ BOTH = \"configured\"{more} }}\n"
        ))
    };
    // The git of the host can have a program for logins in its own settings.
    let session = |command: &[&str]| {
        let start = fx.ab(&[&["run", "--"], command].concat()).dir(&project);
        let start = start.env("GIT_CONFIG_NOSYSTEM", "1");
        ["SSH_ASKPASS", "SSH_ASKPASS_REQUIRE", "GIT_ASKPASS"]
            .iter()
            .fold(start, |start, name| start.env(name, &missing[0]))
    };

    configure("");
    let outcome = session(&["env"])
        .env("SESSION_NAME", "blue")
        .env("MY_KEY", fx.secret("key"))
        .env("BOTH", "caller")
        .go()
        .exits(0);
    let lines: Vec<&str> = outcome.stdout.lines().collect();
    for line in [
        "SESSION_NAME=blue",
        "BOTH=configured",
        "GIT_ASKPASS=",
        "GIT_TERMINAL_PROMPT=0",
    ] {
        assert!(lines.contains(&line), "no {line}: {lines:#?}");
    }
    for name in ["MY_KEY", "SSH_ASKPASS"] {
        assert!(
            !lines.iter().any(|line| line.starts_with(name)),
            "{name}: {lines:#?}"
        );
    }

    let server =
        Server::start(|_| Answer::text(401, "").with("WWW-Authenticate", "Basic realm=\"demo\""));
    let address = format!("{}/acme/foo.git", server.url);
    let outcome = session(&["git", "ls-remote", &address]).go();
    assert!(!server.seen().is_empty(), "git asked no server");
    outcome
        .exits(128)
        .stderr_says(&["terminal prompts disabled"])
        .never_says(&[&missing[0]]);

    // The caller can ask for the prompt, and the configuration names a program.
    configure(&format!(", GIT_ASKPASS = \"{}\"", missing[1]));
    let outcome = session(&["env"]).env("GIT_TERMINAL_PROMPT", "1").go();
    let outcome = outcome.exits(0);
    let program = format!("GIT_ASKPASS={}", missing[1]);
    for line in ["GIT_TERMINAL_PROMPT=1", &program] {
        assert!(
            outcome.stdout.lines().any(|own| own == line),
            "no {line}: {outcome:#?}"
        );
    }
}
