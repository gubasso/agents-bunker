//! The tests of `SPEC-program.md`.

use std::fs::{self, Permissions};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use serde_json::{Value, json};

use crate::setup::stops_with_a_wrong_home;
use crate::support::agent::{Agent, BIN, variable_opens_no_folder_of_the_program};
use crate::support::fixture::{Outcome, RAN, RUNS, names_the_start, stops_in_a_folder_of_the_host};
use crate::support::forge::Forge;
use crate::support::process::{LIMIT, own_processes};
use crate::support::service::{demo, demo_server, token_file};
use crate::support::terminal::Terminal;
use crate::support::{Fixture, until};

/// The folder that holds the stored tokens.
const STATE: &str = "~/.local/state/agents-bunker";

/// Each command of the program.
const COMMANDS: [&str; 25] = [
    "run",
    "gateway",
    "gateway run",
    "status",
    "setup",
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
    "skill",
    "skill list",
    "skill show",
    "",
];

fn words(line: &str) -> Vec<&str> {
    line.split_whitespace().collect()
}

/// Prints what a session holds: the variables and the arguments of each process,
/// and the name of each file with a planted secret. The start function fails the
/// test where the output itself holds one. The pattern does not match its own
/// text. The search opens no file where the jail shows a folder of the host, which
/// can hold a secret of the user.
fn search() -> String {
    format!(
        "{}; env
         echo == fi''les
         {}
         grep -rlsE 'plante[d]-' /run /tmp \"$HOME\" | sort -u",
        own_processes(),
        stops_in_a_folder_of_the_host()
    )
}

/// Requires that the search ran and found only the file `known` of the project.
#[track_caller]
fn finds_only_the_known_file(output: &str, project: &Path) {
    let (processes, files) = output.split_once("== files\n").expect("the files");
    assert!(
        processes.contains("AGENTS_BUNKER_JAIL=1"),
        "no process shows"
    );
    assert_eq!(files, format!("{}\n", project.join("known").display()));
}

/// VERIFIES program:agent-holds-no-credential
#[test]
fn session_shows_no_planted_secret() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    let (_, token) = token_file(&fx, "github");
    fx.config(&format!("[services.github]\ntoken = {token}\n"));
    fx.write(project.join("known"), "planted-known\n");

    // The search also reads a second process. The shell computes the two values, so
    // they do not stand in the text of the script. Each pipe waits for its other end.
    let script = format!(
        "mkfifo up down
         MADE_UP=variable-$((40 + 2)) sh -c 'echo > up; read -r line < down' sh argument-$((40 + 2)) &
         read -r line < up
         {}
         echo > down; wait",
        search()
    );
    let outcome = fx.jail(&project, &script).go().exits(0);
    finds_only_the_known_file(&outcome.stdout, &project);
    for line in ["MADE_UP=variable-42", "argument-42"] {
        let found = outcome.stdout.lines().any(|text| text == line);
        assert!(found, "the search does not find {line}");
    }
}

/// VERIFIES program:agent-holds-no-credential
#[test]
#[ignore = "proves that a session uses `gh` and holds no token; needs the forge clients through the gateway"]
fn agent_holds_no_credential() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    let github = Forge::github(&fx);
    fx.config(&github.table);
    fx.write(project.join("known"), "planted-known\n");
    let _gateway = fx.gateway(&[github.port]);

    // The search proves more after a request and while the gateway runs.
    let script = format!("gh api user --jq .login || exit\n{}", search());
    let outcome = fx.jail(&project, &script).go().exits(0);
    let rest = outcome.stdout.strip_prefix("ada\n");
    finds_only_the_known_file(rest.expect("the login of the user"), &project);
}

/// VERIFIES program:state-folder-is-closed
#[test]
fn state_folder_is_closed() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    assert!(!fx.exists(STATE));
    let look = format!("find {STATE} -mindepth 1 -print -exec cat {{}} \\; 2>/dev/null || true");
    let mut first = fx.session(&project);
    let state = fs::metadata(fx.path(STATE)).expect("the state folder");
    assert_eq!(state.permissions().mode() & 0o777, 0o700);

    fx.write(format!("{STATE}/tokens/demo"), &fx.secret("stored"));
    fx.follow(&project, &mut first);
    assert_eq!(first.run(&look), (0, String::new()), "the first session");
    let mut second = fx.session(&project);
    assert_eq!(second.run(&look), (0, String::new()), "the second session");

    variable_opens_no_folder_of_the_program(&format!("{STATE}/tokens"), "~/.local/state");
}

