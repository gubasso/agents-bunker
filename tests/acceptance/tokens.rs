//! The tests of `SPEC-tokens.md`.

use std::collections::BTreeSet;
use std::fs::{self, Permissions};
use std::io::ErrorKind;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use rustix::process::{Pid, Signal, kill_process_group};
use serde_json::Value;

use crate::support::Fixture;
use crate::support::agent::{BIN, CLIENTS};
use crate::support::fixture::{Outcome, RAN, RUNS, Start};
use crate::support::forge::{Forge, carries};
use crate::support::http::{Answer, Seen, Server, get};
use crate::support::issuer::{APP, Issuer, moment_after};
use crate::support::memory::{ends_with_no_dump, looks, with_core_limit};
use crate::support::process::{
    LIMIT, Running, descendants, own_processes, process_file, signal, throughout, until,
};
use crate::support::service::{DEMO, demo, demo_server, service, token_file};
use crate::support::ssh::make_key;
use crate::support::storage::{RCLONE, Storage, storage_table};
use crate::support::terminal::Terminal;

/// The folder of the stored tokens.
const STORE: &str = "~/.local/state/agents-bunker/tokens";

/// A service of the issuer with the port and the name, which renews its token
/// by `method`.
fn renewed(fx: &Fixture, issuer: &Issuer, name: &str, method: &str, every: &str) -> u16 {
    let more = if method == "rotate" {
        format!("url = \"{}/rotate\"\n", issuer.server.url)
    } else {
        format!(
            "url = \"{}/exchange\"\nissuer = \"{{settings.app}}\"\n",
            issuer.server.url
        )
    };
    let body = format!(
        "[credential.renew]\nmethod = \"{method}\"\nevery = \"{every}\"\ntoken_field = \"token\"\nexpiry_field = \"expires_at\"\n{more}\n{DEMO}"
    );
    let head = if method == "rotate" {
        ""
    } else {
        "settings = [\"app\"]"
    };
    service(fx, name, &issuer.server.url, head, &body).port
}

/// The table of a service that signs its requests.
fn app_table(name: &str, port: u16, key: &str) -> String {
    format!(
        "[services.{name}]\nport = {port}\nsigning_key = {{ file = \"{key}\" }}\nsettings.app = \"{APP}\"\n"
    )
}

fn rotate_table(name: &str, port: u16) -> String {
    format!("[services.{name}]\nport = {port}\nrotate = true\n")
}

fn set_token(fx: &Fixture, more: &[&str], token: &str) -> Outcome {
    let args = [&["setup", "token", "demo"], more].concat();
    fx.ab(&args).stdin(&format!("{token}\n")).go()
}

/// Waits until a request passes with another token than `old`, because the first
/// renewal can end after the gateway listens.
fn wait_for_new_token(issuer: &Issuer, port: u16, old: &str) {
    until(LIMIT, "a new token is in use", || {
        let passed = get(port, "/api/a").status == 200;
        let seen = issuer.server.seen();
        let last = seen.iter().rfind(|seen| seen.method == "GET")?;
        (passed && !carries(last, old)).then_some(())
    });
}

fn mode(path: &Path) -> u32 {
    fs::metadata(path)
        .expect("the path exists")
        .permissions()
        .mode()
        & 0o777
}

/// The checks of `doctor tokens`.
fn checks(fx: &Fixture) -> Vec<Value> {
    let report = fx.ab(&["doctor", "tokens", "--json"]).go().json();
    report["checks"].as_array().expect("the checks").clone()
}

/// VERIFIES tokens:secret-has-a-source
#[test]
#[ignore = "proves that a token comes from a file or a command, and a failed source gives 503; needs the secret sources of the gateway"]
fn secret_has_a_source() {
    let fx = Fixture::new();
    let server = demo_server();
    let demo = service(&fx, "demo", &server.url, "", DEMO);
    let file = fx.path("secrets/demo");
    let show = format!("cat {}", file.display());
    // The first line is the secret.
    fx.write(&file, &format!("{}\nnot the token\n", demo.token));
    let source = |source: &str| {
        fx.config(&format!(
            "[services.demo]\nport = {}\ntoken = {{ {source} }}\n",
            demo.port
        ));
        fx.gateway(&[demo.port])
    };

    for text in [
        format!("file = \"{}\"", file.display()),
        format!("command = \"{show}\""),
        format!("command = \"printf %s \\\"$({show} | head -n 1)\\\"\""),
    ] {
        let _gateway = source(&text);
        server.forget();
        get(demo.port, "/api/a").is(200);
        let seen = server.seen();
        assert_eq!(
            seen[0].header("authorization"),
            format!("Bearer {}", demo.token),
            "{text}"
        );
    }

    server.forget();
    for text in [
        format!("command = \"read -r answer && {show}\""),
        format!("command = \"{show}; exit 1\""),
        // Longer than 30 seconds.
        format!("command = \"sleep 36; {show}\""),
    ] {
        let _gateway = source(&text);
        get(demo.port, "/api/a").is(503);
        assert_eq!(server.lines(), [""; 0], "{text}");
    }

    // The command gives a new token, and the service refuses the old one.
    let next = fx.secret("next");
    let valid = Arc::new(Mutex::new(demo.token));
    let current = Arc::clone(&valid);
    let strict = Server::start(move |seen| {
        let known = carries(seen, &current.lock().expect("the token"));
        Answer::text(if known { 200 } else { 401 }, "")
    });
    let port = service(&fx, "strict", &strict.url, "", DEMO).port;
    fx.config(&format!(
        "[services.strict]\nport = {port}\ntoken = {{ command = \"{show}\" }}\n"
    ));
    let gateway = fx.gateway(&[port]);
    get(port, "/api/a").is(200);
    fx.write(&file, &format!("{next}\n"));
    *valid.lock().expect("the token") = next;
    get(port, "/api/a").is(401);
    get(port, "/api/a").is(200);
    drop(gateway);

    // The password manager is locked until the user unlocks it.
    let unlocked = fx.path("unlocked");
    let _gateway = source(&format!(
        "command = \"test -e {} && {show}\"",
        unlocked.display()
    ));
    get(demo.port, "/api/a").is(503);
    fx.write(&unlocked, "");
    get(demo.port, "/api/a").is(200);
}

/// A user whose agent `foo` can get its login from a key under `logins`.
struct Logins {
    fx: Fixture,
    project: PathBuf,
}

impl Logins {
    /// The agent keeps the token of its pipe in `got` and says that it runs.
    /// With `SEARCH`, it prints each environment of the jail, which holds no token.
    fn new() -> Self {
        let fx = Fixture::new();
        let project = fx.repository("~/Projects/foo");
        for name in ["foo", "bar"] {
            let script = format!(
                "#!/bin/sh\nif test \"$FOO_PIPE\"; then cat \"/dev/fd/$FOO_PIPE\"; else echo none; fi > got\n{RUNS}\ntest -z \"$SEARCH\" && exit\n{}\n",
                own_processes()
            );
            fx.script(format!("bin/{name}"), &script);
        }
        fx.catalog(
            "agents/foo",
            "description = \"Foo\"\ncommand = \"foo\"\n\
             login = { token_env = \"FOO_TOKEN\", pipe_env = \"FOO_PIPE\", token_step = \"foo make-token\" }\n",
        );
        fx.catalog(
            "agents/bar",
            "description = \"Bar\"\ncommand = \"bar\"\nextends = \"foo\"\n",
        );
        Self { fx, project }
    }

    /// Writes the configuration with the source for one agent.
    fn source(&self, agent: &str, source: &str) {
        self.fx
            .config(&format!("{BIN}[logins]\n{agent} = {{ {source} }}\n"));
    }

    fn start(&self, command: &str) -> Start<'_> {
        self.fx.ab(&["run", "--", command]).dir(&self.project)
    }

    /// The token that the last agent got.
    fn got(&self) -> String {
        self.fx.read(self.project.join("got")).trim_end().to_owned()
    }
}

/// VERIFIES tokens:agent-login-has-a-source
/// VERIFIES agents:token-variable-is-handed-over
#[test]
fn agent_login_has_a_source() {
    let user = Logins::new();
    let fx = &user.fx;
    let (one, two) = (fx.secret("one"), fx.secret("two"));
    let file = fx.write("secrets/one", &format!("{one}\nnot the token\n"));
    fs::set_permissions(&file, Permissions::from_mode(0o600)).expect("a mode");
    let calls = user.project.join("calls");
    // The command gets a variable of the caller. It runs in `/`, so a file of the
    // project has no effect on it.
    fx.set_env("SOURCE", file.display().to_string());
    fx.write(user.project.join(".vault"), "of the project\n");
    let command = format!(
        "command = \"pwd >> {}; cat .vault 2>/dev/null; cat $SOURCE\"",
        calls.display()
    );
    user.source("foo", &command);
    for (value, token) in [(None, &one), (Some(""), &one), (Some(two.as_str()), &two)] {
        let start = user.start("foo").env("SEARCH", "yes");
        let start = match value {
            Some(value) => start.env("FOO_TOKEN", value),
            None => start,
        };
        start.go().exits(0).says(&[RAN, "AGENTS_BUNKER_JAIL=1"]);
        assert!(user.got() == *token, "another token");
    }
    assert_eq!(fx.read(&calls), "/\n/\n");
    // A value of the configuration counts before both others. Where the
    // configuration takes the one of the caller away, the key counts.
    let of_env = fx.secret("env");
    for (line, token, reads) in [
        (format!("env = {{ FOO_TOKEN = \"{of_env}\" }}"), &of_env, 2),
        ("remove_env = [\"FOO_TOKEN\"]".to_owned(), &one, 3),
    ] {
        fx.config(&format!("{BIN}{line}\n[logins]\nfoo = {{ {command} }}\n"));
        let start = user.start("foo").env("FOO_TOKEN", &two);
        start.go().exits(0).says(&[RAN]);
        assert!(user.got() == *token, "another token");
        assert_eq!(fx.read(&calls), "/\n".repeat(reads));
    }
    // The key counts for no other agent, and a start inside the jail reads no source.
    user.start("bar").go().exits(0).says(&[RAN]);
    assert_eq!(user.got(), "none");
    fx.jail(&user.project, "\"$AB\" run -- foo")
        .go()
        .exits(0)
        .says(&[RAN]);
    assert_eq!(fx.read(&calls), "/\n".repeat(3));

    // Each start reads the source again, also a long token. An agent file can take
    // its login variable from another one.
    let next = format!("{}{}", fx.secret("next"), "x".repeat(4000));
    user.source("bar", &format!("file = \"{}\"", file.display()));
    for token in [&one, &next] {
        fx.write(&file, &format!("{token}\n"));
        user.start("bar").go().exits(0).says(&[RAN]);
        assert!(user.got() == *token, "another token");
    }
}

/// VERIFIES tokens:agent-login-has-a-source
#[test]
fn key_of_a_login_names_an_agent_with_a_login_variable() {
    let user = Logins::new();
    user.fx.catalog(
        "agents/plain",
        "description = \"Plain\"\ncommand = \"plain\"\n",
    );
    for agent in ["nobody", "plain"] {
        user.source(agent, "command = \"echo one\"");
        let outcome = user.fx.jail(&user.project, RUNS).go().exits(78);
        outcome
            .stderr_says(&[&format!("logins.{agent}")])
            .never_says(&[RAN]);
    }
}

/// VERIFIES tokens:agent-login-has-a-source
#[test]
fn login_file_of_others_stops_the_start() {
    let user = Logins::new();
    let fx = &user.fx;
    let token = fx.secret("one");
    let target = fx.write("secrets/target", &format!("{token}\n"));
    let mode = |bits: u32| {
        fs::set_permissions(&target, Permissions::from_mode(bits)).expect("a mode");
    };
    let link = fx.link(&target, "secrets/login");
    let source = |file: &Path| user.source("foo", &format!("file = \"{}\"", file.display()));
    source(&link);
    mode(0o600);
    user.start("foo").go().exits(0).says(&[RAN]);
    assert!(user.got() == token, "another token");
    for bits in [0o640, 0o620, 0o604, 0o602] {
        mode(bits);
        let outcome = user.start("foo").go().exits(78).never_says(&[RAN]);
        outcome.stderr_says(&["secrets/", "chmod go=", "does not start"]);
    }
    // The value of the caller counts, and no other agent needs the file.
    let other = fx.secret("two");
    let start = user.start("foo").env("FOO_TOKEN", &other);
    start.go().exits(0).says(&[RAN]);
    assert!(user.got() == other, "another token");
    user.start("bar").go().exits(0).says(&[RAN]);

    // A file of root. In a container, the owner can have another number.
    let owner = match fs::metadata("/etc/passwd").expect("the file").uid() {
        0 => "root".to_owned(),
        number => number.to_string(),
    };
    source(&fx.link("/etc/passwd", "secrets/of-root"));
    let outcome = user.start("foo").go().exits(78).never_says(&[RAN]);
    outcome.stderr_says(&[
        "secrets/of-root",
        "does not start",
        "owner",
        &owner,
        "another file",
    ]);
}

