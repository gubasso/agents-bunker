//! The fixture: one home folder for each test, a cleared environment, and the
//! guard of the planted secrets.

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::fs::{self, File, Permissions};
use std::net::{Ipv4Addr, TcpListener};
use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};
use std::{env, thread};

use serde_json::Value;
use tempfile::TempDir;

use super::http::{GATEWAY, connect};
use super::process::{
    LIMIT, Running, Session, adopt_orphans, child_of, listeners, process_file, processes_with,
    signal, throughout, until,
};

/// Answers for the user manager of systemd, and keeps a record of each call.
const SYSTEMCTL: &str = r#"#!/bin/sh
state="@root@/systemd"
printf '%s\n' "$*" >> "$state/calls"
answer=$(cat "$state/answer")
if [ "$answer" != running ]; then
    case " $* " in *" is-system-running "*) echo "$answer" ;; esac
    echo "Failed to connect to user scope bus" >&2
    exit 1
fi
case " $* " in
*" is-system-running "*) echo running ;;
*" show-environment "*) cat "$state/environment" ;;
*" is-active "*) if [ -e "$state/active" ]; then echo active; else echo inactive; exit 3; fi ;;
*" is-enabled "*) if [ -e "$state/enabled" ]; then echo enabled; else echo disabled; exit 1; fi ;;
*" disable "*) rm -f "$state/enabled"; case " $* " in *" --now "*) rm -f "$state/active" ;; esac ;;
*" enable "*) : > "$state/enabled"; case " $* " in *" --now "*) : > "$state/active" ;; esac ;;
*" stop "*) rm -f "$state/active" ;;
*" start "* | *" restart "*) : > "$state/active" ;;
esac
"#;

/// The program under test.
pub fn program() -> PathBuf {
    let named = env::var_os("AGENTS_BUNKER_BIN").map_or_else(
        || Path::new(env!("CARGO_MANIFEST_DIR")).join("target/debug/agents-bunker"),
        PathBuf::from,
    );
    assert!(
        named.is_absolute() && named.is_file(),
        "{} is not the absolute path of a program: build it, or set AGENTS_BUNKER_BIN",
        named.display()
    );
    named
}

/// The path of a program on the `PATH` of the test run, with its links followed.
pub fn host_tool(name: &str) -> PathBuf {
    env::split_paths(&env::var_os("PATH").unwrap_or_default())
        .map(|folder| folder.join(name))
        .find_map(|path| path.canonicalize().ok().filter(|real| real.is_file()))
        .unwrap_or_else(|| panic!("the test needs `{name}` on the PATH of the devshell"))
}

/// The folder of the clients and the servers of the tests.
fn test_tools() -> PathBuf {
    env::var_os("AGENTS_BUNKER_TEST_TOOLS").map_or_else(
        || panic!("AGENTS_BUNKER_TEST_TOOLS is not set: run the tests in the devshell"),
        PathBuf::from,
    )
}

/// The path of a client or a server of the tests.
pub fn test_tool(name: &str) -> PathBuf {
    let path = test_tools().join(name);
    assert!(path.exists(), "the test tools hold no `{name}`");
    path
}

/// What a command that ended left behind.
#[derive(Debug)]
pub struct Outcome {
    pub code: i32,
    pub stdout: String,
    pub stderr: String,
}

impl Outcome {
    /// Requires an exit code.
    #[track_caller]
    pub fn exits(self, code: i32) -> Self {
        assert_eq!(self.code, code, "the exit code is wrong: {self:#?}");
        self
    }

    /// Requires each text on stdout or stderr, without regard to case.
    #[track_caller]
    pub fn says(self, texts: &[&str]) -> Self {
        let all = format!("{}\n{}", self.stdout, self.stderr).to_lowercase();
        for text in texts {
            assert!(
                all.contains(&text.to_lowercase()),
                "nothing says {text:?}: {self:#?}"
            );
        }
        self
    }

    /// Requires each text on stderr, without regard to case.
    #[track_caller]
    pub fn stderr_says(self, texts: &[&str]) -> Self {
        let all = self.stderr.to_lowercase();
        for text in texts {
            assert!(
                all.contains(&text.to_lowercase()),
                "stderr does not say {text:?}: {self:#?}"
            );
        }
        self
    }

    /// Requires the path of a file on stderr, and the path of its folder apart
    /// from it. Both can stand there with `~` or in full.
    #[track_caller]
    pub fn names_file_and_folder(self, folder: &str, name: &str) -> Self {
        let file = format!("{folder}/{name}");
        assert!(self.stderr.contains(&file), "no {file}: {self:#?}");
        let rest = self.stderr.replace(&file, "");
        assert!(rest.contains(folder), "no folder {folder}: {self:#?}");
        self
    }