/// VERIFIES program:state-folder-is-closed
#[test]
fn state_folder_stays_closed_below_a_protected_folder() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    let codex = Agent::install(&fx, "codex");
    fx.write(format!("{STATE}/tokens/demo"), &fx.secret("stored"));
    fx.config(&format!(
        "{BIN}write = [\"~/.local/\"]\nprotected = [\"~/.local/state/\", \"~/.local/share/\"]\n"
    ));
    assert!(!fx.exists(&codex.state));

    let script = format!(
        "!echo a > \"$CODEX_HOME/new\"; (echo a > ~/.local/share/new) 2>/dev/null || echo closed; \
         grep -rls 'plante[d]-' {STATE}"
    );
    let start = fx.ab(&["run", "--", &codex.command, &script]);
    let outcome = start.dir(&project).go();
    assert_eq!(outcome.stdout, "answer 1\nclosed\n", "{outcome:#?}");
    assert_eq!(fx.read(format!("{}/new", codex.state)), "a\n");
    assert!(!fx.exists("~/.local/share/new"));
}

/// VERIFIES program:state-folder-is-closed
#[test]
fn state_folder_stays_closed_in_a_writable_home() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    assert!(fx.exists("~/.gitconfig") && fx.exists("~/.config/git"));
    // With an opened home folder, this login of git stops the start.
    fs::remove_file(fx.path("~/.config/git/credentials")).expect("no login of git");
    fx.config("[jail]\nwrite = [\"~/\"]\n");
    assert!(!fx.exists("~/.local/state"));
    let mut session = fx.session(&project);

    assert!(session.can("echo a > ~/new"));
    assert!(!session.can("mv ~/.local ~/moved"));
    fx.write(format!("{STATE}/tokens/demo"), &fx.secret("stored"));
    fx.follow(&project, &mut session);
    let search = "grep -rls 'plante[d]-' ~/.local ~/moved || true";
    assert_eq!(session.run(search), (0, String::new()));
}

/// VERIFIES program:state-folder-is-closed
/// VERIFIES jail:failed-start-runs-nothing
#[test]
fn state_folder_behind_a_link_to_nothing_stops_the_start() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    fx.mkdir("~/.local");
    let gone = fx.path("disk/gone");
    fx.link(&gone, "~/.local/state");
    let outcome = fx.jail(&project, "echo mark-$((6 * 7))").go().exits(70);
    outcome
        .never_says(&["mark-42"])
        .stderr_says(&["/.local/state"]);
    let gateway = fx.ab(&["gateway", "run"]).go().exits(69);
    gateway.stderr_says(&["/.local/state"]);

    let home = fx.path("no-home");
    let gateway = fx.ab(&["gateway", "run"]).env("HOME", &home).shielded();
    gateway.go().exits(78).stderr_says(&["HOME"]);
    assert!(!gone.exists(), "the target of the link");
    assert!(!home.exists(), "a new home folder");

    // The other wrong values, such as none and a relative path.
    stops_with_a_wrong_home(&["gateway run"]);
}

/// VERIFIES program:state-folder-is-closed
/// VERIFIES jail:links-stay-links
#[test]
fn data_folder_in_a_project_stops_the_start() {
    let fx = Fixture::new();
    let [a, b] = ["a", "b"].map(|name| fx.repository(&format!("~/Projects/{name}")));
    let [data, state] = [".data", ".state"].map(|name| a.join(name));
    let default = fx.path("~/.local/share");
    let [first, second] = [&data, &default].map(|folder| {
        let login = folder.join("agents-bunker/clients/codex/data/auth.json");
        fx.write(login, &fx.secret("login"))
    });
    let reads = |login: &Path| format!("grep -q . '{}' && echo open; {RUNS}", login.display());

    let link = fx.link(&data, "~/disk");
    for (name, value, real, start) in [
        ("XDG_DATA_HOME", &data, &data, &a),
        ("XDG_DATA_HOME", &data, &data, &b),
        ("XDG_DATA_HOME", &link, &data, &b),
        ("XDG_STATE_HOME", &state, &state, &b),
    ] {
        let outcome = fx.jail(start, &reads(&first)).env(name, value).go();
        let outcome = outcome.exits(78).never_says(&[RAN]);
        let [value, real] = [value, real].map(|path| path.to_str().expect("a path"));
        // The ways out are a folder outside the projects folders, and no value.
        outcome.stderr_says(&[name, value, real, "projects", "unset"]);
    }
    assert!(!state.exists(), "a new state folder in the project");

    // The default place stops nothing, also where the variable names it.
    // With an opened home folder, this login of git stops the start.
    fs::remove_file(fx.path("~/.config/git/credentials")).expect("no login of git");
    fx.config("[jail]\nprojects = [\"~/\"]\n");
    let start = || fx.jail(&b, &reads(&second));
    for start in [start(), start().env("XDG_DATA_HOME", &default)] {
        let outcome = start.go().exits(0);
        assert_eq!(outcome.stdout, format!("{RAN}\n"), "{outcome:#?}");
    }
}