/// VERIFIES tokens:agent-login-has-a-source
/// VERIFIES program:output-holds-no-secret
#[test]
fn login_source_that_gives_nothing_stops_the_start() {
    let user = Logins::new();
    let fx = &user.fx;
    let token = fx.secret("one");
    let closed = fx.write("secrets/closed", &token);
    fs::set_permissions(&closed, Permissions::from_mode(0o000)).expect("a mode");
    let empty = fx.write("secrets/empty", "");
    fs::set_permissions(&empty, Permissions::from_mode(0o600)).expect("a mode");
    let missing = fx.path("secrets/missing");
    let file = |path: &Path| format!("file = \"{}\"", path.display());
    // The output has 7613 characters with its line break.
    let long = format!("{token}{}", "x".repeat(7612 - token.len()));
    fx.script(
        "bin/locked",
        &format!("#!/bin/sh\necho {long}\nprintf 'locked:  the vault\\n\\tasks for a key\\n' >&2\nexit 113\n"),
    );
    fx.script("bin/second", &format!("#!/bin/sh\necho\necho {token}\n"));
    // A first line above 8 KiB, and an output above 64 KiB in short lines.
    let wide = fx.write("secrets/wide", &format!("{token}{}\n", "x".repeat(9000)));
    fs::set_permissions(&wide, Permissions::from_mode(0o600)).expect("a mode");
    fx.script(
        "bin/floods",
        &format!("#!/bin/sh\nyes {token} | head -c 102400\nexit 0\n"),
    );
    // The mode of these two does not count, because neither is a file.
    let folder = fx.mkdir("secrets/folder");
    let pipe = fx.path("secrets/pipe");
    fx.start(&["mkfifo", pipe.to_str().unwrap()]).go().exits(0);
    for (path, bits) in [(&folder, 0o755), (&pipe, 0o644)] {
        fs::set_permissions(path, Permissions::from_mode(bits)).expect("a mode");
    }
    // A command does not run in the folder of the caller.
    fx.write(user.project.join("token"), &format!("{token}\n"));
    fx.set_env("EMPTY_DIR", "");
    // The files that hold the token. No file and no log takes an output.
    let holders = || {
        let mut grep = Command::new("grep");
        let grep = grep.args(["-rlsF", &token]).arg(&fx.root).output();
        let found = String::from_utf8(grep.expect("grep starts").stdout).expect("paths");
        found.lines().map(str::to_owned).collect::<BTreeSet<_>>()
    };
    let before = holders();
    for (source, texts) in [
        (file(&missing), &["secrets/missing", "foo make-token"][..]),
        (
            "file = \"$FOO_DIR/token\"".to_owned(),
            &["FOO_DIR", "foo make-token"],
        ),
        (
            "file = \"$EMPTY_DIR/token\"".to_owned(),
            &["EMPTY_DIR", "foo make-token"],
        ),
        (file(&closed), &["secrets/closed"]),
        (file(&empty), &["secrets/empty"]),
        (file(&folder), &["secrets/folder", "regular file"]),
        (file(&pipe), &["secrets/pipe", "regular file"]),
        (
            "command = \"locked\"".to_owned(),
            &[
                "113",
                "locked:  the vault\n\tasks for a key",
                "withheld",
                "terminal",
            ],
        ),
        ("command = \"true\"".to_owned(), &["true", "empty"]),
        ("command = \"second\"".to_owned(), &["second", "empty"]),
        (file(&wide), &["secrets/wide", "first line", "too long"]),
        // This one can take 30 seconds.
        (
            "command = \"floods\"".to_owned(),
            &["floods", "output", "too long"],
        ),
        (
            "command = \"cat token\"".to_owned(),
            &["cat token", "No such file"],
        ),
        (
            "command = \"kill -KILL $$\"".to_owned(),
            &["kill -KILL $$", "signal"],
        ),
    ] {
        user.source("foo", &source);
        let outcome = user.start("foo").go().exits(70);
        let outcome = outcome
            .stderr_says(&["logins.foo", "does not start"])
            .stderr_says(texts)
            .never_says(&[RAN, "7613", "7612", "chmod"]);
        // The message names the exit code and the folder of the command, and an
        // output only where the command wrote one.
        if source.contains("cat token") {
            let words: Vec<&str> = outcome
                .stderr
                .split(|sign: char| !"/._-".contains(sign) && !sign.is_alphanumeric())
                .map(|word| word.trim_end_matches('.'))
                .collect();
            assert!(words.contains(&"/") && words.contains(&"1"), "{outcome:#?}");
        }
        if source.contains("kill") {
            outcome.never_says(&["withheld"]);
        }
        assert_eq!(holders(), before, "{source}");
        // Another command needs no login, also where the agent is a listed one.
        let config = format!("agents = [\"foo\"]\n{BIN}[logins]\nfoo = {{ {source} }}\n");
        fx.config(&config);
        fx.jail(&user.project, RUNS).go().exits(0).says(&[RAN]);
    }
    // The shipped file of Claude Code names its own step.
    fx.script("bin/claude", &format!("#!/bin/sh\n{RUNS}\n"));
    user.source("claude", &file(&missing));
    let outcome = user.start("claude").go().exits(70).never_says(&[RAN]);
    outcome.stderr_says(&["logins.claude", "secrets/missing", "claude setup-token"]);
}

/// VERIFIES tokens:agent-login-has-a-source
#[test]
fn password_manager_asks_only_in_a_terminal() {
    let user = Logins::new();
    let fx = &user.fx;
    let token = fx.secret("one");
    fx.script(
        "bin/asks",
        &format!(
            "#!/bin/sh\necho 'PIN?' >&2\nread -r answer\ntest \"$answer\" = 1234 && echo {token}\n"
        ),
    );
    user.source("foo", "command = \"asks\"");
    let ask = || {
        let line = format!("cd {} && exec \"$AB\" run -- foo", user.project.display());
        let mut terminal = Terminal::shell(fx, &line);
        terminal.wait_for("PIN?");
        terminal
    };
    let asked = |text: &str| text.matches("PIN?").count();
    let script = |start: Start<'_>| {
        let outcome = start.stdin("1234\n").go().exits(70).never_says(&[RAN]);
        outcome.stderr_says(&["logins.foo", "asks", "PIN?"]);
    };

    // An ended process that nobody collected has no command line.
    let ends = |file: &Path| {
        let process = fx.read(file).trim().parse().expect("a process id");
        until(LIMIT, "the process ends", || {
            process_file(process, "cmdline").is_empty().then_some(())
        });
    };

    // With no terminal, a command has 30 seconds. In a terminal, it can take longer.
    let slow = Logins::new();
    let child = slow.fx.path("child");
    let body = format!(
        "#!/bin/sh\nsleep 80 &\necho $! > {}\nsleep 50\necho one\n",
        child.display()
    );
    slow.fx.script("bin/slow", &body);
    slow.source("foo", "command = \"slow\"");
    let mut slow_start = slow.start("foo").command();
    let log = slow.fx.path("log");
    slow_start
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(fs::File::create(&log).expect("a log"));
    let begin = Instant::now();
    let mut slow_start = Running(slow_start.spawn().expect("the program starts"));
    let mut terminal = ask();
    let status = slow_start.wait(LIMIT * 2);
    let time = begin.elapsed().as_secs();
    assert_eq!(status.code(), Some(70), "{}", slow.fx.read(&log));
    assert!((29..=34).contains(&time), "the start ended after {time} s");
    // The limit also ends what the command started.
    ends(&child);
    thread::sleep(Duration::from_secs(35).saturating_sub(begin.elapsed()));
    terminal.type_line("1234");
    let (code, text) = terminal.end();
    assert_eq!(
        (code, asked(&text)),
        (0, 1),
        "the terminal shows the question"
    );
    assert!(user.got() == token, "another token");

    // A wrong answer. The terminal shows the error output one time.
    let mut terminal = ask();
    terminal.type_line("1");
    let (code, text) = terminal.end();
    assert_eq!((code, asked(&text)), (70, 1), "{text}");
    assert!(text.contains("logins.foo") && !text.contains(RAN), "{text}");

    // Ctrl+C ends the command and the start. The command reads nothing, and the
    // terminal stays open, so nothing else ends the command.
    let command = fx.path("command");
    let body = format!(
        "#!/bin/sh\necho $$ > {}\necho 'PIN?' >&2\nexec sleep 80\n",
        command.display()
    );
    fx.script("bin/waits", &body);
    user.source("foo", "command = \"waits\"");
    let line = format!(
        "trap : INT; cd {} && \"$AB\" run -- foo; echo \"ended $?\"; read -r last",
        user.project.display()
    );
    let mut terminal = Terminal::shell(fx, &line);
    terminal.wait_for("PIN?");
    terminal.type_keys("\u{3}");
    terminal.wait_for("ended ");
    ends(&command);
    terminal.type_line("");
    let (_, text) = terminal.end();
    assert!(!text.contains("ended 0") && !text.contains(RAN), "{text}");
    user.source("foo", "command = \"asks\"");

    // The program finds each error of the configuration before it reads the source.
    fx.config(&format!(
        "nope = 1\n{BIN}[logins]\nfoo = {{ command = \"asks\" }}\n"
    ));
    let line = format!("cd {} && exec \"$AB\" run -- foo", user.project.display());
    let (code, text) = Terminal::shell(fx, &line).end();
    assert_eq!((code, asked(&text)), (78, 0), "{text}");
    user.source("foo", "command = \"asks\"");

    script(user.start("foo"));
    // Only one of the two streams is a terminal.
    let log = fx.path("log");
    let line = format!(
        "cd {} && exec \"$AB\" run -- foo 2> {}",
        user.project.display(),
        log.display()
    );
    let (code, text) = Terminal::shell(fx, &line).end();
    assert_eq!((code, asked(&text)), (70, 0), "{text}");
    assert_eq!(asked(&fx.read(&log)), 1);
    // The answer in the pipe stays there for the next reader.
    let line = format!(
        "cd {} && printf '1234\\n' | {{ \"$AB\" run -- foo; echo \"ended $?\"; cat; }}",
        user.project.display()
    );
    let (_, text) = Terminal::shell(fx, &line).end();
    assert!(text.ends_with("ended 70\r\n1234\r\n"), "{text}");
    assert!(asked(&text) == 1 && !text.contains(RAN), "{text}");
}

/// VERIFIES tokens:secret-has-a-source
#[test]
fn limit_of_a_command_holds_after_the_end_of_the_start() {
    let user = Logins::new();
    let fx = &user.fx;
    let numbers = fx.path("numbers");
    // Both processes sleep longer than the test looks for them.
    let body = format!(
        "#!/bin/sh\nsleep 80 &\necho $$ $! > {}-$NAME\nexec sleep 80\n",
        numbers.display()
    );
    fx.script("bin/slow", &body);
    user.source("foo", "command = \"slow\"");
    let runs = |processes: &[u32]| {
        let mut texts = processes.iter().map(|&id| process_file(id, "cmdline"));
        texts.any(|text| !text.is_empty())
    };
    let rows = ["TERM", "KILL", "HUP"].map(|name| {
        let mut start = user.start("foo").env("NAME", name).command();
        start
            .process_group(0)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let mut start = Running(start.spawn().expect("the program starts"));
        let file = format!("{}-{name}", numbers.display());
        let line = until(LIMIT, "the command starts", || {
            let text = fs::read_to_string(&file).ok()?;
            text.ends_with('\n').then_some(text)
        });
        let begin = Instant::now();
        let processes = line
            .split_whitespace()
            .map(|id| id.parse().expect("a number"));
        let processes: Vec<u32> = processes.collect();
        // A process that changes into another program has no command line for a
        // moment. After both changed into `sleep`, only an ended one has none.
        until(LIMIT, "both processes sleep", || {
            let mut texts = processes.iter().map(|&id| process_file(id, "cmdline"));
            texts.all(|text| text == "sleep\n80\n").then_some(())
        });
        if name == "HUP" {
            // A closed terminal sends it to the whole group.
            let group = Pid::from_child(&start.0);
            kill_process_group(group, Signal::HUP).expect("the group gets the signal");
        } else {
            signal(name, start.0.id());
        }
        start.wait(LIMIT);
        (name, begin, processes)
    });
    let left = rows.iter().filter(|(_, begin, processes)| {
        while runs(processes) && begin.elapsed() < Duration::from_secs(34) {
            thread::sleep(Duration::from_millis(50));
        }
        runs(processes)
    });
    let left: Vec<_> = left.map(|(name, ..)| *name).collect();
    assert_eq!(left, [""; 0], "the command still runs after these signals");
}