    /// Requires that neither stdout nor stderr holds one of the texts.
    #[track_caller]
    pub fn never_says(self, texts: &[&str]) -> Self {
        let all = format!("{}\n{}", self.stdout, self.stderr).to_lowercase();
        for text in texts {
            assert!(
                !all.contains(&text.to_lowercase()),
                "something says {text:?}: {self:#?}"
            );
        }
        self
    }

    /// Requires the number of a line on stdout or stderr, as a word of its own.
    #[track_caller]
    pub fn names_line(self, line: usize) -> Self {
        let all = format!("{}\n{}", self.stdout, self.stderr);
        assert!(
            all.split(|letter: char| !letter.is_ascii_alphanumeric())
                .any(|word| word == line.to_string()),
            "nothing names the line {line}: {self:#?}"
        );
        self
    }

    /// The one versioned object on stdout.
    #[track_caller]
    pub fn json(&self) -> Value {
        versioned(&self.stdout).unwrap_or_else(|why| panic!("stdout: {why}: {self:#?}"))
    }

    /// The `error` of the one versioned object on stderr.
    #[track_caller]
    pub fn error(&self) -> Value {
        let object =
            versioned(&self.stderr).unwrap_or_else(|why| panic!("stderr: {why}: {self:#?}"));
        object["error"].clone()
    }
}

fn versioned(text: &str) -> Result<Value, String> {
    let value: Value = serde_json::from_str(text).map_err(|why| why.to_string())?;
    if value["schema_version"] == 1 {
        Ok(value)
    } else {
        Err("schema_version is not 1".to_owned())
    }
}

/// One start of the program or of another command.
pub struct Start<'a> {
    fixture: &'a Fixture,
    argv: Vec<String>,
    folder: PathBuf,
    env: BTreeMap<String, String>,
    input: Option<String>,
    /// The command cannot reach the user who runs the tests.
    shielded: bool,
}

impl Start<'_> {
    pub fn dir(mut self, folder: impl AsRef<Path>) -> Self {
        folder.as_ref().clone_into(&mut self.folder);
        self
    }

    pub fn env(mut self, name: &str, value: impl AsRef<OsStr>) -> Self {
        let value = value.as_ref().to_str().expect("a value in UTF-8");
        self.env.insert(name.to_owned(), value.to_owned());
        self
    }

    /// Takes a variable away.
    pub fn without(mut self, name: &str) -> Self {
        self.env.remove(name);
        self
    }

    pub fn stdin(mut self, text: &str) -> Self {
        self.input = Some(text.to_owned());
        self
    }

    /// Puts another command in front, such as an outer sandbox.
    pub fn under(mut self, outer: Vec<String>) -> Self {
        self.argv.splice(0..0, outer);
        self
    }

    /// Gives the command a network of its own. It then reaches no server of the
    /// host, such as the display of the user who runs the tests.
    pub fn own_network(self) -> Self {
        let outer = ["bwrap", "--dev-bind", "/", "/", "--unshare-net", "--"];
        self.under(outer.map(str::to_owned).to_vec())
    }

    /// Keeps the command away from the user who runs the tests, for a case with
    /// a wrong `HOME`. The host is read-only outside the folder of the test, `/run`
    /// is empty, the network is its own, and the user database names the home
    /// folder of the test.
    #[track_caller]
    pub fn shielded(mut self) -> Self {
        let root = self.fixture.root.display().to_string();
        let owner = self.fixture.root.metadata().expect("the folder");
        let line = format!(
            "ada:x:{}:{}::{}:/bin/sh\n",
            owner.uid(),
            owner.gid(),
            self.fixture.home.display()
        );
        let users = self.fixture.write("users", &line).display().to_string();
        let shield = format!(
            "bwrap --unshare-net --ro-bind / / --dev /dev --dev-bind /proc /proc --tmpfs /run \
             --ro-bind {users} /etc/passwd --bind {root} {root} --"
        );
        let shield: Vec<String> = shield.split_whitespace().map(str::to_owned).collect();
        // The proof of the shield. With no `HOME`, bash asks the C library for the
        // home folder, as a program does.
        let probe = format!("{root}-probe");
        let script = format!("echo ~; if echo > {probe}; then echo open; fi 2>/dev/null");
        let mut proof = self.fixture.start(&["bash", "-c", &script]);
        proof.shielded = true;
        let proof = proof.without("HOME").under(shield.clone()).go();
        let home = format!("{}\n", self.fixture.home.display());
        assert_eq!(proof.stdout, home, "the shield is open: {proof:#?}");
        self.shielded = true;
        self.under(shield)
    }

    /// The command, for a test that starts it itself.
    #[track_caller]
    pub fn command(self) -> Command {
        let home = self.env.get("HOME").map(Path::new);
        let own = |home: &Path| home.starts_with(&self.fixture.root) && home.is_dir();
        assert!(
            self.shielded || home.is_some_and(|home| home == self.fixture.home || own(home)),
            "a command with a wrong HOME needs the shield"
        );
        let mut command = Command::new(&self.argv[0]);
        command
            .args(&self.argv[1..])
            .env_clear()
            .envs(&self.env)
            .current_dir(&self.folder);
        command
    }

    /// Runs the command to its end, and searches its output for each secret.
    #[track_caller]
    pub fn go(mut self) -> Outcome {
        let (fixture, input) = (self.fixture, self.input.take().unwrap_or_default());
        let name = self.argv.join(" ");
        let output = assert_cmd::Command::from_std(self.command())
            .timeout(LIMIT * 3)
            .write_stdin(input)
            .output()
            .unwrap_or_else(|why| panic!("cannot run `{name}`: {why}"));
        let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
        let outcome = Outcome {
            code: output
                .status
                .code()
                .unwrap_or_else(|| panic!("`{name}` did not end by itself: {output:?}")),
            stdout: text(&output.stdout),
            stderr: text(&output.stderr),
        };
        fixture.holds_no_secret(&name, &outcome.stdout);
        fixture.holds_no_secret(&name, &outcome.stderr);
        outcome
    }
}