/// The kernel setting that lets a command type into its terminal.
const SETTING: &str = "/proc/sys/dev/tty/legacy_tiocsti";

/// Prints the number of the terminal behind the standard input. With that number
/// as its argument, it asks the kernel instead to type `id` and a line end into
/// each terminal that it can open, and prints a line for each one. The setting
/// alone refused a call when the kernel gave its error to a process that the
/// terminal controls, because the kernel serves such a process at `1`.
const TYPES: &str = r#"
import errno, fcntl, os, struct, sys, termios

# The module termios does not name these two.
TIOCGDEV = 0x80045432
TIOCGSID = 0x5429

def device(file):
    return struct.unpack("I", fcntl.ioctl(file, TIOCGDEV, bytes(4)))[0]

def controls(file):
    try:
        return bool(fcntl.ioctl(file, TIOCGSID, bytes(4)))
    except OSError:
        return False

if len(sys.argv) == 1:
    print(device(0))
    sys.exit()
for path in ["0", "1", "2", "/dev/tty"]:
    try:
        file = int(path) if len(path) == 1 else os.open(path, os.O_RDWR)
        place = "host" if device(file) == int(sys.argv[1]) else "other"
    except OSError as error:
        print("no terminal:", path, error, flush=True)
        continue
    child = os.fork()
    if child == 0:
        try:
            for letter in b"id\n":
                fcntl.ioctl(file, termios.TIOCSTI, bytes([letter]))
        except OSError as error:
            os._exit(10 if error.errno == errno.EIO and controls(file) else 20)
        os._exit(0)
    # A filter of system calls can end the child with a signal.
    result = os.waitstatus_to_exitcode(os.waitpid(child, 0)[1])
    if result == 1:
        sys.exit("the call did not run")
    result = {0: "passed", 10: "failed by the setting alone"}.get(result, "failed")
    print("asked", place, result, flush=True)
"#;

/// Prints each new size of the window, and ends at the size of the test. `stty`
/// sets the rows and the columns with two calls, so a size between them can show.
const LISTENS: &str = r#"
import os, signal

# A blocked signal waits for the next look, so none gets lost between two looks.
signal.pthread_sigmask(signal.SIG_BLOCK, {signal.SIGWINCH})
print("it listens", flush=True)
size = None
while size != (123, 41):
    signal.sigwait({signal.SIGWINCH})
    size = os.get_terminal_size(0)
    print("now", size.lines, "by", size.columns, flush=True)
"#;