/// VERIFIES tokens:secret-file-is-hidden-in-the-jail
#[test]
fn login_file_of_a_source_is_hidden() {
    let user = Logins::new();
    let fx = &user.fx;
    let file = fx.write("~/secrets/login", &format!("{}\n", fx.secret("one")));
    fs::set_permissions(&file, Permissions::from_mode(0o600)).expect("a mode");
    fx.write("~/secrets/open", "open\n");
    fx.script(
        "bin/foo",
        "#!/bin/sh\ngrep -q open ~/secrets/open && ! grep -q . ~/secrets/login && echo hidden\n",
    );
    let named = |lists: &str, path: &str| {
        fx.config(&format!(
            "[jail]\n{lists}[logins]\nfoo = {{ file = \"{path}\" }}\n"
        ));
    };
    let config = |lists: &str| named(lists, "~/secrets/login");
    config("show = [\"{bin}/\", \"~/secrets/\"]\n");
    let two = fx.secret("two");
    user.start("foo").go().exits(0).says(&["hidden"]);
    let start = user.start("foo").env("FOO_TOKEN", &two);
    start.go().exits(0).says(&["hidden"]);
    let script = fx.bin.join("foo").display().to_string();
    fx.jail(&user.project, &script)
        .go()
        .exits(0)
        .says(&["hidden"]);

    // The only way out is another place. No agent file can show this file.
    config("show = [\"{bin}/\"]\nwrite = [\"~/secrets/\"]\n");
    let outcome = user.start("foo").go().exits(78);
    outcome
        .stderr_says(&["secrets/login", "move"])
        .never_says(&["hidden", "visible_reason"]);

    // A session could turn a link on the way to the file. The real place is one
    // way out.
    let way = fx.link(fx.path("~/secrets"), "~/work/way");
    let lists = "show = [\"{bin}/\", \"~/secrets/\"]\nwrite = [\"~/work/\"]\n";
    named(lists, "~/work/way/login");
    let turn = format!("ln -sfn ~/work ~/work/way; {RUNS}");
    for start in [user.start("foo"), fx.jail(&user.project, &turn)] {
        let outcome = start.go().exits(78);
        assert_eq!(outcome.stdout, "");
        let path = "~/work/way/login";
        names_the_link(fx, &outcome, path, &["~/work/way"], "~/secrets/login");
        assert_eq!(fs::read_link(&way).expect("the link"), fx.path("~/secrets"));
    }
    named(lists, "~/secrets/login");
    user.start("foo").go().exits(0).says(&["hidden"]);
}

/// VERIFIES tokens:agent-login-has-a-source
/// VERIFIES tokens:secret-file-is-hidden-in-the-jail
#[test]
fn link_that_comes_while_the_source_is_read_stops_the_start() {
    let user = Logins::new();
    let fx = &user.fx;
    fx.write("~/secrets/login", &format!("{}\n", fx.secret("login")));
    fx.mkdir("~/work");
    hide_a_login(fx, "~/work/way/login");
    let start = |command: &str| {
        fx.config(&format!(
            "[jail]\nshow = [\"{{bin}}/\", \"~/secrets/\"]\nwrite = [\"~/work/\"]\n\
             [logins]\nfoo = {{ command = \"{command}\" }}\n"
        ));
        user.start("foo").go()
    };
    start("echo one").exits(0).says(&[RAN]);
    // A session can do the same while the command runs.
    let outcome = start("ln -s ~/secrets ~/work/way; echo one").exits(78);
    names_the_link(
        fx,
        &outcome.never_says(&[RAN]),
        "~/work/way/login",
        &["~/work/way"],
        "~/secrets/login",
    );
    // The same holds for a folder of the program itself.
    fs::remove_file(fx.path("~/work/way")).expect("the link goes");
    fx.set_env("XDG_STATE_HOME", fx.mkdir("~/state"));
    let outcome = start("ln -s ~/gone ~/state/agents-bunker; echo one").exits(70);
    outcome
        .stderr_says(&["/state/agents-bunker"])
        .never_says(&[RAN]);
    assert!(!fx.exists("~/gone"), "the target of the link");
}

/// VERIFIES agents:token-variable-is-handed-over
/// VERIFIES agents:sessions-have-a-folder-of-their-own
#[test]
fn key_of_a_login_closes_the_folder_of_logins() {
    const REASON: &str = "The tool renews its login in this place";
    let user = Logins::new();
    let fx = &user.fx;
    // Each command prints its folder of logins with the entries, and tries to write.
    for name in ["foo", "bar"] {
        fx.script(
            format!("bin/{name}"),
            "#!/bin/sh\necho \"$FOO_LOGIN\"; ls -A \"$FOO_LOGIN\"\n\
             (echo a > \"$FOO_LOGIN/new\" && rm \"$FOO_LOGIN/new\") 2>/dev/null && echo writable; true\n",
        );
    }
    fx.catalog(
        "agents/foo",
        &format!(
            "description = \"Foo\"\ncommand = \"foo\"\nsession.folders = {{ FOO_LOGIN = \"login\" }}\n\
             login = {{ files = [\"$FOO_LOGIN/auth\"], visible_reason = \"{REASON}\", token_env = \"FOO_TOKEN\", pipe_env = \"FOO_PIPE\" }}\n"
        ),
    );
    let folder = format!("{CLIENTS}/foo/login");
    let place = fx.path(&folder).display().to_string();
    let closed = format!("{place}\n");
    fx.config(BIN);
    let outcome = user.start("foo").go().exits(0).stderr_says(&[REASON]);
    assert_eq!(outcome.stdout, format!("{closed}writable\n"));

    let calls = fx.path("calls");
    let key = format!(
        "{{ command = \"echo call >> {}; echo one\" }}",
        calls.display()
    );
    let configure = |agents: &str, keys: &[&str]| {
        let keys: Vec<String> = keys
            .iter()
            .map(|name| format!("{name} = {key}\n"))
            .collect();
        let keys = keys.concat();
        fx.config(&format!("agents = {agents}\n{BIN}[logins]\n{keys}"));
    };
    for exists in [false, true] {
        if exists {
            fx.write(
                format!("{folder}/auth"),
                &format!("{}\n", fx.secret("login")),
            );
        }
        fx.write(&calls, "");
        configure("[\"foo\"]", &["foo"]);
        let outcome = user.start("foo").go().exits(0).never_says(&[REASON]);
        assert_eq!(outcome.stdout, closed, "{exists}");
        // The key counts too where the session does not read its source.
        let outcome = fx.jail(&user.project, "foo").go().exits(0);
        assert_eq!(outcome.stdout, closed, "{exists}: a plain command");
        // The file `bar` extends `foo` and shares its folder, but not its key.
        let outcome = user.start("bar").go().exits(0).never_says(&[REASON]);
        assert_eq!(outcome.stdout, closed, "{exists}: another agent");
        outcome.stderr_says(&["foo", "logins.bar", "agents", "does not stay"]);
        assert_eq!(fx.read(&calls), "call\n", "{exists}");

        // Each of the two ways out ends the message.
        configure("[\"foo\"]", &["foo", "bar"]);
        let outcome = user.start("bar").go().exits(0);
        outcome.never_says(&[REASON, "does not stay"]);
        configure("[]", &["foo"]);
        let outcome = user
            .start("bar")
            .go()
            .exits(0)
            .never_says(&["does not stay"]);
        assert!(outcome.stdout.ends_with("writable\n"), "{outcome:#?}");
        assert_eq!(outcome.stderr.contains(REASON), !exists, "{outcome:#?}");
    }
}

/// VERIFIES tokens:agent-login-has-a-source
#[test]
#[ignore = "proves that `setup --check` names a missing login file; needs `setup --check` with its open steps"]
fn missing_login_file_is_an_open_step() {
    let user = Logins::new();
    let missing = user.fx.path("secrets/missing").display().to_string();
    user.source("foo", &format!("file = \"{missing}\""));
    let outcome = user.fx.ab(&["setup", "--check"]).go().exits(0);
    outcome.says(&[&missing, "foo make-token"]);
}

/// VERIFIES tokens:token-state-is-visible
#[test]
#[ignore = "proves that a login file that others can use is a failure; needs the token checks of `doctor`"]
fn login_file_of_a_source_is_checked() {
    let user = Logins::new();
    let fx = &user.fx;
    let login = fx.write("secrets/login", &format!("{}\n", fx.secret("one")));
    let status = |file: &Path, id: &str| {
        user.source("foo", &format!("file = \"{}\"", file.display()));
        let checks = checks(fx);
        let check = checks.iter().find(|check| check["id"] == id);
        let check = check.unwrap_or_else(|| panic!("no {id}: {checks:?}"));
        (check["status"].clone(), check.to_string())
    };
    for (bits, state) in [
        (0o600, "pass"),
        (0o640, "fail"),
        (0o620, "fail"),
        (0o604, "fail"),
        (0o602, "fail"),
    ] {
        fs::set_permissions(&login, Permissions::from_mode(bits)).expect("a mode");
        let (found, text) = status(&login, "secret-files-private");
        assert_eq!(found, state, "{bits:o}: {text}");
        assert_eq!(text.contains("chmod go="), state == "fail", "{text}");
    }
    let (state, text) = status(Path::new("/etc/passwd"), "secret-files-private");
    assert_eq!(state, "fail", "{text}");
    assert!(text.contains("another file"), "{text}");
    let missing = fx.path("secrets/missing");
    let (state, text) = status(&missing, "token-present");
    assert_eq!(state, "fail", "{text}");
    assert!(text.contains("secrets/missing"), "{text}");
}

/// VERIFIES tokens:agent-login-has-a-source
#[test]
#[ignore = "proves that the user sees which login the next session uses; needs the login check of `doctor agents`"]
fn next_login_of_an_agent_is_named() {
    let user = Logins::new();
    let fx = &user.fx;
    let source = |token: Option<&str>| {
        let start = fx.ab(&["doctor", "agents", "--json"]);
        let start = match token {
            Some(token) => start.env("FOO_TOKEN", token),
            None => start,
        };
        let report = start.go().json();
        let checks = report["checks"].as_array().expect("the checks");
        let own = checks
            .iter()
            .filter(|check| check["id"] == "login-source")
            .map(Value::to_string)
            .filter(|text| text.contains("foo"));
        own.collect::<String>()
    };
    let has = |text: &str, words: &[&str]| {
        assert!(words.iter().all(|word| text.contains(word)), "{text}");
    };
    // No source at all.
    fx.config(BIN);
    has(&source(None), &["logins.foo", "foo make-token"]);
    has(&source(Some(&fx.secret("two"))), &["FOO_TOKEN"]);
    // The check runs no command.
    let mark = fx.path("called");
    user.source("foo", &format!("command = \"touch {}\"", mark.display()));
    has(&source(None), &["logins.foo", "command"]);
    assert!(!mark.exists());
}