/// The gateway of a test, which the test itself started.
pub struct Gateway {
    pub process: Running,
    log: PathBuf,
    output: PathBuf,
}

impl Gateway {
    /// What the gateway wrote to stderr so far, which systemd puts in its journal.
    pub fn log(&self) -> String {
        fs::read_to_string(&self.log).expect("the log is readable")
    }

    /// What the gateway wrote to stdout so far.
    pub fn output(&self) -> String {
        fs::read_to_string(&self.output).expect("the output is readable")
    }
}

/// The number of the fixtures that exist now.
static FIXTURES: AtomicUsize = AtomicUsize::new(0);

/// The world of one test.
pub struct Fixture {
    pub root: PathBuf,
    pub home: PathBuf,
    /// A folder on the `PATH`. The jail shows it only when a list names it.
    pub bin: PathBuf,
    pub runtime: PathBuf,
    env: RefCell<BTreeMap<String, String>>,
    secrets: RefCell<Vec<String>>,
    ports: Cell<u16>,
    range: OnceCell<(u16, TcpListener)>,
    logs: Cell<u32>,
    // The last field, because the folder goes after each process ended.
    _folder: TempDir,
}

impl Fixture {
    /// A user with a git identity, two secrets, a projects folder, and an empty
    /// configuration.
    pub fn new() -> Self {
        let fixture = Self::with_folders(None);
        fixture.write("systemd/answer", "running\n");
        fixture.write("systemd/calls", "");
        fixture.write("systemd/environment", "");
        fixture.script(
            "bin/systemctl",
            &SYSTEMCTL.replace("@root@", &fixture.root.to_string_lossy()),
        );
        fixture
    }

    /// The home folder and the user manager of the user who runs the test, with
    /// no trace of the program. The test changes both, so it needs a host that
    /// nobody uses.
    pub fn on_this_host() -> Self {
        assert!(
            env::var_os("AGENTS_BUNKER_TEST_VM").is_some_and(|value| value == "1"),
            "this test changes the home folder and the services of its user: run it in a \
             virtual machine with AGENTS_BUNKER_TEST_VM=1"
        );
        let folder = |name: &str| {
            PathBuf::from(env::var_os(name).unwrap_or_else(|| panic!("{name} is not set")))
        };
        let fixture = Self::with_folders(Some((folder("HOME"), folder("XDG_RUNTIME_DIR"))));
        let real = host_tool("systemctl");
        let real = real.parent().expect("a folder").display().to_string();
        fixture.set_env("PATH", format!("{real}:{}", fixture.search_path()));
        // An earlier test left its service.
        let service = "agents-bunker.service";
        fixture
            .start(&["systemctl", "--user", "disable", "--now", service])
            .go();
        for path in [
            "~/.config/agents-bunker",
            "~/.config/systemd/user/agents-bunker.service",
            "~/.local/state/agents-bunker",
        ] {
            let path = fixture.path(path);
            let _ = fs::remove_dir_all(&path).or_else(|_| fs::remove_file(&path));
        }
        fixture
            .start(&["systemctl", "--user", "daemon-reload"])
            .go()
            .exits(0);
        fixture.config("");
        fixture
    }