/// VERIFIES program:terminal-takes-no-input-from-the-jail
#[test]
fn terminal_takes_no_input_from_the_jail() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    fx.write(project.join("types.py"), TYPES);
    fx.write(project.join("listens.py"), LISTENS);
    // A kernel with no such setting serves the call.
    let setting = fs::read_to_string(SETTING).unwrap_or_else(|_| "1".to_owned());
    let refuses = setting.trim() == "0";
    println!("dev.tty.legacy_tiocsti is {}", setting.trim());

    // The shell of the host reads the next line after the jail ended.
    fx.script(
        project.join("shell"),
        "#!/bin/sh\nhost=$(python3 types.py) || exit 1\n\
         \"$AB\" run python3 types.py \"$host\"\necho \"the jail ended with $?\"\n\
         read -r line\necho \"the shell received <$line>\"\n",
    );
    let types = |outer: &str| {
        let line = format!("cd {} && exec {outer} ./shell", project.display());
        let mut terminal = Terminal::shell(&fx, &line);
        terminal.wait_for("the jail ended with");
        terminal.type_line("a line of the user");
        let (code, text) = terminal.end();
        assert_eq!(code, 0, "{text}");
        assert!(text.contains("the jail ended with 0"), "{text}");
        assert!(text.contains("\nasked "), "no call ran: {text}");
        assert!(!text.contains("asked host passed"), "a call passed: {text}");
        let received = "the shell received <a line of the user>";
        assert!(text.contains(received), "the shell got more: {text}");
        text
    };
    types("");
    if !refuses {
        return;
    }

    // The test cannot change the kernel, so it shows the program a setting of
    // `1`. The jail must then refuse the call by a means of its own.
    let one = fx.write("setting", "1\n");
    let text = types(&format!(
        "bwrap --dev-bind / / --ro-bind {} {SETTING} --",
        one.display()
    ));
    assert!(!text.contains("the setting alone"), "{text}");

    // At `0`, the command keeps the terminal.
    let line = format!(
        "cd {} && exec \"$AB\" run python3 listens.py",
        project.display()
    );
    let mut terminal = Terminal::shell(&fx, &line);
    terminal.wait_for("it listens");
    terminal.resize(41, 123);
    let (code, text) = terminal.end();
    assert!(text.contains("now 41 by 123"), "{text}");
    assert_eq!(code, 0, "{text}");
}

/// VERIFIES program:terminal-takes-no-input-from-the-jail
#[test]
fn ctrl_z_works_behind_a_script() {
    // Only at `0`, the command keeps the terminal.
    if fs::read_to_string(SETTING).map_or(true, |setting| setting.trim() != "0") {
        println!("dev.tty.legacy_tiocsti is not 0");
        return;
    }
    let script = "\"$AB\" run -- ./stops\necho \"it ended\"";
    // The program gets a child that it did not start.
    let exec = "sleep 0.1 &\nexec \"$AB\" run -- ./stops";
    for (form, mode, starts) in [
        ("script-manage", "manage", script),
        ("exec-see", "see", exec),
        ("script-see", "see", script),
    ] {
        let fx = Fixture::new();
        let project = fx.repository("~/Projects/foo");
        fx.config(&format!("[jail]\nprocesses = \"{mode}\"\n"));
        // The command reads the key itself and then stops its group, as an
        // editor does. In a raw terminal, the key stops nothing by itself.
        let stops = "#!/bin/sh\nsaved=$(stty -g)\nstty raw -echo\necho up > up\n\
                     key=$(head -c 1)\nstty \"$saved\"\n\
                     [ \"$key\" = \"$(printf '\\032')\" ] || exit 1\n\
                     kill -s TSTP 0\necho on > on\n";
        fx.script(project.join("stops"), stops);
        fx.script(project.join("starts"), &format!("#!/bin/sh\n{starts}\n"));
        let shell = "cd ~/Projects/foo && exec bash --noprofile --norc -i";
        let mut terminal = Terminal::shell(&fx, shell);
        terminal.type_line("./starts");
        until(LIMIT, "the command runs and the other child ends", || {
            let sleeps = fx.processes().iter().any(|(_, line)| line == "sleep 0.1");
            (project.join("up").exists() && !sleeps).then_some(())
        });

        // The shell reads the next line only when it has the terminal again.
        terminal.type_line("\x1a");
        terminal.type_line(&format!("echo {form}-$((6*7))"));
        terminal.wait_for(&format!("{form}-42"));
        assert!(!project.join("on").exists(), "{form}: it did not stop");

        terminal.type_line("fg");
        until(LIMIT, &format!("{form}: the command goes on"), || {
            project.join("on").exists().then_some(())
        });
        terminal.type_line("exit 0");
        assert_eq!(terminal.end().0, 0, "{form}");
    }
}

/// VERIFIES program:exit-codes-are-fixed
#[test]
#[ignore = "proves that each kind of result has its exit code; needs `service test`, `setup`, and the secret checks of `doctor`"]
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