/// VERIFIES tokens:secret-file-is-hidden-in-the-jail
/// VERIFIES services:git-servers-over-ssh-are-served
#[test]
fn secret_file_is_hidden_in_the_jail() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    let server = demo_server();
    // The file of the last service does not exist at the start.
    let tables = ["one", "two", "later"].map(|name| {
        let port = service(&fx, name, &server.url, "", DEMO).port;
        format!("[services.{name}]\nport = {port}\ntoken = {{ file = \"~/secrets/{name}\" }}\n")
    });
    fx.write("~/secrets/one", &format!("{}\n", fx.secret("one")));
    fx.write("~/secrets/real", &format!("{}\n", fx.secret("two")));
    fx.link("real", "~/secrets/two");
    fx.write("~/secrets/key", &format!("{}\n", fx.secret("key")));
    fx.write("~/secrets/open", "open\n");
    // A service over SSH names a key.
    let ssh = service(&fx, "three", "ssh://git@git.example", "", DEMO).port;
    let third = format!("[services.three]\nport = {ssh}\nkey = \"~/secrets/key\"\n");
    let issuer = Issuer::start(&fx, Duration::from_mins(10));
    let app = renewed(&fx, &issuer, "app", "signed-exchange", "45m");
    let app = app_table("app", app, "~/secrets/app");
    fx.write("~/secrets/app", &format!("{}\n", fx.secret("app")));
    fx.config(&format!(
        "[jail]\nshow = [\"~/secrets/\", \"~/secrets/*\"]\n{}{third}{app}",
        tables.concat()
    ));

    let outcome = fx
        .jail(
            &project,
            "cd ~/secrets; for name in one two real key app open; do echo \"$name\"; grep -E 'plante[d]|open' $name; done; true",
        )
        .go()
        .exits(0);

    assert_eq!(outcome.stdout, "one\ntwo\nreal\nkey\napp\nopen\nopen\n");
    assert_eq!(
        fx.can(
            &project,
            &["grep -q . ~/secrets/one", "grep -q . ~/secrets/open"]
        ),
        [false, true]
    );

    // During the session, a process of the host replaces each file, and creates
    // the one that did not exist.
    let mut session = fx.session(&project);
    let names = ["one", "real", "key", "app", "later"];
    for name in names {
        fx.replace(
            format!("~/secrets/{name}"),
            &format!("{}\n", fx.secret(name)),
        );
    }
    fx.follow(&project, &mut session);
    for name in ["one", "two", "real", "key", "app", "later"] {
        assert!(
            !session.can(&format!("grep -q . ~/secrets/{name}")),
            "the session shows the new {name}"
        );
    }
    assert!(session.can("grep -q open ~/secrets/open"));
    drop(session);

    // A command could move a file that stands in a folder of the host
    // that it can write.
    let other = fx.repository("~/Projects/bar");
    fx.write("~/work/token", &format!("{}\n", fx.secret("work")));
    fx.write(project.join("token"), &format!("{}\n", fx.secret("own")));
    fx.write(other.join("token"), &format!("{}\n", fx.secret("other")));
    let port = service(&fx, "one", &server.url, "", DEMO).port;
    let token =
        |file: &str| format!("[services.one]\nport = {port}\ntoken = {{ file = \"{file}\" }}\n");
    let key = format!("[services.three]\nport = {ssh}\nkey = \"~/work/token\"\n");
    let work = "[jail]\nwrite = [\"~/work/\"]\n";
    fx.write(
        project.join("keys/token"),
        &format!("{}\n", fx.secret("deep")),
    );
    for (config, place, name, way_out) in [
        (
            format!("{work}{}", token("~/work/token")),
            "~/work",
            "token",
            "folder",
        ),
        (format!("{work}{key}"), "~/work", "token", "folder"),
        (
            token("~/Projects/foo/token"),
            "~/Projects/foo",
            "token",
            "repository",
        ),
        (
            token("~/Projects/foo/keys/token"),
            "~/Projects/foo",
            "keys/token",
            "repository",
        ),
        // A line opens another repository.
        (
            format!(
                "[jail]\nwrite = [\"~/Projects/bar/\"]\n{}",
                token("~/Projects/bar/token")
            ),
            "~/Projects/bar",
            "token",
            "repository",
        ),
    ] {
        fx.config(&config);
        let file = fx.path(place).join(name);
        let text = fx.read(&file);
        // The start also stops for a file that does not exist yet.
        for exists in [true, false] {
            if !exists {
                fs::remove_file(&file).expect("the file goes");
            }
            let outcome = fx.jail(&project, RUNS).go().exits(78).never_says(&[RAN]);
            let outcome = outcome.names_file_and_folder(&place[1..], name);
            let advice = outcome.stderr.split_once("move").map(|(_, text)| text);
            assert!(
                advice.is_some_and(|text| text.contains(way_out)),
                "{outcome:#?}"
            );
        }
        fx.write(&file, &text);
    }
    // The same holds for the place behind a link.
    fx.link(fx.path("~/work/token"), "~/linked");
    fx.config(&format!("{work}{}", token("~/linked")));
    let outcome = fx.jail(&project, RUNS).go().exits(78).never_says(&[RAN]);
    outcome.stderr_says(&["/linked", "/work", "move"]);
    // The home folder of the jail and a hidden folder are no folders of the host,
    // so a secret there does not stop the start.
    let private = "[jail]\nwrite = [\"~/work/\"]\nshow = [\"!~/work/box/\"]\n";
    for (list, file) in [("", "~/token"), (private, "~/work/box/token")] {
        fx.write(file, &format!("{}\n", fx.secret("home")));
        fx.config(&format!("{list}{}", token(file)));
        let read = format!("{RUNS}; ! grep -q . {file} 2>/dev/null");
        let outcome = fx.jail(&project, &read).go().exits(0);
        assert_eq!(outcome.stdout.trim_end(), RAN, "{file}");
    }
    // Another project cannot write the folder.
    fx.config(&token("~/Projects/foo/token"));
    let read = ["grep -q . ~/Projects/foo/token"];
    assert_eq!(fx.can(&other, &read), [false]);
    // A link in place of the file has the message on links.
    fx.write("~/secrets/token", &format!("{}\n", fx.secret("token")));
    fx.link(fx.path("~/secrets/token"), "~/work/token");
    fx.config(&format!("{work}{}", token("~/work/token")));
    let outcome = fx.jail(&project, RUNS).go().exits(78).never_says(&[RAN]);
    let link = ["~/work/token"];
    names_the_link(&fx, &outcome, "~/work/token", &link, "~/secrets/token");
    fx.config(&format!("{work}{}", token("~/secrets/token")));
    fx.jail(&project, RUNS).go().exits(0).says(&[RAN]);

    link_that_a_session_can_change();
    link_that_a_pattern_covers();
    link_in_a_folder_of_another_agent();
    login_in_a_hidden_folder();
    login_in_the_folder_of_the_sessions();
    missing_login_file();
    link_that_a_session_of_another_project_can_change();
}

/// Requires the message on a link that a session can change: the path, one of the
/// forms of the link and the real place apart from the path, a look at the link
/// first, and both ways out. A path can stand there with `~` or in full.
#[track_caller]
fn names_the_link(fx: &Fixture, outcome: &Outcome, path: &str, links: &[&str], real: &str) {
    let text = &outcome.stderr;
    let forms = |path: &str| [path.to_owned(), fx.path(path).display().to_string()];
    let holds = |text: &str, path: &str| forms(path).iter().any(|form| text.contains(form));
    assert!(holds(text, path), "no path {path}: {outcome:#?}");
    let rest = forms(path)
        .iter()
        .fold(text.clone(), |text, form| text.replace(form, ""));
    let named = links.iter().any(|link| *link == path || holds(&rest, link));
    assert!(named, "no link of {links:?}: {outcome:#?}");
    assert!(holds(&rest, real), "no real place {real}: {outcome:#?}");
    let first = ["make sure", "check"];
    let looks = first.iter().any(|word| text.contains(word));
    assert!(looks, "no look at the link: {outcome:#?}");
    assert!(text.contains("move"), "no move of the link: {outcome:#?}");
    assert!(text.contains("wildcard"), "no word on lines: {outcome:#?}");
}

/// Takes the agent file of `hide_a_login` away, which counts in each session.
fn hide_no_login(fx: &Fixture) {
    let _ = fs::remove_file(fx.path("~/.config/agents-bunker/agents/demo.toml"));
}

/// An agent file that hides a login file.
fn hide_a_login(fx: &Fixture, path: &str) {
    let text = "description = \"An agent\"\ncommand = \"demo\"\n";
    fx.catalog(
        "agents/demo",
        &format!("{text}login.files = [\"{path}\"]\n"),
    );
}

/// Requires one line on stderr, which a start prints where a service is enabled and
/// the gateway does not run.
#[track_caller]
fn says_only_that_no_gateway_runs(outcome: &Outcome, case: &str) {
    let text = outcome.stderr.to_lowercase();
    let words = ["gateway", "not run", "agents-bunker doctor"];
    let right = words.iter().all(|word| text.contains(word));
    assert!(right && text.lines().count() == 1, "{case}: {outcome:#?}");
}

fn link_that_a_session_can_change() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    for name in ["jira", "rclone.conf", "login"] {
        fx.write(
            format!("~/secrets/{name}"),
            &format!("{}\n", fx.secret(name)),
        );
    }
    fx.link(fx.path("~/secrets"), "~/.tool/a/s");
    fx.link(fx.path("~/secrets"), "~/s");
    fx.link(fx.path("~/.tool/a/s/jira"), "~/t");
    let lists = "[jail]\nwrite = [\"~/.tool/\"]\nshow = [\"~/secrets/\"]\n";
    let port = service(&fx, "one", "http://127.0.0.1:1", "", DEMO).port;
    let configure = |kind: &str, path: &str| {
        hide_no_login(&fx);
        match kind {
            "token" => fx.config(&format!(
                "{lists}[services.one]\nport = {port}\ntoken = {{ file = \"{path}\" }}\n"
            )),
            "rclone" => {
                let more = format!("rclone_config = \"{path}\"\n");
                let (_, table) = storage_table(&fx, "store", "vault:", &more);
                fx.config(&format!("{lists}{table}"))
            }
            _ => {
                hide_a_login(&fx, path);
                fx.config(&format!("agents = [\"demo\"]\n{lists}"))
            }
        }
    };
    for (kind, path, real) in [
        ("token", "~/.tool/a/s/jira", "~/secrets/jira"),
        ("token", "~/t", "~/secrets/jira"),
        ("rclone", "~/.tool/a/s/rclone.conf", "~/secrets/rclone.conf"),
        ("login", "~/.tool/a/s/login", "~/secrets/login"),
    ] {
        configure(kind, path);
        let outcome = fx.jail(&project, RUNS).go().exits(78).never_says(&[RAN]);
        names_the_link(&fx, &outcome, path, &["~/.tool/a/s"], real);
    }
    for (kind, name) in [("token", "jira"), ("login", "login")] {
        configure(kind, &format!("~/s/{name}"));
        let outcome = fx.jail(&project, RUNS).go().exits(0).says(&[RAN]);
        if kind == "token" {
            says_only_that_no_gateway_runs(&outcome, name);
        } else {
            assert_eq!(outcome.stderr, "", "{name}");
        }
        let reads = [name, "rclone.conf"].map(|name| format!("grep -q . ~/secrets/{name}"));
        let reads = reads.each_ref().map(String::as_str);
        assert_eq!(fx.can(&project, &reads), [false, true], "{name}");
    }
}

fn link_that_a_pattern_covers() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    fs::remove_file(fx.path("~/.config/git/credentials")).expect("no login of git");
    let target = fx.mkdir("~/secrets");
    fx.write(target.join("jira"), &format!("{}\n", fx.secret("jira")));
    let port = service(&fx, "one", "http://127.0.0.1:1", "", DEMO).port;
    let configure = |line: &str, link: &str| {
        fx.link(&target, link);
        fx.config(&format!(
            "[jail]\nshow = [\"~/\"]\nwrite = [{line}]\n[services.one]\nport = {port}\ntoken = {{ file = \"{link}/jira\" }}\n"
        ));
    };
    let stops = |link: &str| {
        let outcome = fx.jail(&project, RUNS).go();
        assert_eq!(outcome.code, 78, "{link}: {outcome:#?}");
        let path = format!("{link}/jira");
        names_the_link(&fx, &outcome, &path, &[link], "~/secrets/jira");
        outcome.never_says(&[RAN])
    };
    for (line, link) in [
        ("*.log", "~/x/a.log/s"),
        ("target/", "~/x/target/s"),
        ("**/logs/", "~/x/logs/s"),
        ("~/*.log", "~/s"),
        // The link stands deeper in the folder.
        ("*.log", "~/x/a.log/in/s"),
    ] {
        configure(&format!("\"{line}\""), link);
        stops(link);
    }
    for (line, link) in [
        ("*.log", "~/s"),
        ("target/", "~/x/other/s"),
        ("~/logs/*.log", "~/s"),
        // Only the name of the link itself matches.
        ("target/", "~/target"),
    ] {
        configure(&format!("\"{line}\""), link);
        let outcome = fx.jail(&project, RUNS).go();
        assert_eq!(outcome.code, 0, "{line}, {link}: {outcome:#?}");
        says_only_that_no_gateway_runs(&outcome, &format!("{line}, {link}"));
        let read = ["grep -q . ~/secrets/jira"];
        assert_eq!(fx.can(&project, &read), [false], "{line}, {link}");
    }

    // The line stands in a tool file that is not in use.
    configure("", "~/x/a.log/s");
    fx.catalog(
        "tools/idle",
        "description = \"Not in use\"\nkind = \"tool\"\nshow = [\"~/\"]\nwrite = [\"*.log\"]\n",
    );
    stops("~/x/a.log/s");
}