    fn with_folders(folders: Option<(PathBuf, PathBuf)>) -> Self {
        adopt_orphans();
        let folder = tempfile::Builder::new()
            .prefix("ab-")
            .tempdir_in("/tmp")
            .expect("a folder");
        let root = folder.path().canonicalize().expect("a real folder");
        let (home, runtime) = folders.unwrap_or_else(|| (root.join("home"), root.join("run")));
        let fixture = Self {
            home,
            bin: root.join("bin"),
            runtime,
            env: RefCell::default(),
            secrets: RefCell::default(),
            ports: Cell::new(0),
            range: OnceCell::new(),
            logs: Cell::new(0),
            root,
            _folder: folder,
        };
        FIXTURES.fetch_add(1, Ordering::SeqCst);
        for path in ["~/Projects", "bin", "run", "systemd", "logs"] {
            fixture.mkdir(path);
        }
        fs::set_permissions(&fixture.runtime, Permissions::from_mode(0o700)).expect("a mode");
        // No test asks the Nix daemon of the host.
        fixture.script(
            "bin/nix",
            "#!/bin/sh\necho 'error: no daemon' >&2\nexit 1\n",
        );
        // A maintenance in the background changes a repository after the command
        // that started it.
        fixture.write(
            "~/.gitconfig",
            "[user]\n\tname = Ada Tester\n\temail = ada@example.com\n[init]\n\tdefaultBranch = main\n[maintenance]\n\tauto = false\n",
        );
        for (name, value) in [
            ("AB", program().to_str().expect("a path in UTF-8")),
            (
                "AB_FIXTURE",
                fixture.root.to_str().expect("a path in UTF-8"),
            ),
            ("HOME", fixture.home.to_str().expect("a path in UTF-8")),
            ("LANG", "C.UTF-8"),
            ("LOGNAME", "ada"),
            ("PATH", &fixture.search_path()),
            // The tests compare dates in UTC.
            ("TZ", "UTC"),
            ("USER", "ada"),
            (
                "XDG_RUNTIME_DIR",
                fixture.runtime.to_str().expect("a path in UTF-8"),
            ),
        ] {
            fixture.set_env(name, value);
        }
        // The secrets that a user has with no service of the program.
        fixture.write(
            "~/.ssh/id_ed25519",
            &format!("{}\n", fixture.secret("ssh-key")),
        );
        let login = format!("https://ada:{}@example.com\n", fixture.secret("git"));
        fixture.write("~/.config/git/credentials", &login);
        fixture.config("");
        fixture
    }

    pub fn search_path(&self) -> String {
        // The host supplies `git`, and its folder can hold an old `bwrap`. It comes
        // last, so that each tool of the devshell wins.
        let host = ["env", "bash", "grep", "sed", "bwrap", "rclone", "git"]
            .map(|name| host_tool(name).parent().expect("a folder").to_owned());
        let mut folders = vec![self.bin.clone(), test_tools()];
        folders.extend(host);
        folders.extend(["/usr/bin", "/bin"].map(PathBuf::from));
        env::join_paths(folders)
            .expect("a PATH")
            .into_string()
            .expect("a PATH in UTF-8")
    }

    /// Turns `~/a` and `a` into paths of the test.
    pub fn path(&self, path: impl AsRef<Path>) -> PathBuf {
        let path = path.as_ref();
        path.strip_prefix("~")
            .map_or_else(|_| self.root.join(path), |rest| self.home.join(rest))
    }

    pub fn mkdir(&self, path: impl AsRef<Path>) -> PathBuf {
        let path = self.path(path);
        fs::create_dir_all(&path).unwrap_or_else(|why| panic!("{}: {why}", path.display()));
        path
    }

    pub fn write(&self, path: impl AsRef<Path>, text: &str) -> PathBuf {
        let path = self.path(path);
        self.mkdir(path.parent().expect("a folder"));
        fs::write(&path, text).unwrap_or_else(|why| panic!("{}: {why}", path.display()));
        path
    }

    /// Puts a new file in the place of the old one with a rename, as a program
    /// does that writes its file in one step. No old file needs to exist.
    pub fn replace(&self, path: impl AsRef<Path>, text: &str) -> PathBuf {
        let new = self.write("new", text);
        let path = self.path(path);
        self.mkdir(path.parent().expect("a folder"));
        fs::rename(new, &path).unwrap_or_else(|why| panic!("{}: {why}", path.display()));
        path
    }

