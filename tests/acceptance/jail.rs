//! The tests of `SPEC-jail.md`.

use std::fs::{self, Permissions};
use std::io::Write;
use std::os::linux::net::SocketAddrExt;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{SocketAddr, UnixListener};
use std::path::Path;
use std::process::{Command, Stdio};
use std::thread;
use std::time::Instant;

use crate::support::fixture::{RAN, RUNS, host_with_other_etc, kill, test_tool};
use crate::support::http::{Answer, Server};
use crate::support::process::{LIMIT, Running, Session, signal};
use crate::support::{Fixture, until};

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

/// The first version in a text that is newer than 0.8.0.
fn newer_version(text: &str) -> Option<&str> {
    text.split(|letter: char| !letter.is_ascii_digit() && letter != '.')
        .map(|word| word.trim_matches('.'))
        .find(|word| {
            let parts: Result<Vec<u32>, _> = word.split('.').map(str::parse).collect();
            parts.is_ok_and(|parts| parts.len() > 1 && parts.as_slice() > &[0, 8, 0][..])
        })
}

/// VERIFIES jail:failed-start-runs-nothing
#[test]
fn failed_start_runs_nothing() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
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
        "#!/bin/sh\nif [ \"$1\" = --version ]; then echo 'bubblewrap 0.8.0'; exit; fi\nexec '{}' \"$@\"\n",
        real.trim_end()
    );
    let stand_in = fx.script("bin/bwrap", &old);
    let outcome = fx
        .ab(&["run", "--", "touch", "ran"])
        .dir(&project)
        .go()
        .exits(70)
        .stderr_says(&["bwrap"]);
    assert!(!project.join("ran").exists(), "the command ran");
    let oldest = newer_version(&outcome.stderr)
        .unwrap_or_else(|| panic!("stderr names no version that works: {outcome:#?}"));

    // The bit has no effect on a script, and the program can still see it.
    let broken = old
        .replace("0.8.0", "99.0.0")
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
        .stderr_says(&["bwrap", oldest]);
    assert!(!project.join("ran").exists(), "the command ran");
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

    // A command that ignores the signal ends 5 seconds later.
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    let stubborn = "trap '' TERM; echo up > up; while :; do sleep 0.1; done";
    let mut run = spawn(fx.jail(&project, stubborn).command());
    wait_for_file(&project.join("up"), &mut run);
    let sent = Instant::now();
    signal("TERM", run.0.id());
    run.wait(LIMIT);
    let time = sent.elapsed();
    assert!(
        (4..=9).contains(&time.as_secs()),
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
    fx.config("[jail]\nread_only = [\"{bin}\"]\n");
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

    let mut first = fx.session(&project);
    assert_eq!(
        first.run("echo a > /tmp/a; cat /tmp/a"),
        (0, "a\n".to_owned())
    );
    let second = fx.jail(&project, "ls -A /tmp; echo end").go().exits(0);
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
        ("cat ~/.config/git/credentials", false),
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
read_only = ["~/.config/tool"]
writable = ["~/.local/share/data"]
hidden = ["~/.config/tool/secrets", "~/.local/share/data/private"]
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

/// VERIFIES jail:missing-path-is-handled-by-its-kind
#[test]
fn missing_path_is_handled_by_its_kind() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    fx.config("[jail]\nread_only = [\"~/.config/none\", \"{bin}\"]\n");
    fx.script("bin/demo", &format!("#!/bin/sh\n{RUNS}\n"));
    assert_eq!(
        fx.jail(&project, RUNS).go().exits(0).stdout,
        format!("{RAN}\n")
    );

    fx.config("[jail]\nhidden = [\"~/private/none\"]\n");
    let outcome = fx.jail(&project, RUNS).go().exits(0);
    assert_eq!(outcome.stdout, format!("{RAN}\n"));
    outcome.stderr_says(&["private/none"]);
    fx.config("[jail]\nread_only = [\"{bin}\"]\n");

    fx.catalog(
        "agents/demo",
        "description = \"A demo\"\ncommand = \"demo\"\nwritable = [\"~/.demo\"]\nread_only = [\"$DEMO_HOME\"]\n",
    );
    let agent = || fx.ab(&["run", "--", "demo"]).dir(&project);
    agent()
        .go()
        .exits(70)
        .stderr_says(&[".demo", "agents-bunker setup"])
        .never_says(&[RAN]);
    fx.mkdir("~/.demo");
    assert_eq!(agent().go().exits(0).stdout, format!("{RAN}\n"));
    let missing = fx.path("srv/none");
    agent()
        .env("DEMO_HOME", &missing)
        .go()
        .exits(70)
        .stderr_says(&["srv/none"])
        .never_says(&[RAN]);

    fx.config("[jail]\nwritable = [\"~/.cache/foo\"]\n");
    fx.jail(&project, RUNS)
        .go()
        .exits(70)
        .stderr_says(&[".cache/foo", "agents-bunker setup"])
        .never_says(&[RAN]);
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
    fx.config("[jail]\nread_only = [\"{root}/store\", \"~/.toolrc\"]\n");

    let script = "readlink ~/.gitconfig ~/.toolrc; cat ~/.toolrc; git config user.name";
    let outcome = fx.jail(&project, script).go().exits(0);
    assert_eq!(
        outcome.stdout,
        format!("{}\n../store/tool\ngenerated\nGenerated\n", store.display())
    );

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
#[test]
fn read_only_inside_writable() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    fx.mkdir("~/.local/state/foo");
    fx.config(
        "[jail]\nwritable = [\"~/.local/state/foo\"]\nprotected = [\"~/.local/state/foo/run\"]\n",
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
            "protected = [\"~/tree/a/b/run\"]",
            "~/tree/a/b/run",
            "~/tree/a/b/run/kept",
        ),
        (
            "read_only = [\"~/tree/a/b/run\"]",
            "~/tree/a/b/run",
            "~/tree/a/b/run/kept",
        ),
        (
            "hidden = [\"~/tree/a/b/run\"]",
            "~/tree/a/b/run",
            "~/tree/a/b/run/kept",
        ),
        (
            "hidden = [\"~/tree/a/b/key\"]",
            "~/tree/a/b/key",
            "~/tree/a/b/key",
        ),
        (
            "masked = [{ path = \"~/tree/a/b/run\", keep = [] }]",
            "~/tree/a/b/run",
            "~/tree/a/b/run/kept",
        ),
    ] {
        let _ = fs::remove_dir_all(fx.path("~/tree"));
        let kept = fx.write(file, &secret);
        fx.config(&format!("[jail]\nwritable = [\"~/tree\"]\n{list}\n"));
        let mut session = fx.session(&project);
        let closed = list.starts_with("protected") || list.starts_with("read_only");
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
    let open = "[jail]\nwritable = [\"~/links\"]\n";
    for (link, path) in [
        ("~/links/run", "~/links/run"),
        ("~/links/now", "~/links/now/run"),
    ] {
        fx.catalog(
            "agents/demo",
            &format!("description = \"A demo\"\ncommand = \"demo\"\nread_only = [\"{path}\"]\n"),
        );
        for config in [
            format!("{open}protected = [\"{path}\"]\n"),
            format!("{open}read_only = [\"{path}\"]\n"),
            format!("{open}hidden = [\"{path}\"]\n"),
            format!("{open}masked = [{{ path = \"{path}\", keep = [] }}]\n"),
            format!("[jail]\nwritable = [\"~/links\", \"{path}\"]\n"),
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

    // Where a hidden or masked path is a link, the place at its end is hidden too.
    let dots = fx.repository("~/Projects/dotfiles");
    fx.write(dots.join("foo/login"), &secret);
    fx.write(dots.join("foo/state/login"), &secret);
    fx.link(dots.join("foo/login"), "~/.foo/login");
    fx.link(dots.join("foo/state"), "~/.foo/state");
    for (list, place) in [
        ("hidden = [\"~/.foo/login\"]", "login"),
        (
            "masked = [{ path = \"~/.foo/state\", keep = [] }]",
            "state/login",
        ),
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

/// VERIFIES jail:variables-can-name-folders
#[test]
fn variables_can_name_folders() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    fx.config("[jail]\nread_only = [\"{bin}\"]\n");
    fx.catalog(
        "agents/demo",
        "description = \"A demo\"\ncommand = \"demo\"\nwritable = [\"$DEMO_HOME\"]\n",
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

    fx.config("[jail]\nwritable = [\"$TOOL_DIR\"]\n");
    let with = |value: &str| fx.jail(&project, RUNS).env("TOOL_DIR", value).go();
    with(state.to_str().unwrap()).exits(0);
    with("").exits(0);
    // One folder exists, and the other one does not.
    fx.mkdir(project.join("docs"));
    let missing = state.join("../none").display().to_string();
    for value in ["docs", &missing] {
        with(value)
            .exits(78)
            .stderr_says(&["TOOL_DIR"])
            .never_says(&[RAN]);
    }
}

/// VERIFIES jail:masked-folder-keeps-named-parts
#[test]
fn masked_folder_keeps_named_parts() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    fx.write("~/.demo/login.json", &fx.secret("login"));
    fx.write("~/.demo/history/old", "old\n");
    fx.config("[jail]\nmasked = [{ path = \"~/.demo\", keep = [\"history\"] }]\n");

    let script = "ls -A ~/.demo; cat ~/.demo/history/old; echo new > ~/.demo/history/new; echo x > ~/.demo/other";
    let outcome = fx.jail(&project, script).go().exits(0);

    assert_eq!(outcome.stdout, "history\nold\n");
    assert_eq!(fx.read("~/.demo/history/new"), "new\n");
    assert!(
        !fx.exists("~/.demo/other"),
        "the masked folder is not private"
    );

    // Each kept folder that is missing exists on the host after the start.
    fx.config("[jail]\nmasked = [{ path = \"~/.demo\", keep = [\"plans\", \"tasks\"] }]\n");
    fx.jail(&project, "echo new > ~/.demo/plans/new")
        .go()
        .exits(0);
    assert_eq!(fx.read("~/.demo/plans/new"), "new\n");
    assert!(fx.path("~/.demo/tasks").is_dir(), "no folder on the host");

    // Two lists can also show a path inside the folder.
    for (path, text) in [("settings.json", "set\n"), ("log", "old\n")] {
        fx.write(format!("~/.demo/{path}"), text);
    }
    fx.config(
        "[jail]\nmasked = [{ path = \"~/.demo\", keep = [\"history\"] }]\nread_only = [\"~/.demo/settings.json\"]\n\
         writable = [{ path = \"~/.demo/log\", kind = \"file\" }]\n",
    );
    let commands = [
        "grep -q set ~/.demo/settings.json",
        "echo x >> ~/.demo/settings.json",
        "echo new >> ~/.demo/log",
        "cat ~/.demo/login.json",
        "test \"$(ls -A ~/.demo | tr '\\n' ' ')\" = 'history log settings.json '",
    ];
    let expected = [true, false, true, false, true];
    assert_eq!(fx.can(&project, &commands), expected);
    assert_eq!(fx.read("~/.demo/settings.json"), "set\n");
    assert_eq!(fx.read("~/.demo/log"), "old\nnew\n");

    // The same holds in each kind of parent, also while the host changes the
    // folder during the session.
    for (list, parent) in [
        ("", "~"),
        ("writable = [\"~/writable\"]\n", "~/writable"),
        ("read_only = [\"~/read_only\"]\n", "~/read_only"),
    ] {
        fx.write(format!("{parent}/now/login.json"), &fx.secret("login"));
        fx.write(format!("{parent}/now/history/old"), "old\n");
        let later = fx.path(format!("{parent}/later"));
        fx.config(&format!(
            "[jail]\n{list}masked = [{{ path = \"{parent}/now\", keep = [\"history\"] }}, {{ path = \"{parent}/later\", keep = [] }}]\n"
        ));
        let mut session = fx.session(&project);
        // Where a list shows the parent, the program made the missing folder on
        // the host. The home folder is private, so there it can also show an
        // empty folder only in the jail, or no folder.
        if parent != "~" || later.exists() {
            let mode = fs::metadata(&later).expect("the folder is on the host");
            assert_eq!(mode.permissions().mode() & 0o777, 0o700, "{parent}");
            fs::write(later.join("login.json"), fx.secret("login")).expect("a file");
        }
        fx.write(format!("{parent}/now/new.json"), &fx.secret("login"));
        fx.follow(&project, &mut session);
        let show = format!(
            "ls -A {parent}/now; cat {parent}/now/history/old; ls -A {parent}/later 2>/dev/null; true"
        );
        let shown = (0, "history\nold\n".to_owned());
        assert_eq!(session.run(&show), shown, "{parent}");
        if parent != "~" {
            assert!(session.can(&format!("test -d {parent}/later")), "{parent}");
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
    fx.config("[jail]\nread_only = [\"~/.agent\"]\n");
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
    thread::spawn(move || {
        while let Ok((mut client, _)) = listener.accept() {
            // A client can go at any time.
            let _ = client.write_all(b"open");
        }
    });
    let ask = "import socket, sys\ns = socket.socket(socket.AF_UNIX)\ntry:\n    s.connect('\\0' + sys.argv[1])\n    print(s.recv(9).decode())\nexcept OSError:\n    print('closed')\n";
    let ask = ["python3", "-c", ask, &name];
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

    // After a stop signal, the command can still save its state.
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    fx.script(project.join("saves"), &format!("#!/bin/sh\n{SAVES}\n"));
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

    fx.config("tools = [\"one\"]\n[jail.env]\nTOOL_MODE = \"mine\"\n");
    assert_eq!(values(&bar), "unset mine unset\n");

    fx.config("tools = [\"one\", \"two\"]\n");
    fx.jail(&bar, RUNS)
        .go()
        .exits(78)
        .stderr_says(&["TOOL_MODE", "one", "two"])
        .never_says(&[RAN]);
}

/// VERIFIES jail:variables-of-the-caller-pass
#[test]
fn variables_of_the_caller_pass() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    fx.config("[jail]\nremove_env = [\"MY_KEY\"]\nenv = { BOTH = \"configured\" }\n");

    let outcome = fx
        .ab(&["run", "--", "env"])
        .dir(&project)
        .env("SESSION_NAME", "blue")
        .env("MY_KEY", fx.secret("key"))
        .env("BOTH", "caller")
        .go()
        .exits(0);

    let lines: Vec<&str> = outcome.stdout.lines().collect();
    assert!(lines.contains(&"SESSION_NAME=blue"), "{lines:#?}");
    assert!(lines.contains(&"BOTH=configured"), "{lines:#?}");
    assert!(
        !lines.iter().any(|line| line.starts_with("MY_KEY")),
        "{lines:#?}"
    );
}