fn link_in_a_folder_of_another_agent() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/bar");
    fx.write("~/secrets/jira", &format!("{}\n", fx.secret("jira")));
    fx.catalog(
        "agents/foo",
        "description = \"Not in use\"\ncommand = \"foo\"\nsession.folders = { FOO_HOME = \"data\" }\n",
    );
    let link = "~/.local/share/agents-bunker/clients/foo/data/s";
    fx.link(fx.path("~/secrets"), link);
    let port = service(&fx, "one", "http://127.0.0.1:1", "", DEMO).port;
    fx.config(&format!(
        "[jail]\nshow = [\"~/secrets/\"]\n[services.one]\nport = {port}\ntoken = {{ file = \"{link}/jira\" }}\n"
    ));
    let outcome = fx.jail(&project, RUNS).go().exits(78).never_says(&[RAN]);
    let path = format!("{link}/jira");
    names_the_link(&fx, &outcome, &path, &[link], "~/secrets/jira");
}

/// The folder of the login stands in a folder that the session can write, with a
/// git repository around it or not, or in the repository of the session.
fn login_in_a_hidden_folder() {
    for place in ["folder", "home repository", "own repository"] {
        let fx = Fixture::new();
        let project = fx.repository("~/Projects/foo");
        fx.catalog(
            "agents/hides",
            "description = \"Not in use\"\ncommand = \"hides\"\nhidden_folders = [\"~/.foo/state\"]\n\
             login.files = [\"~/.foo/state/login\"]\n",
        );
        if place == "own repository" {
            fx.link(fx.mkdir(project.join("state")), "~/.foo/state");
        } else {
            fx.config("[jail]\nwrite = [\"~/.foo/\"]\n");
        }
        if place == "home repository" {
            fx.git(&fx.home, &["init", "--quiet"]);
        }
        fx.write("~/.foo/state/login", &format!("{}\n", fx.secret("login")));
        let outcome = fx.jail(&project, RUNS).go();
        if place == "own repository" {
            let outcome = outcome.exits(78).never_says(&[RAN]);
            outcome.stderr_says(&["state/login", "move"]);
        } else {
            assert_eq!(outcome.code, 0, "{place}: {outcome:#?}");
        }
    }
}

/// A session can write the folder of its agent, so a login there stops the start.
fn login_in_the_folder_of_the_sessions() {
    for (key, folder) in [("~/.own", "~/.own"), ("OWN_HOME", "$OWN_HOME")] {
        let fx = Fixture::new();
        let project = fx.repository("~/Projects/foo");
        fx.catalog(
            "agents/own",
            &format!(
                "description = \"An agent\"\ncommand = \"own\"\n\
                 session.folders = {{ \"{key}\" = \"data\" }}\nlogin.files = [\"{folder}/login\"]\n"
            ),
        );
        fx.config("[jail]\nshow = [\"~/other/\"]\n");
        let login = format!("{}\n", fx.secret("login"));
        let start = |script: &str| {
            let args = ["run", "--profile", "own", "--", "sh", "-c", script];
            fx.ab(&args).dir(&project).go()
        };
        // Neither the host nor the folder of the sessions holds a login.
        start(RUNS).exits(0).says(&[RAN]);

        if key.starts_with('~') {
            // The login of the host stands behind a link that no session can change.
            fx.write("~/other/login", &login);
            fx.write("~/other/open", "open\n");
            fx.link(fx.path("~/other"), key);
            let reads = ["grep -q . ~/other/open", "grep -q . ~/other/login"];
            assert_eq!(fx.can(&project, &reads), [true, false]);
            let hidden = format!("! grep -qs . ~/other/login ~/.own/login && {RUNS}");
            start(&hidden).exits(0).says(&[RAN]);
            fs::remove_file(fx.path(key)).expect("the link goes");
        }

        fx.write(
            "~/.local/share/agents-bunker/clients/own/data/login",
            &login,
        );
        let outcome = start(RUNS);
        assert_eq!(outcome.code, 78, "{key}: {outcome:#?}");
        let outcome = outcome.never_says(&[RAN]);
        let named = ["/.own/login", "/own/data/login"];
        let found = named.iter().any(|name| outcome.stderr.contains(name));
        assert!(found, "no file: {outcome:#?}");
    }
}

/// A login file stops a start only where something stands at its path, in a place
/// that a session can write.
fn missing_login_file() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    fx.mkdir("~/secrets");
    fx.link(fx.path("~/secrets"), "~/work/way");
    fx.link(fx.path("~/nothing"), "~/.foo/login");
    fx.link(fx.path("~/nothing"), "~/work/login");
    for (path, code) in [
        ("~/work/none", 0),
        ("~/work/way/none", 0),
        ("~/.foo/login", 0),
        ("~/work/login", 78),
    ] {
        hide_a_login(&fx, path);
        for list in ["", "agents = [\"demo\"]\n"] {
            fx.config(&format!(
                "{list}[jail]\nshow = [\"~/.foo/\"]\nwrite = [\"~/work/\"]\n"
            ));
            let outcome = fx.jail(&project, RUNS).go();
            assert_eq!(outcome.code, code, "{path}, {list}: {outcome:#?}");
        }
    }
}

fn link_that_a_session_of_another_project_can_change() {
    let fx = Fixture::new();
    let dotfiles = fx.repository("~/Projects/dotfiles");
    let bar = fx.repository("~/Projects/bar");
    for folder in ["~/Projects/dotfiles/foo", "~/secrets", "~/other"] {
        for name in ["jira", "login"] {
            fx.write(
                format!("{folder}/{name}"),
                &format!("{}\n", fx.secret(name)),
            );
        }
    }
    fx.link(dotfiles.join("foo"), "~/.foo");
    let s = dotfiles.join("foo/s");
    fx.link(fx.path("~/secrets"), &s);
    let lists = "[jail]\nshow = [\"~/secrets/\", \"~/other/\"]\n";
    let port = service(&fx, "one", "http://127.0.0.1:1", "", DEMO).port;
    let token = |path: &str| {
        fx.config(&format!(
            "{lists}[services.one]\nport = {port}\ntoken = {{ file = \"{path}\" }}\n"
        ));
    };
    let turn = || {
        let turn = "ln -sfn ~/other ~/Projects/dotfiles/foo/s";
        fx.jail(&dotfiles, turn).go().exits(0);
        assert_eq!(fs::read_link(&s).expect("the link"), fx.path("~/other"));
    };
    let links = ["~/.foo/s", "~/Projects/dotfiles/foo/s"];

    token("~/.foo/jira");
    let outcome = fx.jail(&bar, RUNS).go().exits(0).says(&[RAN]);
    says_only_that_no_gateway_runs(&outcome, "a link in no path");
    let reads = [
        "grep -q . ~/.foo/jira",
        "grep -q . ~/Projects/dotfiles/foo/jira",
        "grep -q . ~/Projects/dotfiles/foo/login",
    ];
    assert_eq!(fx.can(&bar, &reads), [false, false, true]);
    let outcome = fx.jail(&dotfiles, RUNS).go().exits(78).never_says(&[RAN]);
    outcome.stderr_says(&["foo/jira", "/Projects/dotfiles"]);

    fx.config(lists);
    turn();
    token("~/.foo/s/jira");
    let outcome = fx.jail(&bar, RUNS).go().exits(78).never_says(&[RAN]);
    names_the_link(&fx, &outcome, "~/.foo/s/jira", &links, "~/other/jira");

    fx.link(fx.path("~/secrets"), &s);
    fx.config(lists);
    turn();
    hide_a_login(&fx, "~/.foo/s/login");
    let outcome = fx.jail(&bar, RUNS).go().exits(78).never_says(&[RAN]);
    names_the_link(&fx, &outcome, "~/.foo/s/login", &links, "~/other/login");
}

/// A service that names a secret file, or an agent file in use that hides it as a
/// login. The session can write `~/work`, and `~/tool` by a tool file in use. Only
/// an agent file and a tool file that are not in use open `~/idle` and `~/spare`. A
/// `!` line closes `~/Projects/shut`, and `open` shows `~/secrets`.
fn hold_a_secret(fx: &Fixture, holder: &str, path: &str, open: bool) {
    for folder in ["~/work", "~/tool", "~/idle", "~/spare"] {
        fx.mkdir(folder);
    }
    fx.catalog(
        "tools/open",
        "description = \"A tool\"\nkind = \"tool\"\nwrite = [\"~/tool/\"]\n",
    );
    fx.catalog(
        "tools/spare",
        "description = \"Not in use\"\nkind = \"tool\"\nwrite = [\"~/spare/\"]\n",
    );
    fx.catalog(
        "agents/idle",
        "description = \"Not in use\"\ncommand = \"idle\"\nwrite = [\"~/idle/\"]\n",
    );
    let show = if open { "\"~/secrets/\"" } else { "" };
    let lists = format!(
        "tools = [\"open\"]\n[jail]\nshow = [{show}]\nwrite = [\"~/work/\", \"!~/Projects/shut/\"]\n"
    );
    hide_no_login(fx);
    if holder == "service" {
        let table = service(fx, "one", "http://127.0.0.1:1", "", DEMO).table;
        let own = format!("{}/secrets/one", fx.root.display());
        fx.config(&format!("{lists}{}", table.replace(&own, path)));
    } else {
        hide_a_login(fx, path);
        fx.config(&format!("agents = [\"demo\"]\n{lists}"));
    }
}

/// VERIFIES tokens:secret-file-is-hidden-in-the-jail
#[test]
fn secret_behind_a_link_that_a_session_can_change_stops_the_start() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    let other = fx.repository("~/Projects/bar");
    fx.repository("~/Projects/shut");
    let target = fx.mkdir("~/secrets");
    fx.write(target.join("one"), &format!("{}\n", fx.secret("one")));
    // A session can write the first four places by a list. The last three are below
    // the folder of the projects, where another session can write, and a `!` line
    // changes nothing there.
    let places = [
        "~/work",
        "~/tool",
        "~/idle",
        "~/spare",
        "~/Projects/foo",
        "~/Projects/plain",
        "~/Projects/shut",
    ];
    for (number, place) in places.iter().enumerate() {
        let folder = format!("{place}/deep");
        let link = format!("{folder}/way");
        let on_host = fx.link(&target, &link);
        fx.mkdir(format!("{place}/decoy"));
        // No session can change these two links. The first one leads to the folder
        // of the other link, and the second one is the secret file itself.
        let above = format!("~/above-{number}");
        fx.link(fx.path(&folder), &above);
        let file = format!("~/file-{number}");
        fx.link(fx.path(format!("{link}/one")), &file);
        // A session that starts would turn the link, or put another folder in the
        // place of the one above it. The next session would then read the secret.
        let turn = format!("ln -sfn {place}/decoy {link}; {RUNS}");
        let swap =
            format!("mv {folder} {place}/old; mkdir {folder}; ln -s {place}/decoy {link}; {RUNS}");
        let direct = format!("{link}/one");
        for (path, open) in [
            (&direct, true),
            // A later line can open the folder after the link turned.
            (&direct, false),
            (&format!("{above}/way/one"), true),
            (&file, true),
        ] {
            for holder in ["service", "agent"] {
                hold_a_secret(&fx, holder, path, open);
                // The link counts wherever the session starts.
                for (start, attack) in [(&project, &turn), (&other, &swap)] {
                    let outcome = fx.jail(start, attack).go();
                    let case = format!("{holder}, {path}, {open}, {start:?}: {outcome:#?}");
                    assert_eq!(outcome.code, 78, "{case}");
                    assert!(!outcome.stdout.contains(RAN), "{case}");
                    assert_eq!(fs::read_link(&on_host).expect("the link"), target, "{case}");
                    let links = [link.as_str(), &format!("{above}/way")];
                    names_the_link(&fx, &outcome, path, &links, "~/secrets/one");
                    if holder == "agent" {
                        outcome.stderr_says(&["agent file"]);
                    }
                }
            }
        }
    }
}