    /// Writes a program.
    pub fn script(&self, path: impl AsRef<Path>, text: &str) -> PathBuf {
        let path = self.write(path, text);
        fs::set_permissions(&path, Permissions::from_mode(0o755)).expect("a mode");
        path
    }

    pub fn link(&self, target: impl AsRef<Path>, path: impl AsRef<Path>) -> PathBuf {
        let path = self.path(path);
        self.mkdir(path.parent().expect("a folder"));
        // A link can replace a file of the fixture.
        let _ = fs::remove_file(&path);
        symlink(target, &path).expect("a link");
        path
    }

    #[track_caller]
    pub fn read(&self, path: impl AsRef<Path>) -> String {
        let path = self.path(path);
        fs::read_to_string(&path).unwrap_or_else(|why| panic!("{}: {why}", path.display()))
    }

    pub fn exists(&self, path: impl AsRef<Path>) -> bool {
        self.path(path).symlink_metadata().is_ok()
    }

    /// The mode, the time, and the content of each file and folder of the home
    /// folder. Two equal values mean that nothing changed.
    pub fn home_state(&self) -> BTreeMap<PathBuf, String> {
        let mut found = BTreeMap::new();
        let mut open = vec![self.home.clone()];
        while let Some(path) = open.pop() {
            let about = path.symlink_metadata().expect("the path exists");
            let content = if about.is_dir() {
                open.extend(
                    fs::read_dir(&path)
                        .expect("a readable folder")
                        .map(|entry| entry.expect("an entry").path()),
                );
                String::new()
            } else if about.is_symlink() {
                format!("{:?}", fs::read_link(&path))
            } else {
                format!("{:?}", fs::read(&path))
            };
            let (mode, time) = (
                about.permissions().mode(),
                about.modified().expect("a time"),
            );
            found.insert(path, format!("{mode:o} {time:?} {content}"));
        }
        found
    }

    /// Sets a variable for each later start.
    pub fn set_env(&self, name: &str, value: impl AsRef<OsStr>) {
        let value = value.as_ref().to_str().expect("a value in UTF-8");
        self.env
            .borrow_mut()
            .insert(name.to_owned(), value.to_owned());
    }

    /// Makes a secret. No output and no log of the program can hold it.
    pub fn secret(&self, label: &str) -> String {
        let random = tempfile::Builder::new()
            .rand_bytes(20)
            .prefix("")
            .tempfile()
            .expect("a name");
        let random = random
            .path()
            .file_name()
            .and_then(OsStr::to_str)
            .expect("a name")
            .to_owned();
        // The guard also finds the first and the last characters alone.
        let (first, last) = random.split_at(10);
        self.guard(&first[..8]);
        self.guard(&last[2..]);
        format!("{first}-planted-{label}-{last}")
    }

    /// Adds a text to the secrets, with its form in Basic authentication.
    pub fn guard(&self, secret: &str) {
        let mut secrets = self.secrets.borrow_mut();
        secrets.push(secret.to_owned());
        secrets.extend(base64_forms(secret));
    }

    #[track_caller]
    fn holds_no_secret(&self, name: &str, text: &str) {
        for secret in self.secrets.borrow().iter() {
            assert!(
                !text.contains(secret.as_str()),
                "the output of `{name}` holds a planted secret"
            );
        }
    }

    /// Writes `config.toml` after the line `version = 1`. `{bin}`, `{root}`, and
    /// `{home}` stand for the folders of the test.
    pub fn config(&self, text: &str) -> PathBuf {
        self.catalog("config", text)
    }

    /// Writes a file of the configuration folder after the line `version = 1`,
    /// such as `tools/demo`.
    pub fn catalog(&self, name: &str, text: &str) -> PathBuf {
        let text = [
            ("{bin}", &self.bin),
            ("{root}", &self.root),
            ("{home}", &self.home),
        ]
        .iter()
        .fold(text.to_owned(), |text, (mark, path)| {
            text.replace(mark, &path.to_string_lossy())
        });
        self.write(
            format!("~/.config/agents-bunker/{name}.toml"),
            &format!("version = 1\n{text}"),
        )
    }