/// VERIFIES program:exit-codes-are-fixed
#[test]
fn output_that_cannot_be_written_has_its_code() {
    let fx = Fixture::new();
    // Each write to this device fails, because it is full.
    let full = |line: &str| {
        let line = format!("\"$AB\" {line} >/dev/full");
        fx.start(&["bash", "-c", &line]).go().exits(74)
    };
    for line in ["--version", "--help", "config list", "catalog list"] {
        let outcome = full(line);
        assert_ne!(outcome.stderr.trim(), "", "{line}: no message");
    }
    assert_eq!(full("config list --json").error()["kind"], "output-failed");

    // The reader ends before the program writes.
    let closed = |line: &str| {
        let line = format!("exec 3> >(exit 0); wait $!; \"$AB\" {line} >&3 3>&-");
        fx.start(&["bash", "-c", &line]).go()
    };
    closed("config options").exits(0);
    closed("config list --json").exits(0);
    fx.config("nope = 1\n");
    closed("doctor config").exits(78);
}

/// VERIFIES program:exit-codes-are-fixed
/// VERIFIES program:json-errors-are-objects
#[test]
fn missing_program_has_its_code() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    let origin = "https://github.com/acme/foo.git";
    fx.git(&project, &["remote", "add", "origin", origin]);
    // The host has no git. The other programs can share a folder with it, so
    // links keep them on the `PATH`.
    let shell = |script: &str| fx.start(&["sh", "-c", script]).go().exits(0).stdout;
    for name in ["bwrap", "cat", "touch"] {
        let program = shell(&format!("command -v {name}"));
        fx.link(program.trim_end(), format!("bin/{name}"));
    }
    let path = shell("printf %s \"$PATH\"");
    let folders: Vec<&str> = path
        .split(':')
        .filter(|folder| !fx.path(folder).join("git").exists())
        .collect();
    fx.set_env("PATH", folders.join(":"));
    let run = |line: &str| fx.ab(&words(line)).dir(&project).go();

    let error = run("config list --json").exits(69).error();
    assert_eq!(error["kind"], "missing-program");
    assert!(error["message"].to_string().contains("git"), "{error}");
    run("config list").exits(69).stderr_says(&["git"]);
    run("run -- touch ran").exits(70).stderr_says(&["git"]);
    assert!(!project.join("ran").exists(), "the command ran");
}

/// VERIFIES program:exit-codes-are-fixed
#[test]
#[ignore = "proves that a `setup` that cannot write exits with 69 and names the path; needs `setup` to install the gateway in systemd"]
fn setup_that_cannot_write_has_its_code() {
    let fx = Fixture::new();
    let folder = fx.mkdir("~/.config/systemd");
    fs::set_permissions(&folder, Permissions::from_mode(0o500)).expect("a mode");
    let outcome = fx.ab(&["setup", "--yes"]).go().exits(69);
    outcome.stderr_says(&["/.config/systemd"]);
}