/// VERIFIES tokens:secret-file-is-hidden-in-the-jail
#[test]
fn secret_behind_a_link_that_stays_is_hidden_at_its_real_place() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    let other = fx.repository("~/Projects/bar");
    let secret = || format!("{}\n", fx.secret("one"));
    fx.write("~/secrets/one", &secret());
    fx.write("~/secrets/open", "open\n");
    fx.link(fx.path("~/secrets"), "~/safe");
    // The shipped agent file, which is not in use, names this login file, and the
    // link to its folder stands in the home folder.
    let dotfiles = fx.repository("~/Projects/dotfiles");
    fx.write(dotfiles.join("dot/.credentials.json"), &secret());
    fx.link(dotfiles.join("dot"), "~/.claude");
    // A broken tool file that nobody uses stops nothing.
    fx.write("~/.config/agents-bunker/tools/broken.toml", "write = [\n");
    // The same holds for one that names a variable with a wrong value.
    fx.catalog(
        "tools/wrong",
        "description = \"A tool\"\nkind = \"tool\"\nwrite = [\"$WRONG_DIR/\"]\n",
    );
    for holder in ["service", "agent"] {
        hold_a_secret(&fx, holder, "~/safe/one", true);
        let outcome = fx.jail(&other, RUNS).go().exits(0).says(&[RAN]);
        outcome.never_says(&["/safe", "/secrets", "/.claude", "/dot"]);
        let mut session = fx.session(&project);
        for time in ["at the start", "after a change"] {
            assert!(
                session.can("grep -q open ~/secrets/open"),
                "{holder}, {time}"
            );
            for path in ["~/secrets/one", "~/safe/one"] {
                let read = session.can(&format!("grep -q . {path}"));
                assert!(!read, "{holder}, {time}: {path} is open");
            }
            fx.replace("~/secrets/one", &secret());
            fx.follow(&project, &mut session);
        }
        drop(session);

        // The secret file is itself a link in a folder that the session can write.
        // Both ways out lead to a start that works.
        for place in ["~/work", "~/Projects/foo"] {
            let path = format!("{place}/link");
            fx.link(fx.path("~/secrets/one"), &path);
            hold_a_secret(&fx, holder, &path, true);
            for start in [&project, &other] {
                let outcome = fx.jail(start, RUNS).go().exits(78).never_says(&[RAN]);
                names_the_link(&fx, &outcome, &path, &[&path], "~/secrets/one");
            }
            fx.link(fx.path("~/secrets/one"), "~/moved");
            for path in ["~/secrets/one", "~/moved"] {
                hold_a_secret(&fx, holder, path, true);
                let read = format!("{RUNS}; ! grep -q . {path} 2>/dev/null");
                fx.jail(&project, &read).go().exits(0).says(&[RAN]);
            }
        }
    }

    // A line of the shipped agent file for a path below that link changes nothing.
    hold_a_secret(&fx, "service", "~/.claude/.credentials.json", true);
    let outcome = fx.jail(&other, RUNS).go().exits(0).says(&[RAN]);
    outcome.never_says(&["/.claude", "/dot"]);

    for value in ["relative/path", "/srv/state/../private"] {
        let start = fx.jail(&other, RUNS).env("WRONG_DIR", value);
        start.go().exits(0).says(&[RAN]);
    }

    // A session in a linked worktree does not write in a main checkout that stands
    // outside the folder of the projects, so a link there stays too.
    let main = fx.repository("~/src/main");
    let tree = fx.path("~/Projects/main@fix");
    fx.git(
        &main,
        &["worktree", "add", "-q", tree.to_str().expect("a path")],
    );
    let target = fx.path("~/secrets");
    let link = fx.link(&target, main.join("way"));
    hold_a_secret(&fx, "service", "~/src/main/way/one", true);
    let turn = format!("ln -sfn ~/work ~/src/main/way; {RUNS}");
    fx.jail(&tree, &turn).go().exits(0).says(&[RAN]);
    assert_eq!(fs::read_link(&link).expect("the link"), target);
    let reads = ["grep -q . ~/secrets/open", "grep -q . ~/secrets/one"];
    assert_eq!(fx.can(&tree, &reads), [true, false]);

    // The user keeps the folder of an agent for its sessions at another place. No
    // secret is on that way.
    fx.catalog(
        "agents/kept",
        "description = \"An agent\"\ncommand = \"kept\"\nsession.folders = { KEPT_HOME = \"data\" }\n",
    );
    let kept = "~/.local/share/agents-bunker/clients/kept/data";
    fx.link(fx.mkdir("~/elsewhere"), kept);
    let args = ["run", "--profile", "kept", "--", "sh", "-c", RUNS];
    fx.ab(&args).dir(&project).go().exits(0).says(&[RAN]);
}

/// VERIFIES tokens:secret-file-is-hidden-in-the-jail
#[test]
fn secret_beside_the_main_checkout_stops_the_start() {
    let fx = Fixture::new();
    let own = fx.repository("~/Projects/a.ws/a");
    let other = fx.repository("~/Projects/b.ws/b");
    let server = demo_server();
    let port = service(&fx, "one", &server.url, "", DEMO).port;
    let file = fx.write("~/Projects/a.ws/tok", &format!("{}\n", fx.secret("one")));
    fx.config(&format!(
        "[services.one]\nport = {port}\ntoken = {{ file = \"~/Projects/a.ws/tok\" }}\n"
    ));

    // Another session cannot write the folder.
    let read = format!("{RUNS}; ! grep -q . ~/Projects/a.ws/tok 2>/dev/null");
    let outcome = fx.jail(&other, &read).go().exits(0);
    assert_eq!(outcome.stdout.trim_end(), RAN);

    // The start also stops for a file that does not exist yet.
    for exists in [true, false] {
        if !exists {
            fs::remove_file(&file).expect("the file goes");
        }
        let outcome = fx.jail(&own, RUNS).go().exits(78).never_says(&[RAN]);
        // No list names the file, so the message names no line of one.
        outcome
            .names_file_and_folder("/Projects/a.ws", "tok")
            .stderr_says(&["move"])
            .never_says(&["line", "jail.show", "jail.write"]);
    }
}

/// VERIFIES tokens:secret-file-is-hidden-in-the-jail
#[test]
fn list_that_names_a_secret_stops_the_start() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    let server = demo_server();
    let port = service(&fx, "one", &server.url, "", DEMO).port;
    let table = format!("[services.one]\nport = {port}\ntoken = {{ file = \"~/secrets/one\" }}\n");
    fx.write("~/secrets/one", &format!("{}\n", fx.secret("one")));
    fx.link(fx.path("~/middle"), "~/linked/one");
    fx.link(fx.path("~/secrets/one"), "~/middle");
    fx.link(fx.path("~/secrets"), "~/way");
    for list in ["show", "write"] {
        fx.config(&format!("[jail]\n{list} = [\"~/secrets/one\"]\n{table}"));
        let outcome = fx.jail(&project, RUNS).go().exits(78).never_says(&[RAN]);
        outcome.stderr_says(&["/secrets/one", &format!("jail.{list}")]);
        // The same holds for a list of a tool file.
        fx.catalog(
            "tools/demo",
            &format!("description = \"A tool\"\nkind = \"tool\"\n{list} = [\"~/secrets/one\"]\n"),
        );
        fx.config(&format!("tools = [\"demo\"]\n{table}"));
        let outcome = fx.jail(&project, RUNS).go().exits(78).never_says(&[RAN]);
        outcome.stderr_says(&["/secrets/one", "demo", list]);
        // Each path that leads to the same place counts as the file: the end of
        // the links, the link in the middle, and a way through a linked folder.
        let linked = table.replace("secrets/one", "linked/one");
        for path in ["~/secrets/one", "~/middle", "~/way/one"] {
            fx.config(&format!("[jail]\n{list} = [\"{path}\"]\n{linked}"));
            let outcome = fx.jail(&project, RUNS).go().exits(78).never_says(&[RAN]);
            outcome.stderr_says(&["/linked/one", &path[1..], &format!("jail.{list}")]);
        }
    }

    // The folder comes during the session, and the next start hides the file.
    fx.config(&format!(
        "[jail]\nshow = [\"~/secrets/\"]\n{}",
        table.replace("secrets/one", "secrets/later/one")
    ));
    let mut session = fx.session(&project);
    assert!(session.can("test -d ~/secrets"), "the session ended");
    drop(session);
    fx.write("~/secrets/later/one", &format!("{}\n", fx.secret("later")));
    let read = ["grep -q . ~/secrets/later/one", "test -d ~/secrets/later"];
    assert_eq!(fx.can(&project, &read), [false, true]);
}

/// VERIFIES jail:user-extends-the-layout
/// VERIFIES tokens:secret-file-is-hidden-in-the-jail
#[test]
fn line_with_a_wildcard_opens_no_secret() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    let server = demo_server();
    let port = service(&fx, "one", &server.url, "", DEMO).port;
    let table =
        format!("[services.one]\nport = {port}\ntoken = {{ file = \"~/secrets/in/one\" }}\n");
    fx.write("~/secrets/in/one", &format!("{}\n", fx.secret("one")));
    fx.write("~/secrets/in/open", "open\n");

    // The line matches the folder of the file.
    for line in ["~/secrets/*/", "~/secrets/**/", "~/secrets/i?/"] {
        fx.config(&format!("[jail]\nshow = [\"{line}\"]\n{table}"));
        let read = [
            "grep -q open ~/secrets/in/open",
            "grep -q . ~/secrets/in/one",
        ];
        assert_eq!(fx.can(&project, &read), [true, false], "show: {line}");

        // A command could move the file in a folder that it can write.
        fx.config(&format!("[jail]\nwrite = [\"{line}\"]\n{table}"));
        let outcome = fx.jail(&project, RUNS).go().exits(78).never_says(&[RAN]);
        outcome.names_file_and_folder("/secrets/in", "one");
    }
    // The line matches the file, and only a line with no wildcard names it.
    // The same holds for the place behind the link of a secret file.
    fx.link(fx.path("~/secrets/in/one"), "~/linked/one");
    let linked = table.replace("secrets/in/one", "linked/one");
    for line in ["~/secrets/in/*", "~/secrets/in/o*"] {
        for (list, writes) in [("show", false), ("write", true)] {
            for table in [&table, &linked] {
                fx.config(&format!("[jail]\n{list} = [\"{line}\"]\n{table}"));
                let commands = [
                    "grep -q open ~/secrets/in/open",
                    "grep -q . ~/secrets/in/one",
                    "echo more >> ~/secrets/in/open",
                ];
                let can = fx.can(&project, &commands);
                assert_eq!(can, [true, false, writes], "{list}: {line}, {table}");
            }
        }
    }
    // The line matches the file too, in a folder that the session can write.
    fx.config(&format!(
        "[jail]\nwrite = [\"~/secrets/in/\", \"~/secrets/in/*\"]\n{table}"
    ));
    let outcome = fx.jail(&project, RUNS).go().exits(78).never_says(&[RAN]);
    outcome.stderr_says(&["/secrets/in/one"]);
}

/// VERIFIES tokens:secret-file-is-hidden-in-the-jail
#[test]
fn login_of_git_is_absent_or_stops_the_start() {
    let fx = Fixture::new();
    let dots = fx.repository("~/Projects/dotfiles");
    let project = fx.repository("~/Projects/foo");
    let login = || format!("https://ada:{}@example.com\n", fx.secret("git"));
    let git = "~/.config/git/credentials";
    let home = "~/.git-credentials";
    fx.write("~/.config/git/config", "[alias]\n\tst = status\n");
    let runs = || {
        let outcome = fx.jail(&project, RUNS).go().exits(0);
        assert_eq!(outcome.stdout.trim_end(), RAN);
    };
    let stops = |file: &str, folder: &str| {
        let outcome = fx.jail(&project, RUNS).go().exits(78).never_says(&[RAN]);
        outcome.stderr_says(&[&file[1..], folder, "move it out of this folder"]);
    };

    // The host replaces a file during the session, or creates it.
    for path in [git, home] {
        for exists in [true, false] {
            for config in ["", "[jail]\nshow = [\"~/.config/\"]\n"] {
                if path == git && exists && !config.is_empty() {
                    continue;
                }
                let _ = fs::remove_file(fx.path(path));
                let _ = fs::remove_file(fx.path(git));
                if exists {
                    fx.write(path, &login());
                }
                fx.config(config);
                let mut session = fx.session(&project);
                fx.replace(path, &login());
                fx.follow(&project, &mut session);
                let read = session.can(&format!("grep -q . {path}"));
                assert!(!read, "{path}, {exists}, {config:?}");
                assert!(session.can("grep -q status ~/.config/git/config"));
            }
        }
    }
    for path in [git, home] {
        let _ = fs::remove_file(fx.path(path));
    }
    runs_and_removes_nothing(&fx);

    // The session would see the file: through a link, also to nothing, and in a
    // folder that a list opens. An `!` line for the file changes nothing.
    fx.write(dots.join("login"), &login());
    for (path, open) in [(git, "~/.config"), (home, "~")] {
        for target in ["login", "none"] {
            fx.link(dots.join(target), path);
            for config in ["", &format!("[jail]\nshow = [\"!{path}\"]\n")] {
                fx.config(config);
                stops(path, "/Projects/dotfiles");
            }
        }
        fs::remove_file(fx.path(path)).expect("the link goes");
        fx.write(path, &login());
        fx.config("");
        runs();
        let folder = if open == "~" { "{home}" } else { open };
        fx.config(&format!("[jail]\nshow = [\"{folder}/\"]\n"));
        stops(path, "");
        // A list that names the file itself stands in the message too.
        fx.config(&format!("[jail]\nshow = [\"{path}\"]\n"));
        let outcome = fx.jail(&project, RUNS).go().exits(78).never_says(&[RAN]);
        outcome.stderr_says(&[&path[1..], "jail.show"]);
        fs::remove_file(fx.path(path)).expect("the login goes");
        // A missing file stops nothing.
        fx.config(&format!("[jail]\nshow = [\"{folder}/\"]\n"));
        runs();
        // A link to a place that the session does not see is allowed.
        fx.config("");
        fx.write("store/login", &login());
        fx.link(fx.path("store/login"), path);
        runs();
        let read = format!("grep -q . {path}");
        assert_eq!(fx.can(&project, &[&read]), [false], "{path}");
        fs::remove_file(fx.path(path)).expect("the link goes");
    }

    // The git folder is a link into a folder that the session sees.
    fs::rename(fx.path("~/.config/git"), dots.join("git")).expect("a moved folder");
    fx.link(dots.join("git"), "~/.config/git");
    runs();
    fx.write(dots.join("git/credentials"), &login());
    stops(git, "/Projects/dotfiles/git");
}