    /// Prepares any command with the environment of the user.
    pub fn start<S: AsRef<OsStr>>(&self, argv: &[S]) -> Start<'_> {
        let text = |part: &S| {
            part.as_ref()
                .to_str()
                .expect("an argument in UTF-8")
                .to_owned()
        };
        Start {
            fixture: self,
            argv: argv.iter().map(text).collect(),
            folder: self.home.clone(),
            env: self.env.borrow().clone(),
            input: None,
            shielded: false,
        }
    }

    /// Prepares a command of the program.
    pub fn ab(&self, args: &[&str]) -> Start<'_> {
        let mut start = self.start(&[program()]);
        start.argv.extend(args.iter().map(|&arg| arg.to_owned()));
        start
    }

    /// Prepares a shell script in the jail.
    pub fn jail(&self, folder: impl AsRef<Path>, script: &str) -> Start<'_> {
        self.ab(&["run", "--", "sh", "-c", script]).dir(folder)
    }

    /// Runs each command in one jail, and tells which ones succeed.
    #[track_caller]
    pub fn can(&self, folder: impl AsRef<Path>, commands: &[&str]) -> Vec<bool> {
        self.can_with(&[], folder, commands)
    }

    /// Does the same with more arguments of `run`, such as a profile.
    #[track_caller]
    pub fn can_with(
        &self,
        args: &[&str],
        folder: impl AsRef<Path>,
        commands: &[&str],
    ) -> Vec<bool> {
        const REPORT: &str = r#"for command; do
            if sh -c "$command" >/dev/null 2>&1; then echo yes; else echo no; fi
        done"#;
        let line = [&["run"], args, &["--", "sh", "-c", REPORT, "sh"], commands].concat();
        let outcome = self.ab(&line).dir(folder).go().exits(0);
        outcome.stdout.lines().map(|line| line == "yes").collect()
    }

    /// Opens a session in the jail that runs several scripts.
    pub fn session(&self, folder: impl AsRef<Path>) -> Session {
        Session::start(self.ab(&["run", "--", "sh"]).dir(folder).command())
    }

    /// Waits until a session in the project sees what the host did before.
    #[track_caller]
    pub fn follow(&self, project: &Path, session: &mut Session) {
        let mark = self.write(project.join("now"), "");
        until(LIMIT, "the session sees a change of the host", || {
            session.can("test -e now").then_some(())
        });
        fs::remove_file(mark).expect("the mark goes");
    }

    /// Requires that no command of the session can take a folder away from its
    /// path. `mv` copies what it cannot rename, so `--no-copy` makes it only try
    /// the system call. The same commands pass on a folder that nothing holds.
    #[track_caller]
    pub fn stays_in_place(&self, session: &mut Session, folder: impl AsRef<Path>) {
        let folder = self.path(folder);
        let parent = folder.parent().expect("a parent").display();
        let ways = |path: &str| {
            [
                format!("mv --no-copy -T '{path}' '{parent}/moved'"),
                format!("mv -T '{path}' '{parent}/moved'"),
                format!("mv --exchange --no-copy -T '{parent}/spare' '{path}'"),
            ]
        };
        let (code, output) = session.run(&format!("cd '{parent}' && mkdir free spare"));
        assert_eq!(code, 0, "{output}");
        for way in ways(&format!("{parent}/free")) {
            let (code, output) = session.run(&format!(
                "{way} && {{ test -d '{parent}/free' || mv '{parent}/moved' '{parent}/free'; }}"
            ));
            assert_eq!(code, 0, "{way}: {output}");
        }

        let number = || folder.metadata().expect("the folder is on the host").ino();
        let before = number();
        for way in ways(&folder.display().to_string()) {
            assert!(!session.can(&way), "a command passed: {way}");
            assert_eq!(number(), before, "another folder is there after: {way}");
        }
        let (code, output) = session.run(&format!("cd '{parent}' && rmdir free spare"));
        assert_eq!(code, 0, "{output}");
    }

    /// Runs git on the host, and returns what it printed.
    #[track_caller]
    pub fn git(&self, folder: impl AsRef<Path>, args: &[&str]) -> String {
        let outcome = self.start(&[&["git"], args].concat()).dir(folder).go();
        assert_eq!(outcome.code, 0, "git {args:?}: {outcome:#?}");
        outcome.stdout.trim_end().to_owned()
    }

    /// Makes a git repository with one commit.
    pub fn repository(&self, path: &str) -> PathBuf {
        let folder = self.mkdir(path);
        self.git(&folder, &["init", "--quiet"]);
        self.write(folder.join("README.md"), "a project\n");
        self.git(&folder, &["add", "README.md"]);
        self.git(&folder, &["commit", "--quiet", "-m", "start"]);
        folder
    }

    /// Creates each missing folder of the program, as the user does once.
    #[track_caller]
    pub fn setup(&self) -> Outcome {
        let outcome = self.ab(&["setup", "--yes"]).go();
        assert!(
            !matches!(outcome.code, 64 | 70 | 77),
            "the setup did not run: {outcome:#?}"
        );
        outcome
    }

    /// The calls of `systemctl` so far, except those that only read.
    pub fn service_changes(&self) -> Vec<String> {
        const READS: [&str; 6] = ["is-", "show", "status", "list-", "cat ", "--version"];
        self.read("systemd/calls")
            .lines()
            .filter(|line| !READS.iter().any(|read| line.contains(read)))
            .map(str::to_owned)
            .collect()
    }

    /// A port that no other test takes, in this run or in another run at the same
    /// time. It is free for the gateway and for a server on `127.0.0.1`. The ports
    /// stay below those of outgoing connections.
    pub fn port(&self) -> u16 {
        let (first, _) = self.range.get_or_init(claim_range);
        loop {
            let next = self.ports.get();
            assert!(next < RANGE - 1, "the test took each port of its range");
            self.ports.set(next + 1);
            let free = |address| TcpListener::bind((address, first + next)).is_ok();
            if free(Ipv4Addr::LOCALHOST) && GATEWAY.into_iter().all(free) {
                return first + next;
            }
        }
    }

    /// A file for the output of a server.
    pub fn new_log(&self, name: &str) -> PathBuf {
        self.logs.set(self.logs.get() + 1);
        self.root.join(format!("logs/{name}-{}", self.logs.get()))
    }

    /// Starts the gateway, and waits until it listens on each port.
    #[track_caller]
    pub fn gateway(&self, ports: &[u16]) -> Gateway {
        self.gateway_with(self.ab(&["gateway", "run"]), ports)
    }

    /// Starts the gateway from a prepared command.
    #[track_caller]
    pub fn gateway_with(&self, start: Start<'_>, ports: &[u16]) -> Gateway {
        let log = self.new_log("gateway");
        let output = self.new_log("gateway-output");
        let child = start
            .command()
            .stdin(std::process::Stdio::null())
            .stdout(File::create(&output).expect("a file"))
            .stderr(File::create(&log).expect("a log"))
            .spawn()
            .expect("the gateway starts");
        let mut gateway = Gateway {
            process: Running(child),
            log,
            output,
        };
        until(LISTENS, "the gateway listens", || {
            if let Some(status) = gateway.process.ended() {
                panic!("the gateway ended with {status}: {}", gateway.log());
            }
            ports.iter().all(|&port| listens(port)).then_some(())
        });
        assert!(
            gateway.process.ended().is_none(),
            "the gateway ended: {}",
            gateway.log()
        );
        gateway
    }

    /// Requires that the gateway has these TCP listeners and no other one. The
    /// gateway closes its open files to each other process, so nobody can ask which
    /// sockets are its own. Here it has a network of its own, where each listener
    /// is its own. No other gateway of the test can run at the same time.
    #[track_caller]
    pub fn gateway_listens_only_on(&self, expected: &[(String, u16)]) {
        let outer = "bwrap --die-with-parent --dev-bind / / --unshare-net --";
        let outer = outer.split(' ').map(str::to_owned).collect();
        let mut gateway = self.gateway_with(self.ab(&["gateway", "run"]).under(outer), &[]);
        let bwrap = gateway.process.0.id();
        let inside = until(LIMIT, "the gateway has its own network", || {
            assert!(gateway.process.ended().is_none(), "{}", gateway.log());
            child_of(bwrap).filter(|&pid| process_file(pid, "comm").trim() != "bwrap")
        });
        let start = Instant::now();
        while listeners(inside) != expected && start.elapsed() < LISTENS {
            assert!(gateway.process.ended().is_none(), "{}", gateway.log());
            thread::sleep(Duration::from_millis(20));
        }
        throughout(Duration::from_secs(2), "the listeners stay", || {
            assert_eq!(listeners(inside), expected);
            gateway.process.ended().is_none()
        });
        signal("KILL", inside);
        gateway.process.wait(LIMIT);
    }

    /// The processes that this test started, with their arguments. A process that
    /// protects its memory does not show its fixture, so it counts only while no
    /// other fixture is there.
    pub fn processes(&self) -> Vec<(u32, String)> {
        let alone = FIXTURES.load(Ordering::SeqCst) == 1;
        processes_with(&format!("AB_FIXTURE={}", self.root.display()), alone)
    }
}