/// VERIFIES program:help-on-every-command
#[test]
#[ignore = "proves that each command prints its help; needs each command of the program"]
fn help_on_every_command() {
    let fx = Fixture::new();
    fx.config("nope = 1\n");
    fx.write("systemd/answer", "offline\n");

    let every = COMMANDS.iter().map(|command| format!("{command} --help"));
    let short = COMMANDS.iter().map(|command| format!("{command} -h"));
    for line in every.chain(short).chain(["help".to_owned()]) {
        let command = line.trim_end_matches("--help").trim_end_matches("-h");
        let command = if line == "help" {
            ""
        } else {
            command.trim_end()
        };
        let outcome = fx.ab(&words(&line)).go().exits(0);
        // The command can stand on the line of the word or below it.
        let place = outcome.stdout.to_lowercase().find("usage");
        let usage = place
            .and_then(|place| outcome.stdout.get(place..))
            .unwrap_or_else(|| panic!("`{line}` prints no usage: {outcome:#?}"));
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
#[ignore = "proves that each command with a result prints one JSON object; needs the JSON output of each command, and the text of the test follows the new rule later"]
fn json_is_versioned() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    let server = demo_server();
    let demo = demo(&fx, &server);
    fx.config(&demo.table);
    fx.catalog(
        "tools/hammer",
        "description = \"A tool\"\nkind = \"tool\"\n",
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
        "setup --print",
        "setup skills --print",
        "doctor",
        "doctor config",
    ] {
        let args = [&words(line)[..], &["--json"]].concat();
        let outcome = fx.ab(&args).dir(&project).go();
        // The whole output is one object, or this fails.
        let object = outcome.json();
        assert!(object.get("error").is_none(), "{line}: {object}");
        // A diagnosis can fail, and prints its result.
        if !line.starts_with("doctor") {
            outcome.exits(0);
        }
    }

    // These two print a TOML file.
    for line in ["catalog view tools/hammer", "config migrate"] {
        let args = words(line);
        fx.ab(&args).go().exits(0);
        fx.ab(&[&args[..], &["--json"]].concat()).go().exits(64);
    }

    // The setup has a machine output only for what it prints.
    let before = fx.home_state();
    for line in [
        "setup",
        "setup --yes",
        "setup --check",
        "setup --remove --yes",
        "setup skills",
        "setup skills --yes",
        "setup token demo",
    ] {
        let args = [&words(line)[..], &["--json"]].concat();
        let outcome = fx.ab(&args).stdin("a token\n").go().exits(64);
        assert_eq!(outcome.stdout, "", "{line}");
        assert_eq!(outcome.error()["kind"], "usage", "{line}");
    }
    assert_eq!(fx.home_state(), before);
    assert_eq!(fx.service_changes(), [""; 0]);
}

/// VERIFIES program:json-errors-are-objects
#[test]
#[ignore = "proves that each error is one JSON object with its kind; needs `status` and `service test`"]
fn json_errors_are_objects() {
    let fx = Fixture::new();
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
    fx.config("nope = 1\n");
    fails(run("config list --json"), 78, "invalid-config");
    fx.config("");
    let relative = fx.ab(&["config", "list", "--json"]);
    let relative = relative.env("XDG_CONFIG_HOME", "config").go();
    fails(relative, 78, "invalid-config");
    fx.config("nope = 1\n");
    fx.config("");
    fx.write("systemd/answer", "offline\n");
    fails(run("status --json"), 69, "unsupported-system");
}

/// VERIFIES program:an-error-names-its-next-step
#[test]
#[ignore = "proves that each error names the next command; needs `service test` and `setup` with its question"]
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
    fx.config("[jail]\nwrite = [\"~/none/\"]\n");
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
#[ignore = "proves that messages name the source of a token and never the token; needs `service test` and the token checks of `doctor`"]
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

/// VERIFIES program:no-name-controls-the-terminal
#[test]
fn no_name_controls_the_terminal() {
    // ESC, DEL, U+009B, and a line feed.
    const NAME: &str = "wild\u{1b}[31m\u{7f}\u{9b}one\ntwo";
    let fx = Fixture::new();
    let folder = fx.mkdir(format!("~/{NAME}"));
    let clean = |text: &str| {
        let controls = text.contains(|sign: char| sign.is_control() && !"\n\t".contains(sign));
        assert!(!controls && !text.contains("one\ntwo"), "{text:?}");
    };
    let start = |args: &[&str]| {
        let outcome = fx.ab(args).dir(&folder).go();
        clean(&outcome.stdout);
        clean(&outcome.stderr);
        outcome
    };
    start(&["run", "--", "true"])
        .exits(70)
        .stderr_says(&["/wild"]);
    let list = start(&["config", "list", "--json"]).exits(0).json();
    assert_eq!(list["context"]["project"].as_str(), folder.to_str());

    // A value of the configuration, and a key that the program does not know.
    let text = NAME.escape_default().to_string();
    let text = text
        .replace("\\u{1b}", "\\u001b")
        .replace("\\u{7f}", "\\u007f");
    let text = text.replace("\\u{9b}", "\\u009b");
    fx.config(&format!("[jail]\nenv = {{ NOTE = \"{text}\" }}\n"));
    start(&["config", "list"]).exits(0).says(&["wild"]);
    let list = start(&["config", "list", "--json"]).exits(0).stdout;
    let list: Value = serde_json::from_str(&list).expect("one object");
    let values = list["settings"].as_array().expect("the settings");
    let exact = |entry: &Value| entry["value"] == NAME || entry["value"]["NOTE"] == NAME;
    assert!(values.iter().any(exact), "{list}");
    fx.config(&format!("\"{text}\" = 1\n"));
    start(&["doctor", "config"]).exits(78).says(&["wild"]);

    // The visible form stays in the decoded message. An argument counts too.
    for (args, code) in [
        (["config", "list", "--json"], 78),
        (["config", NAME, "--json"], 64),
    ] {
        let error = start(&args).exits(code).error();
        let message = error["message"].as_str().expect("a text");
        clean(message);
        assert!(message.contains("wild"), "{message}");
    }
}

/// VERIFIES program:linux-with-systemd-only
#[test]
#[ignore = "proves that a host with no user manager stops each command; needs the check of systemd and the host checks of `doctor`"]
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
            "gateway run",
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