/// The git folder is a real folder in a repository that the session writes.
fn runs_and_removes_nothing(fx: &Fixture) {
    let project = fx.path("~/Projects/foo");
    let folder = fx.path("~/.config");
    fx.git(&folder, &["init", "-q"]);
    // The settings are a link to a place that no session can write.
    let config = folder.join("git/config");
    let settings = fx.read(&config);
    fs::remove_file(&config).expect("the file goes");
    fx.link(fx.write("store/config", &settings), &config);
    fx.write("~/.config/git/work.inc", "[alias]\n\tco = checkout\n");
    fx.config("[jail]\nwrite = [\"~/.config/\"]\n");
    let commit = |more: &str| {
        fx.config(&format!("[jail]\nwrite = [\"~/.config/\"]\n{more}"));
        fx.git(&folder, &["add", "."]);
        fx.git(&folder, &["commit", "-q", "-m", "settings"]);
        let status = fx.ab(&[
            "run",
            "--",
            "git",
            "-C",
            folder.to_str().unwrap(),
            "status",
            "--short",
        ]);
        status.dir(&project).go().exits(0).stdout
    };
    let deleted = |text: &str| {
        text.lines()
            .any(|line| line.trim_start().starts_with('D') && line.ends_with("git/work.inc"))
    };
    let first = commit("");
    assert!(deleted(&first), "{first}");
    let second = commit("show = [\"~/.config/git/work.inc\"]\n");
    assert!(!second.contains("work.inc"), "{second}");
    // The link stays the same link, so git sees no change of it.
    assert!(!format!("{first}{second}").contains("git/config"));
    fs::remove_file(&config).expect("the link goes");
    fx.write(&config, &settings);
    fs::remove_dir_all(folder.join(".git")).expect("no repository");
    fs::remove_file(folder.join("git/work.inc")).expect("the file goes");
    fx.config("");
}

/// VERIFIES tokens:service-with-no-token-says-so
#[test]
#[ignore = "proves that a service with no token gives 503 and names the next step; needs `setup token` and the token checks of `doctor`"]
fn service_with_no_token_says_so() {
    let fx = Fixture::new();
    let gitlab = Forge::gitlab(&fx);
    let clone = gitlab.clone(
        &fx,
        "acme/foo",
        "https://gitlab.com/acme/foo.git",
        "~/Projects/foo",
    );
    let server = demo_server();
    let demo = service(&fx, "demo", &server.url, "", DEMO);
    fx.write("secrets/demo", "");
    fx.config(&format!(
        "{}{}",
        rotate_table("gitlab", gitlab.port),
        demo.table
    ));
    let _gateway = fx.gateway(&[gitlab.port, demo.port]);

    get(gitlab.port, "/api/v4/projects/acme%2Ffoo/issues")
        .is(503)
        .says(&["gitlab", "no token yet", "agents-bunker setup token gitlab"]);
    let list = fx.jail(&clone, "glab issue list").go();
    assert_ne!(list.code, 0, "{list:#?}");
    get(demo.port, "/api/a")
        .is(503)
        .says(&["demo", "no token yet"]);

    assert_eq!(gitlab.web.lines(), [""; 0]);
    assert_eq!(server.lines(), [""; 0]);

    // The diagnosis warns about the missing first token, and nothing fails.
    fx.config(&rotate_table("gitlab", gitlab.port));
    let checks = checks(&fx);
    let status = |id: &str| {
        let check = checks.iter().find(|check| check["id"] == id);
        check.map(|check| (check["status"].clone(), check.to_string()))
    };
    let (first, text) = status("first-token").expect("the check runs");
    assert_eq!(first, "warn", "{text}");
    assert!(text.contains("agents-bunker setup token gitlab"), "{text}");
    let present = status("token-present");
    assert!(
        present.is_none_or(|(status, _)| status == "pass"),
        "{checks:?}"
    );
    fx.ab(&["doctor", "tokens"]).go().exits(0);
}

/// VERIFIES tokens:plain-token-is-used-as-it-is
#[test]
fn plain_token_is_used_as_it_is() {
    let fx = Fixture::new();
    let issuer = Issuer::start(&fx, Duration::from_mins(10));
    let port = renewed(&fx, &issuer, "demo", "rotate", "1m");
    let (token, source) = token_file(&fx, "demo");
    issuer.accept(&token);
    let state = || {
        let about = fs::metadata(fx.path("secrets/demo")).expect("the file");
        (about.ino(), about.mtime_nsec(), fx.read("secrets/demo"))
    };
    let before = state();
    fx.config(&format!(
        "[services.demo]\nport = {port}\ntoken = {source}\n"
    ));

    // A renewal runs at each start of the gateway, where the user wants one.
    for _ in 0..2 {
        let _gateway = fx.gateway(&[port]);
        throughout(Duration::from_secs(1), "the token is in use", || {
            get(port, "/api/a").status == 200
        });
    }

    assert_eq!(issuer.requests(), 0);
    assert!(
        issuer
            .server
            .seen()
            .iter()
            .all(|seen| carries(seen, &token))
    );
    assert_eq!(state(), before);
    assert!(!fx.exists(format!("{STORE}/demo")));
}

/// VERIFIES tokens:first-token-is-set-once
#[test]
#[ignore = "proves that `setup token` replaces a token only with `--replace`; needs `setup token` and the rotation of tokens"]
fn first_token_is_set_once() {
    let fx = Fixture::new();
    let issuer = Issuer::start(&fx, Duration::from_mins(10));
    let port = renewed(&fx, &issuer, "demo", "rotate", "7d");
    fx.config(&rotate_table("demo", port));
    let tokens = [1, 2, 3].map(|_| fx.secret("first"));
    for token in &tokens {
        issuer.accept(token);
    }
    // The setup gives the token of the user for the next one, and the gateway uses
    // only that one.
    let rotated = |token: &str| {
        let gave = |seen: &Seen| seen.path == "/rotate" && carries(seen, token);
        assert!(issuer.server.seen().iter().any(gave), "no rotation ran");
        issuer.server.forget();
        let _gateway = fx.gateway(&[port]);
        get(port, "/api/a").is(200);
        for seen in issuer.server.seen() {
            assert!(!carries(&seen, token), "the first token is still in use");
        }
    };

    set_token(&fx, &[], &tokens[0]).exits(0);
    let file = fx.read(format!("{STORE}/demo"));
    set_token(&fx, &[], &tokens[1])
        .exits(77)
        .stderr_says(&["--replace"]);
    assert_eq!(fx.read(format!("{STORE}/demo")), file);
    rotated(&tokens[0]);
    set_token(&fx, &["--replace"], &tokens[1]).exits(0);
    rotated(&tokens[1]);

    // The end of the test searches the output of the terminal for the token.
    let mut terminal = Terminal::start(&fx, &["setup", "token", "demo", "--replace"]);
    terminal.wait_for_no_echo();
    terminal.type_line(&tokens[2]);
    let (code, text) = terminal.end();
    assert_eq!(code, 0, "{text}");
    rotated(&tokens[2]);

    // The service refuses this one.
    let fx = Fixture::new();
    let issuer = Issuer::start(&fx, Duration::from_mins(10));
    let port = renewed(&fx, &issuer, "demo", "rotate", "7d");
    fx.config(&rotate_table("demo", port));
    let outcome = set_token(&fx, &[], &fx.secret("refused")).exits(69);
    outcome.stderr_says(&["demo", "refused", "token"]);
}

/// VERIFIES tokens:token-writes-are-atomic
#[test]
#[ignore = "proves that a failed write keeps the old token, and the file is private; needs `setup token`"]
fn token_writes_are_atomic() {
    let fx = Fixture::new();
    let issuer = Issuer::start(&fx, Duration::from_mins(10));
    let port = renewed(&fx, &issuer, "demo", "rotate", "7d");
    fx.config(&rotate_table("demo", port));
    let tokens = [1, 2, 3].map(|_| fx.secret("first"));
    for token in &tokens {
        issuer.accept(token);
    }
    let file = fx.path(format!("{STORE}/demo"));
    let store = |script: &str, token: &str| {
        fx.start(&["sh", "-c", script])
            .stdin(&format!("{token}\n"))
            .go()
    };

    // The modes do not depend on the caller.
    store("umask 0; \"$AB\" setup token demo", &tokens[0]).exits(0);
    assert_eq!((mode(&file), mode(file.parent().unwrap())), (0o600, 0o700));
    let inode = |path: &Path| fs::metadata(path).expect("the file").ino();
    let first = inode(&file);
    // An open file shows a write in place.
    let mut open = fs::File::open(&file).expect("the file");
    let before = fs::read(&file).expect("the file");
    store("umask 0; \"$AB\" setup token demo --replace", &tokens[1]).exits(0);
    let mut old = Vec::new();
    std::io::Read::read_to_end(&mut open, &mut old).expect("the old file");
    assert_eq!(old, before);
    assert_ne!(inode(&file), first);
    assert_eq!(mode(&file), 0o600);

    // No file can grow, as on a full disk.
    let kept = fs::read(&file).expect("the file");
    let full = "ulimit -f 0; trap '' XFSZ; \"$AB\" setup token demo --replace";
    let outcome = store(full, &tokens[2]);
    assert!(
        ![0, 64, 126, 127].contains(&outcome.code) && !outcome.stderr.is_empty(),
        "the write did not fail: {outcome:#?}"
    );
    assert_eq!(fs::read(&file).expect("the file"), kept);
    issuer.server.forget();
    let _gateway = fx.gateway(&[port]);
    get(port, "/api/a").is(200);
    let lost = |seen: &Seen| carries(seen, &tokens[2]);
    assert!(!issuer.server.seen().iter().any(lost));
}

/// VERIFIES tokens:credential-is-in-no-process-list
#[test]
fn run_writes_no_core_dump() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    let mut open = waiting_program(&fx);
    let start = fx.jail(&project, ": > started; read -r line");
    let mut start = start.under(with_core_limit()).command();
    let start = start.stdin(Stdio::piped()).stdout(Stdio::null());
    let mut run = Running(start.spawn().expect("the program starts"));
    until(LIMIT, "the command runs", || {
        assert_eq!(run.ended(), None, "the start failed");
        fx.exists(project.join("started")).then_some(())
    });

    if !ends_with_no_dump(&mut run, &mut open) {
        println!("not proven: this host does not show which program allows a core dump");
    }
}

/// VERIFIES tokens:credential-is-in-no-process-list
#[test]
fn gateway_is_closed_to_other_processes() {
    let fx = Fixture::new();
    let server = demo_server();
    let demo = demo(&fx, &server);
    fx.config(&demo.table);
    let mut open = waiting_program(&fx);
    let start = fx.ab(&["gateway", "run"]).under(with_core_limit());
    let mut gateway = fx.gateway_with(start, &[demo.port]);

    for (look, result) in looks(open.0.id()) {
        if let Err(why) = result {
            println!("not proven: the {look} also fails for a program with no protection: {why}");
        }
    }
    for (look, result) in looks(gateway.process.0.id()) {
        let why = result.err().map(|why| why.kind());
        assert_eq!(why, Some(ErrorKind::PermissionDenied), "the {look}");
    }
    if !ends_with_no_dump(&mut gateway.process, &mut open) {
        println!("not proven: this host does not show which program allows a core dump");
    }
}