/// The three texts, one of which the base64 form of each longer text holds that
/// holds `secret`. They differ by the place where `secret` starts.
pub fn base64_forms(secret: &str) -> [String; 3] {
    const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    [0, 1, 2].map(|before| {
        let bytes = [&vec![0; before], secret.as_bytes()].concat();
        let letters: String = bytes
            .as_chunks::<3>()
            .0
            .iter()
            .map(|part| {
                part.iter()
                    .fold(0, |all, &byte| all << 8 | usize::from(byte))
            })
            .flat_map(|all| [18, 12, 6, 0].map(|shift| char::from(LETTERS[all >> shift & 63])))
            .collect();
        // The first letters also hold bits of the text before.
        letters[[0, 2, 3][before]..].to_owned()
    })
}

/// Tells whether the gateway accepts a connection on a port.
pub fn listens(port: u16) -> bool {
    connect(port).is_ok()
}

impl Drop for Fixture {
    fn drop(&mut self) {
        // A process that a test left behind ends here, in the jail or outside. Where
        // a test has several fixtures, the last one also ends each process that
        // protects its memory, whichever fixture it came from.
        for _ in 0..100 {
            let left = self.processes();
            if left.is_empty() {
                break;
            }
            for (pid, _) in left {
                let _ = Command::new("sh")
                    .args(["-c", "kill -s KILL \"$0\" 2>/dev/null", &pid.to_string()])
                    .status();
            }
            thread::sleep(Duration::from_millis(20));
        }
        FIXTURES.fetch_sub(1, Ordering::SeqCst);
        if !thread::panicking() {
            for log in fs::read_dir(self.root.join("logs"))
                .expect("the logs")
                .flatten()
            {
                let text = fs::read(log.path()).unwrap_or_default();
                self.holds_no_secret(
                    &log.path().to_string_lossy(),
                    &String::from_utf8_lossy(&text),
                );
            }
        }
        // git-annex takes the write permission of its folders away, and the
        // folder of the test can go only with it.
        let _ = Command::new("chmod")
            .args(["-R", "u+rwX"])
            .arg(&self.root)
            .stderr(Stdio::null())
            .status();
    }
}