/// A program with no protection of its memory, which waits.
fn waiting_program(fx: &Fixture) -> Running {
    let mut start = fx.start(&["sleep", "300"]).command();
    Running(start.spawn().expect("sleep starts"))
}

/// VERIFIES tokens:credential-is-in-no-process-list
#[test]
#[ignore = "proves that no argument of a process holds a credential during a renewal; needs the renewal of tokens"]
fn credential_is_in_no_process_list() {
    let fx = Fixture::new();
    let issuer = Issuer::start(&fx, Duration::from_mins(10));
    let app = renewed(&fx, &issuer, "app", "signed-exchange", "45m");
    let demo = renewed(&fx, &issuer, "demo", "rotate", "7d");
    let plain = renewed(&fx, &issuer, "plain", "rotate", "7d");
    let key = issuer.app_key(&fx);
    let (token, source) = token_file(&fx, "plain");
    issuer.accept(&token);
    // The command of this service fails until the file `ready` exists. Then it
    // writes down its own variables.
    let asks = service(&fx, "asks", &issuer.server.url, "", DEMO).port;
    let given = fx.secret("given");
    issuer.accept(&given);
    let root = fx.root.display();
    let command = fx.script(
        "source",
        &format!("#!/bin/sh\ntest -e '{root}/ready' || exit 1\nenv > '{root}/variables'\necho '{given}'\n"),
    );
    fx.config(&format!(
        "{}{}[services.plain]\nport = {plain}\ntoken = {source}\n[services.asks]\nport = {asks}\ntoken = {{ command = \"{}\" }}\n",
        app_table("app", app, &key),
        rotate_table("demo", demo),
        command.display()
    ));

    // Another process lists the arguments for the whole time of the test: those of
    // the program, and of each process that one of them started.
    let stop = Arc::new(AtomicBool::new(false));
    let watch = {
        let stop = Arc::clone(&stop);
        thread::spawn(move || {
            let mut lists = BTreeSet::new();
            while !stop.load(Ordering::Relaxed) {
                lists.extend(
                    descendants()
                        .into_iter()
                        .map(|pid| process_file(pid, "cmdline")),
                );
            }
            lists.into_iter().collect::<Vec<_>>().join("\n")
        })
    };
    let first = fx.secret("first");
    issuer.accept(&first);
    set_token(&fx, &[], &first).exits(0);
    let before = issuer.requests();
    {
        let _gateway = fx.gateway(&[app, demo, plain, asks]);
        wait_for_new_token(&issuer, app, &first);
        wait_for_new_token(&issuer, demo, &first);
        get(plain, "/api/a").is(200);
        until(LIMIT, "both renewals ran", || {
            (issuer.requests() == before + 2).then_some(())
        });
        // Now the gateway holds the key and the renewed tokens.
        fx.write("ready", "");
        get(asks, "/api/a").is(200);
    }
    stop.store(true, Ordering::Relaxed);
    let lists = watch.join().expect("the lists");

    // The program printed nothing here, and the guard reads each output.
    assert!(
        lists.contains("gateway\nrun\n"),
        "no list shows the gateway"
    );
    fx.write("lists", &lists);
    assert_ne!(
        fx.read("variables").trim(),
        "",
        "no variable of the command"
    );
    for file in ["lists", "variables"] {
        let file = fx.path(file).display().to_string();
        fx.start(&["cat", &file]).go().exits(0);
    }
}

/// VERIFIES tokens:token-state-is-visible
#[test]
#[ignore = "proves that a secret file that others can read is named; needs the token checks of `doctor`"]
fn secret_file_of_others_is_named() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    let server = demo_server();
    let port = service(&fx, "demo", &server.url, "", DEMO).port;
    let storage = Storage::new(&fx, "vault");
    let target = fx.write("store/demo", &fx.secret("demo"));
    let link = fx.link(&target, "store/link");
    let key = make_key(&fx, "store/key", "");
    let rclone = fx.path(RCLONE);
    let table = |file: &Path| {
        format!(
            "[services.demo]\nport = {port}\ntoken = {{ file = \"{}\" }}\n\
             [services.work]\ntemplate = \"git\"\nurl = \"ssh://git@git.example\"\nkey = \"{}\"\n{}",
            file.display(),
            key.display(),
            storage.table
        )
    };
    let private = |path: &Path, bits: u32| {
        fs::set_permissions(path, Permissions::from_mode(bits)).expect("a mode");
    };
    let status = |id: &str| {
        let checks = checks(&fx);
        let check = checks.iter().find(|check| check["id"] == id);
        let check = check.unwrap_or_else(|| panic!("no {id}: {checks:?}"));
        (check["status"].clone(), check.to_string())
    };
    fx.config(&table(&link));
    // The name of a file and the names under which the output can show it.
    let files = [
        (&target, vec!["store/demo", "store/link"]),
        (&key, vec!["store/key"]),
        (&rclone, vec!["rclone.conf"]),
    ];
    for (file, _) in &files {
        private(file, 0o600);
    }
    assert_eq!(status("secret-files-private").0, "pass");
    for (file, names) in &files {
        for bits in [0o640, 0o604] {
            private(file, bits);
            let (state, text) = status("secret-files-private");
            assert_eq!(state, "fail", "{text}");
            assert!(text.contains("chmod go="), "{text}");
            for (_, others) in &files {
                let named = others.iter().any(|name| text.contains(name));
                assert_eq!(named, others == names, "{others:?} in {text}");
            }
            fx.ab(&["doctor", "tokens"])
                .go()
                .exits(78)
                .says(&["chmod go="]);
            // A session starts all the same.
            fx.jail(&project, RUNS).go().exits(0).says(&[RAN]);
        }
        private(file, 0o600);
    }

    // A file that is missing or that the program cannot read.
    assert_eq!(status("token-present").0, "pass");
    fx.config(&table(&fx.path("store/none")));
    let (state, text) = status("token-present");
    assert_eq!(state, "fail", "{text}");
    assert!(text.contains("store/none"), "{text}");
    fx.config(&table(&link));
    for (file, names) in &files[..2] {
        private(file, 0o000);
        let (state, text) = status("token-present");
        assert_eq!(state, "fail", "{text}");
        assert!(names.iter().any(|name| text.contains(name)), "{text}");
        private(file, 0o600);
    }
}

/// VERIFIES tokens:token-state-is-visible
#[test]
#[ignore = "proves that the user sees the source, the kind, and the end of a token; needs the renewal of tokens and the token checks of `doctor`"]
fn token_state_is_visible() {
    let fx = Fixture::new();
    let issuer = Issuer::start(&fx, Duration::from_hours(1));
    let app = renewed(&fx, &issuer, "signed", "signed-exchange", "45m");
    let demo = renewed(&fx, &issuer, "demo", "rotate", "7d");
    let plain = renewed(&fx, &issuer, "plain", "rotate", "7d");
    let key = issuer.app_key(&fx);
    let (token, source) = token_file(&fx, "plain");
    issuer.accept(&token);
    let day = |days: u32| {
        let ago = format!("-{days} days");
        let output = Command::new("date")
            .args(["-d", &ago, "+%Y-%m-%d"])
            .output();
        String::from_utf8(output.expect("date starts").stdout).expect("a day")
    };
    let configure = |days: u32| {
        fx.config(&format!(
            "{}key_created = {}\n{}[services.plain]\nport = {plain}\ntoken = {source}\n",
            app_table("signed", app, &key),
            day(days).trim(),
            rotate_table("demo", demo)
        ));
    };
    configure(400);
    let first = fx.secret("first");
    issuer.accept(&first);
    set_token(&fx, &[], &first).exits(0);
    let before = moment_after(Duration::from_hours(1));
    let _gateway = fx.gateway(&[app, demo, plain]);
    wait_for_new_token(&issuer, app, &first);
    wait_for_new_token(&issuer, demo, &first);
    let after = moment_after(Duration::from_hours(1));

    let text = fx.ab(&["doctor", "tokens"]).go().exits(0).stdout;
    let has = |words: &[&str]| {
        assert!(
            text.lines()
                .any(|line| words.iter().all(|word| line.contains(word))),
            "no line says {words:?}: {text}"
        );
    };
    has(&["signed", &key]);
    let words = |line: &str| {
        line.split(|letter: char| !letter.is_ascii_alphanumeric())
            .any(|word| word == "app")
    };
    assert!(
        text.lines()
            .any(|line| line.contains("signed") && words(line)),
        "no line names the kind: {text}"
    );
    has(&["plain", fx.path("secrets/plain").to_str().unwrap()]);
    // The two moments can be on two days.
    for name in ["signed", "demo"] {
        assert!(
            text.lines().any(|line| line.contains(name)
                && (line.contains(&before[..10]) || line.contains(&after[..10]))),
            "no expiry date of {name}: {text}"
        );
    }

    let expiry = || {
        let checks = checks(&fx);
        let check = checks.iter().find(|check| check["id"] == "token-expiry");
        let check = check.expect("the check runs");
        (check["status"].clone(), check["message"].to_string())
    };
    let (status, message) = expiry();
    assert_eq!(status, "warn", "{message}");
    assert!(message.contains("signed"), "{message}");
    configure(300);
    assert_eq!(expiry().0, "pass");
}

/// VERIFIES tokens:short-lived-token-is-renewed
#[test]
#[ignore = "proves that a token is renewed before it ends; needs the renewal of tokens"]
fn short_lived_token_is_renewed() {
    let fx = Fixture::new();
    // A token ends soon after the time of its renewal.
    let issuer = Issuer::start(&fx, Duration::from_secs(66));
    let app = renewed(&fx, &issuer, "app", "signed-exchange", "1m");
    let demo = renewed(&fx, &issuer, "demo", "rotate", "1m");
    let key = issuer.app_key(&fx);
    fx.config(&format!(
        "{}{}",
        app_table("app", app, &key),
        rotate_table("demo", demo)
    ));
    let first = fx.secret("first");
    issuer.accept(&first);
    set_token(&fx, &[], &first).exits(0);
    let before = issuer.requests();

    {
        let _gateway = fx.gateway(&[app, demo]);
        wait_for_new_token(&issuer, app, &first);
        throughout(Duration::from_secs(72), "each request passes", || {
            [app, demo]
                .iter()
                .all(|&port| get(port, "/api/a").status == 200)
        });
        // One renewal at the start, and one after a minute.
        assert_eq!(issuer.requests(), before + 4);
    }

    // The next start renews both, and no request waits for a minute.
    let _gateway = fx.gateway(&[app, demo]);
    until(LIMIT, "each token is new", || {
        (issuer.requests() == before + 6).then_some(())
    });
    get(app, "/api/a").is(200);
    get(demo, "/api/a").is(200);
}

/// VERIFIES tokens:failed-renewal-keeps-the-token
#[test]
#[ignore = "proves that a failed renewal keeps the valid token and warns; needs the renewal of tokens and the token checks of `doctor`"]
fn failed_renewal_keeps_the_token() {
    let fx = Fixture::new();
    let lifetime = Duration::from_secs(45);
    let issuer = Issuer::start(&fx, lifetime);
    let port = renewed(&fx, &issuer, "demo", "rotate", "1m");
    fx.config(&rotate_table("demo", port));
    let first = fx.secret("first");
    issuer.accept(&first);
    set_token(&fx, &[], &first).exits(0);
    let stored = || fx.read(format!("{STORE}/demo"));
    let before = stored();
    let renewals = issuer.requests() + 1;
    let expiry = moment_after(lifetime);
    {
        let _gateway = fx.gateway(&[port]);
        wait_for_new_token(&issuer, port, &first);
        until(LIMIT, "the new token is stored", || {
            (stored() != before).then_some(())
        });
    }
    assert_eq!(issuer.requests(), renewals);

    // The renewal at the next start fails.
    issuer.broken(true);
    let _gateway = fx.gateway(&[port]);
    until(LIMIT, "a renewal fails", || {
        (issuer.requests() > renewals).then_some(())
    });
    get(port, "/api/a").is(200);
    until(LIMIT, "the diagnosis warns", || {
        checks(&fx)
            .iter()
            .any(|check| {
                check["status"] != "pass" && check["message"].to_string().contains(&expiry[..10])
            })
            .then_some(())
    });
    get(port, "/api/a").is(200);

    // The program tries again before the token ends.
    let failed = issuer.requests();
    issuer.broken(false);
    throughout(lifetime, "each request passes", || {
        get(port, "/api/a").status == 200
    });
    assert!(issuer.requests() > failed, "no other renewal ran");
}