/// The limit for the start of the gateway. A source of a secret can take 30
/// seconds before it counts as failed.
const LISTENS: Duration = Duration::from_secs(45);

/// A line of a shell for a script that then searches `/run` and `/tmp` in the
/// jail. It ends the script with 9 where one of them is the folder of the host,
/// which can hold a secret of the user. It reads no entry of a folder.
pub fn stops_in_a_folder_of_the_host() -> String {
    let host = ["/run", "/tmp"].map(|folder| {
        let about = fs::metadata(folder).expect("the folder is on the host");
        format!("{}:{}", about.dev(), about.ino())
    });
    // With no answer of `stat`, the script ends too.
    format!(
        "for folder in /run /tmp; do case $(stat -L -c %d:%i $folder) in {}|'') \
         echo \"$folder is that of the host\"; exit 9 ;; esac; done",
        host.join("|")
    )
}

/// A command that proves its run. Its output is `RAN`, which no error can hold,
/// because the shell computes it.
pub const RUNS: &str = "echo mark-$((6*7))";
pub const RAN: &str = "mark-42";

/// Tells whether a text names the command that starts the gateway where its
/// service file is missing.
pub fn names_the_start(text: &str) -> bool {
    text.contains("agents-bunker gateway run")
}

/// The ports that one test can take.
const RANGE: u16 = 100;

/// Takes a range of ports, and returns its first port. The listener on the last
/// port holds the range until the test ends.
fn claim_range() -> (u16, TcpListener) {
    let start = std::process::id() % 220;
    (start..start + 220)
        .find_map(|number| {
            let first = 10_000 + u16::try_from(number % 220).ok()? * RANGE;
            let claim = TcpListener::bind((Ipv4Addr::LOCALHOST, first + RANGE - 1)).ok()?;
            Some((first, claim))
        })
        .expect("a range of free ports")
}

/// Ends a process that a test looks up by itself.
pub fn kill(pid: u32) {
    signal("KILL", pid);
}

/// The arguments of an outer sandbox that shows the whole host, with another
/// `/etc`. It leaves out each name of `without`, and `extra` adds arguments.
pub fn host_with_other_etc(without: &[&str], extra: &[&str]) -> Vec<String> {
    let mut argv = ["bwrap", "--dev-bind", "/", "/", "--tmpfs", "/etc"]
        .map(str::to_owned)
        .to_vec();
    for entry in fs::read_dir("/etc").expect("/etc is readable").flatten() {
        let path = entry.path().to_string_lossy().into_owned();
        if without.contains(&path.as_str()) {
            continue;
        }
        if let Ok(target) = fs::read_link(&path) {
            argv.extend([
                "--symlink".to_owned(),
                target.to_string_lossy().into_owned(),
                path,
            ]);
        } else {
            argv.extend(["--ro-bind-try".to_owned(), path.clone(), path]);
        }
    }
    argv.extend(extra.iter().map(|&arg| arg.to_owned()));
    argv.push("--".to_owned());
    argv
}
