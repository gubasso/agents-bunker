//! The program `bwrap`, which builds the jail.

use std::collections::BTreeMap;
use std::ffi::{CString, OsString};
use std::fs::File;
use std::io::{self, PipeWriter, Write as _};
use std::os::fd::{AsRawFd as _, OwnedFd};
use std::os::unix::ffi::OsStrExt as _;
use std::os::unix::fs::{FileExt as _, PermissionsExt as _};
use std::os::unix::process::ExitStatusExt as _;
use std::path::{Path, PathBuf};
use std::process::{ExitStatus, Stdio};
use std::sync::mpsc;
use std::time::Duration;

use landlock::{BitFlags, Ruleset, RulesetAttr as _, RulesetError, RulesetStatus, Scope};
use rustix::event::{PollFd, PollFlags, poll};
use rustix::fs::{
    CWD, MemfdFlags, Mode, OFlags, ResolveFlags, memfd_create, mkdirat, openat, openat2,
};
use rustix::io::{Errno, FdFlags, fcntl_setfd};
use rustix::process::{
    Pid, PidfdFlags, Signal, WaitId, WaitIdOptions, getppid, kill_current_process_group,
    pidfd_open, pidfd_send_signal, waitid,
};
use serde::Deserialize;
use tokio::io::{AsyncBufReadExt as _, BufReader};
use tokio::net::unix::pipe;
use tokio::process::{Child, Command};
use tokio::signal::unix::{SignalKind, signal};
use tokio::sync::oneshot;
use tokio::time::{Instant, sleep_until};

use super::git::{content, is_own};
use crate::domain::commondir::OWN;
use crate::domain::key_store;
use crate::domain::layout::{Argument, Layout, Node};

/// The time that a command has to end after a stop signal.
const GRACE: Duration = Duration::from_secs(30);

/// A script that looks for the program `$1` in the places where `bwrap` looks. It
/// ends with 0 for one that can run, with 126 for one that is not executable, and
/// with 127 for none. A builtin of the shell is no program.
const LOOK: &str = r#"
look() {
    if [ -f "$1" ] && [ -x "$1" ]; then exit 0; fi
    if [ -e "$1" ]; then end=126; fi
}
set -f
IFS=:
end=127
case $1 in
    '') ;;
    */*) look "$1" ;;
    *) for folder in ${PATH-/bin:/usr/bin}; do look "${folder:-.}/$1"; done ;;
esac
exit $end
"#;

/// The variables of a command.
pub type Variables = BTreeMap<OsString, OsString>;

/// The start of one command in a jail.
pub struct Start<'a> {
    pub layout: &'a Layout,
    pub variables: &'a Variables,
    pub command: &'a [OsString],
    pub token: Option<&'a Token>,
    /// The empty file that covers each hidden one.
    pub empty: &'a Path,
    /// The command has its own terminal session, so the kernel does not tell it
    /// about a new size of the window.
    pub forwards_size: bool,
    /// The command can send a signal to each process of the user.
    pub opens_signals: bool,
}

/// The login token of the agent.
#[derive(Clone, PartialEq, Eq)]
pub struct Token {
    /// The variable that tells the agent the number of the pipe.
    pub variable: String,
    pub value: OsString,
}

/// How a start ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    /// The status of the command, or 128 plus the number of the signal that
    /// ended it.
    Status(u8),
    NotStarted,
    /// The kernel cannot keep the signals of the command inside its session.
    OpenSignals,
}

/// Why a command did not start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Cause {
    /// The jail does not show the command.
    NoCommand,
    NotExecutable,
    /// The jail starts now, and the command is there and executable.
    Unknown,
    /// The words of `bwrap`.
    NoJail(String),
}

/// Why the program cannot run `bwrap`.
#[derive(Debug)]
pub enum Failure {
    /// A link took the place of a part of the path.
    Link(PathBuf),
    /// A path of the host does not open.
    Path(PathBuf, io::Error),
    System(io::Error),
}

impl From<Errno> for Failure {
    fn from(why: Errno) -> Self {
        Self::System(why.into())
    }
}

impl From<io::Error> for Failure {
    fn from(why: io::Error) -> Self {
        Self::System(why)
    }
}

pub trait Bubblewrap {
    /// What `bwrap --version` prints, or nothing on a host with no `bwrap`.
    fn version(&self) -> Option<String>;
    /// Runs a command in its jail, up to its end.
    fn run(&self, start: &Start<'_>) -> Result<End, Failure>;
    /// Finds out why a command did not start.
    fn explain(&self, start: &Start<'_>) -> Result<Cause, Failure>;
}

/// The `bwrap` of the host.
pub struct HostBubblewrap;

impl Bubblewrap for HostBubblewrap {
    fn version(&self) -> Option<String> {
        let mut command = std::process::Command::new(program()?);
        command.env_clear();
        let output = command.arg("--version").stdin(Stdio::null()).output();
        Some(String::from_utf8_lossy(&output.ok()?.stdout).into_owned())
    }

    /// A thread of its own enters the scopes and starts `bwrap`. It lives as long as
    /// `bwrap`, because the jail ends with the thread that started it. During the
    /// session, the main thread stays outside the scopes, so it can stop the job of
    /// the program.
    /// SATISFIES jail:jail-ends-with-its-parent
    fn run(&self, start: &Start<'_>) -> Result<End, Failure> {
        std::thread::scope(|threads| {
            let (sender, started) = mpsc::channel();
            let session = threads.spawn(move || {
                if !starts(start.opens_signals, &close_scopes(start.opens_signals)) {
                    return Ok(End::OpenSignals);
                }
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()?;
                runtime.block_on(run(start, sender))
            });
            // A start that fails sends no number.
            started.iter().flatten().for_each(stop_with);
            let ended = session.join();
            ended.unwrap_or_else(|panic| std::panic::resume_unwind(panic))
        })
    }

    /// `bwrap` tells its error only on the stderr that it shares with the
    /// command. So a second start with the same layout runs a harmless script
    /// that looks for the command. It enters the same scopes, because a variable of
    /// the session can load a file of the session into the script. The first start
    /// already judged their status.
    /// SATISFIES jail:run-returns-the-status-of-the-command
    /// SATISFIES jail:network-and-processes-are-shared
    fn explain(&self, start: &Start<'_>) -> Result<Cause, Failure> {
        let _ = close_scopes(start.opens_signals);
        let (mut command, _open) = command(start, None)?;
        let name = start.command.first().cloned().unwrap_or_default();
        command.args(["/bin/sh", "-c", LOOK, "sh"]).arg(name);
        let output = command.stdin(Stdio::null()).output()?;
        Ok(match output.status.code() {
            Some(0) => Cause::Unknown,
            Some(126) => Cause::NotExecutable,
            Some(127) => Cause::NoCommand,
            _ => {
                let words = String::from_utf8_lossy(&output.stderr);
                let file = program().and_then(|program| program.metadata().ok());
                let mode = file.map_or(0, |file| file.permissions().mode());
                Cause::NoJail(no_jail(&words, mode))
            }
        })
    }
}

/// Stops the job of the program each time that `bwrap` stops, up to the end of
/// `bwrap`. So a script or a pipe around the program stops with the command. The
/// status of `bwrap` stays for the thread that started it.
/// SATISFIES program:terminal-takes-no-input-from-the-jail
fn stop_with(bwrap: u32) {
    let wait = |options| waitid(WaitId::Pid(Pid::from_raw(bwrap.cast_signed())?), options).ok()?;
    let next = WaitIdOptions::STOPPED | WaitIdOptions::EXITED | WaitIdOptions::NOWAIT;
    while wait(next).is_some_and(|status| status.stopped()) {
        // A `bwrap` that goes on again by now has no stop to take.
        if wait(WaitIdOptions::STOPPED | WaitIdOptions::NOHANG).is_some() {
            let _ = kill_current_process_group(Signal::TSTP);
        }
    }
}

/// Closes each abstract socket that a process outside made, for this thread and
/// for each process that it starts from now on. The same holds for a signal to a
/// process outside, except where the signals stay open.
/// SATISFIES jail:host-sockets-are-closed
/// SATISFIES jail:network-and-processes-are-shared
fn close_scopes(opens_signals: bool) -> Result<RulesetStatus, RulesetError> {
    let mut scopes = BitFlags::from(Scope::AbstractUnixSocket);
    if !opens_signals {
        scopes |= Scope::Signal;
    }
    let rules = Ruleset::default().scope(scopes)?;
    Ok(rules.create()?.restrict_self()?.ruleset)
}

/// Decides if a session starts. The library gives no error for a kernel that
/// cannot close a scope, only a status. With open signals, such a kernel starts
/// the jail all the same.
/// SATISFIES jail:failed-start-runs-nothing
const fn starts(opens_signals: bool, status: &Result<RulesetStatus, RulesetError>) -> bool {
    opens_signals || matches!(status, Ok(RulesetStatus::FullyEnforced))
}

/// The words of `bwrap`, and the setuid bit of its file as a possible cause.
/// SATISFIES jail:failed-start-runs-nothing
fn no_jail(words: &str, mode: u32) -> String {
    let words = words.trim().trim_start_matches("bwrap: ");
    if mode & Mode::SUID.bits() == 0 {
        words.to_owned()
    } else {
        format!("{words} (a possible cause is the setuid bit of `bwrap`)")
    }
}

/// The first `bwrap` on the `PATH` of the caller. A variable of the
/// configuration can give the command another `PATH`.
fn program() -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|folder| folder.join("bwrap"))
        .find(|program| program.is_file())
}

/// The command `bwrap` up to the command in the jail, and each file that it
/// takes as an open descriptor.
fn command(
    start: &Start<'_>,
    status: Option<&PipeWriter>,
) -> Result<(std::process::Command, Vec<OwnedFd>), Failure> {
    let mut variables = start.variables.clone();
    let mut open_files = Vec::new();
    if let Some(token) = start.token {
        let pipe = pipe_with(token)?;
        let number = pipe.as_raw_fd().to_string();
        variables.insert(OsString::from(&token.variable), number.into());
        open_files.push(pipe);
    }
    // `bwrap` itself gets no variable, because one can name a file of a session
    // that the loader of the host then runs outside the jail. A NUL in a text stops
    // the start, because `bwrap` would take the rest as options.
    let text = |it: &OsString| CString::new(it.as_bytes()).map(CString::into_bytes_with_nul);
    let set = |(name, value)| Ok([b"--setenv\0".to_vec(), text(name)?, text(value)?].concat());
    let sets: io::Result<Vec<_>> = variables.iter().map(set).collect();
    let file = file_with(&sets?.concat())?;
    for (path, kind) in &start.layout.create {
        create(path, kind)?;
    }
    for (path, text) in &start.layout.git {
        create_in_git(path, *text)?;
    }
    let missing = || io::Error::from(io::ErrorKind::NotFound);
    let mut command = std::process::Command::new(program().ok_or_else(missing)?);
    command.env_clear();
    if let Some(status) = status {
        fcntl_setfd(status, FdFlags::empty()).map_err(io::Error::from)?;
        let number = status.as_raw_fd().to_string();
        command.args(["--json-status-fd", &number]);
    }
    // The filter fits in the pipe. `bwrap` closes its end after it read it, and
    // starts nothing where the kernel does not take it.
    // SATISFIES jail:host-sockets-are-closed
    let (filter, mut writer) = io::pipe()?;
    writer.write_all(&key_store::filter())?;
    fcntl_setfd(&filter, FdFlags::empty()).map_err(io::Error::from)?;
    command.args(["--seccomp", &filter.as_raw_fd().to_string()]);
    open_files.push(filter.into());
    command.args(["--args", &file.as_raw_fd().to_string()]);
    open_files.push(file);
    for argument in &start.layout.arguments {
        match argument {
            Argument::Text(text) => {
                command.arg(text);
            }
            Argument::Open(path) => {
                // `bwrap` inherits the descriptor, and closes it after the mount.
                let file = open(path, OFlags::PATH)?;
                command.arg(file.as_raw_fd().to_string());
                open_files.push(file);
            }
            Argument::Empty => {
                command.arg(start.empty);
            }
            Argument::Data(text) => {
                let file = file_with(text.as_bytes())?;
                command.arg(file.as_raw_fd().to_string());
                open_files.push(file);
            }
        }
    }
    Ok((command, open_files))
}

/// An open file in memory with this content. `bwrap` reads and closes it.
fn file_with(content: &[u8]) -> io::Result<OwnedFd> {
    let file = File::from(memfd_create("client-file", MemfdFlags::empty())?);
    // This write leaves the place of the next read at the start.
    file.write_all_at(content, 0)?;
    Ok(file.into())
}

/// A pipe that holds the token and its end. The command inherits it from `bwrap`.
/// SATISFIES agents:token-variable-is-handed-over
fn pipe_with(token: &Token) -> io::Result<OwnedFd> {
    let (reader, mut writer) = io::pipe()?;
    writer.write_all(token.value.as_bytes())?;
    fcntl_setfd(&reader, FdFlags::empty())?;
    Ok(reader.into())
}

/// Opens a path with no link followed in any part of it.
/// SATISFIES jail:read-only-inside-writable
pub fn open(path: &Path, flags: OFlags) -> Result<OwnedFd, Failure> {
    let opened = openat2(CWD, path, flags, Mode::empty(), ResolveFlags::NO_SYMLINKS);
    opened.map_err(|why| failure(path, why))
}

fn failure(path: &Path, why: Errno) -> Failure {
    match why {
        Errno::LOOP => Failure::Link(path.to_owned()),
        _ => Failure::Path(path.to_owned(), why.into()),
    }
}

/// Creates a missing folder, or an empty file, and each missing folder above it,
/// for the user only. What is already there stays as it is.
/// The caller gives the real place, because this follows no link in any part of
/// the path. Where it meets one, it creates nothing behind it, and the error
/// names the path that it left out.
/// SATISFIES jail:links-stay-links
pub fn create(place: &Path, kind: &Node) -> Result<(), Failure> {
    let flags = OFlags::PATH | OFlags::CLOEXEC;
    let is_there = |path: &Path| match open(path, flags) {
        Ok(_) => Ok(true),
        Err(Failure::Path(_, why)) if why.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(why) => Err(why),
    };
    if is_there(place)? {
        return Ok(());
    }
    let (Some(parent), Some(name)) = (place.parent(), place.file_name()) else {
        return Ok(());
    };
    create(parent, &Node::Folder)?;
    let parent = open(parent, flags)?;
    let made = if *kind == Node::File {
        let new = OFlags::CREATE | OFlags::EXCL | OFlags::RDWR | OFlags::CLOEXEC;
        openat(parent, name, new, Mode::RUSR | Mode::WUSR).map(drop)
    } else {
        mkdirat(parent, name, Mode::RWXU)
    };
    match made {
        // Another session can create the same path.
        Ok(()) | Err(Errno::EXIST) => Ok(()),
        Err(why) => Err(failure(place, why)),
    }
}

/// Creates a missing part of a git folder with the mode of a normal file or folder, for
/// the other users of a shared repository. A failed write can leave a part of the text.
/// SATISFIES write-set:git-hooks-stay-protected
fn create_in_git(place: &Path, text: Option<&str>) -> Result<(), Failure> {
    let made = if let Some(text) = text {
        let new = OFlags::CREATE | OFlags::EXCL | OFlags::RDWR | OFlags::CLOEXEC;
        let mode = Mode::from_raw_mode(0o666);
        openat2(CWD, place, new, mode, ResolveFlags::NO_SYMLINKS).and_then(|file| {
            let written = File::from(file).write_all(text.as_bytes());
            written.map_err(|why| Errno::from_io_error(&why).unwrap_or(Errno::IO))
        })
    } else {
        let above = place.parent().unwrap_or(place);
        let above = open(above, OFlags::PATH | OFlags::CLOEXEC)?;
        let name = place.file_name().unwrap_or_default();
        mkdirat(above, name, Mode::from_raw_mode(0o777))
    };
    match made {
        // Another session can create the same path.
        Err(Errno::EXIST) if text != Some(OWN) || is_own(|| content(place)) => Ok(()),
        made => made.map_err(|why| failure(place, why)),
    }
}

/// One line of the status that `bwrap` writes.
#[derive(Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case", default)]
struct Status {
    /// The process of the command.
    child_pid: Option<i32>,
    /// Only a command that started gives it.
    exit_code: Option<u8>,
}

/// What a session waits for.
enum Event {
    Status(Status),
    /// `bwrap` closed the status, because it ends.
    Closed,
    Stop(Signal),
    Resized,
    GraceIsOver,
}

/// SATISFIES jail:stop-signal-reaches-the-command
async fn run(start: &Start<'_>, started: mpsc::Sender<Option<u32>>) -> Result<End, Failure> {
    let mut hangup = signal(SignalKind::hangup())?;
    let mut terminate = signal(SignalKind::terminate())?;
    let mut resize = signal(SignalKind::window_change())?;
    let mut parent = parent()?;

    let (reader, writer) = io::pipe()?;
    let mut status = BufReader::new(pipe::Receiver::from_owned_fd(reader.into())?).lines();
    let (mut bwrap, open_files) = command(start, Some(&writer))?;
    bwrap.args(start.command);
    let mut session = Session::new(Command::from(bwrap).spawn()?);
    let _ = started.send(session.bwrap.id());
    // `bwrap` now holds the only writer, so its end closes the status.
    drop((writer, open_files));

    loop {
        let deadline = session.deadline;
        let event = tokio::select! {
            line = status.next_line() => line?.map_or(Event::Closed, |line| {
                Event::Status(serde_json::from_str(&line).unwrap_or_default())
            }),
            _ = hangup.recv() => Event::Stop(Signal::HUP),
            _ = terminate.recv() => Event::Stop(Signal::TERM),
            () = ended(parent.as_mut()) => {
                parent = None;
                Event::Stop(Signal::TERM)
            }
            _ = resize.recv(), if start.forwards_size => Event::Resized,
            () = sleep_until(deadline.unwrap_or_else(Instant::now)), if deadline.is_some() => {
                Event::GraceIsOver
            }
        };
        match event {
            Event::Status(status) => session.learn(&status),
            Event::Stop(signal) => session.stop(signal),
            Event::Resized => session.send(Signal::WINCH),
            Event::GraceIsOver => session.kill(),
            Event::Closed => return session.end().await,
        }
    }
}

/// The command in the jail, as the program sees it.
struct Session {
    bwrap: Child,
    /// The process of the command, once `bwrap` names it.
    command: Option<OwnedFd>,
    /// The first stop signal, which can arrive before the command starts.
    stop: Option<Signal>,
    deadline: Option<Instant>,
    status: Option<u8>,
}

impl Session {
    const fn new(bwrap: Child) -> Self {
        Self {
            bwrap,
            command: None,
            stop: None,
            deadline: None,
            status: None,
        }
    }

    fn learn(&mut self, status: &Status) {
        if let Some(pid) = status.child_pid.and_then(Pid::from_raw) {
            // A command that ended already has no descriptor, and needs none.
            self.command = pidfd_open(pid, PidfdFlags::empty()).ok();
            if let Some(signal) = self.stop {
                self.send(signal);
            }
        }
        self.status = status.exit_code.or(self.status);
    }

    /// Passes a stop signal on. The time starts with the first one.
    fn stop(&mut self, signal: Signal) {
        self.send(signal);
        self.stop.get_or_insert(signal);
        self.deadline.get_or_insert_with(|| Instant::now() + GRACE);
    }

    fn send(&self, signal: Signal) {
        if let Some(command) = &self.command {
            // The command can be gone already.
            let _ = pidfd_send_signal(command, signal);
        }
    }

    fn kill(&mut self) {
        self.deadline = None;
        self.send(Signal::KILL);
        if self.command.is_none() {
            let _ = self.bwrap.start_kill();
        }
    }

    async fn end(mut self) -> Result<End, Failure> {
        let ended = self.bwrap.wait().await?;
        Ok(end(self.status, ended, self.stop))
    }
}

/// The end of a start, from the status of the command, the status of `bwrap`,
/// and a stop signal that the command got.
/// SATISFIES jail:run-returns-the-status-of-the-command
fn end(command: Option<u8>, bwrap: ExitStatus, stop: Option<Signal>) -> End {
    let signal = bwrap.signal().or_else(|| stop.map(Signal::as_raw));
    let of_signal = || u8::try_from(128 + signal?).ok();
    command
        .or_else(of_signal)
        .map_or(End::NotStarted, End::Status)
}

/// Tells the end of the process that started the program, or nothing where that
/// process is not visible. A thread of its own waits, because the main thread
/// serves the session, and the safe wait of tokio on a pidfd is deprecated.
/// SATISFIES jail:jail-ends-with-its-parent
fn parent() -> io::Result<Option<oneshot::Receiver<()>>> {
    let Some(parent) = getppid() else {
        return Ok(None);
    };
    let opened = pidfd_open(parent, PidfdFlags::empty());
    // Another process can have the number of a parent that ended.
    if getppid() != Some(parent) {
        return Err(io::Error::other("the process that started it ended"));
    }
    let process = opened?;
    let (sender, receiver) = oneshot::channel();
    std::thread::spawn(move || {
        let mut waits = [PollFd::new(&process, PollFlags::IN)];
        while poll(&mut waits, None) == Err(Errno::INTR) {}
        // The session can be over already.
        let _ = sender.send(());
    });
    Ok(Some(receiver))
}

/// Waits for the end of a process, and forever for none.
async fn ended(process: Option<&mut oneshot::Receiver<()>>) {
    if let Some(process) = process
        && process.await.is_ok()
    {
        return;
    }
    std::future::pending::<()>().await;
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::symlink;

    use super::*;

    /// VERIFIES jail:failed-start-runs-nothing
    /// VERIFIES jail:host-sockets-are-closed
    #[test]
    fn only_open_signals_start_on_a_kernel_with_no_scope() {
        use RulesetStatus::{FullyEnforced, NotEnforced, PartiallyEnforced};
        // No scope at all is an error of the library.
        let error = || Ruleset::default().create().map(|_| NotEnforced);
        for (status, expected) in [
            (Ok(FullyEnforced), true),
            (Ok(PartiallyEnforced), false),
            (Ok(NotEnforced), false),
            (error(), false),
        ] {
            assert_eq!(starts(false, &status), expected, "{status:?}");
            assert!(starts(true, &status), "{status:?}");
        }
    }

    /// Runs itself again under a usual umask and under a narrow one.
    /// VERIFIES write-set:git-hooks-stay-protected
    #[test]
    fn a_part_of_a_git_folder_is_new_or_right() {
        const NAME: &str = "adapters::bubblewrap::tests::a_part_of_a_git_folder_is_new_or_right";
        const MODE: &str = "FOLDER_MODE";
        let Some(mode) = std::env::var_os(MODE) else {
            for (mask, mode) in [("022", "755"), ("002", "775"), ("077", "700")] {
                let output = std::process::Command::new("sh")
                    .args(["-c", "umask $1 && exec \"$0\" --exact \"$2\""])
                    .arg(std::env::current_exe().expect("the tests"))
                    .args([mask, NAME])
                    .env(MODE, mode)
                    .output()
                    .expect("a run");
                let text = String::from_utf8_lossy(&output.stdout);
                assert!(output.status.success(), "{mask}: {text}");
                assert!(text.contains("1 passed"), "{mask}: {text}");
            }
            return;
        };
        let mode = u32::from_str_radix(mode.to_str().expect("a mode"), 8).expect("a mode");
        let folder = tempfile::tempdir().expect("a folder");
        let root = folder.path().canonicalize().expect("a real folder");
        let mode_of = |path: &Path| fs::metadata(path).expect("a path").permissions().mode();
        for (name, text, mode) in [
            ("hooks", None, mode),
            ("config.worktree", Some(""), mode & 0o666),
            ("commondir", Some(OWN), mode & 0o666),
        ] {
            let path = root.join(name);
            // The second start meets the path of the first one.
            for _ in 0..2 {
                create_in_git(&path, text).expect("a new path");
            }
            assert_eq!(mode_of(&path) & 0o777, mode, "{name}");
        }
        assert_eq!(
            content(&root.join("commondir")).expect("a file"),
            OWN.as_bytes()
        );

        // A wrong one came after the look.
        let path = root.join("wrong");
        for text in ["", "../other\n"] {
            fs::write(&path, text).expect("a file");
            let result = create_in_git(&path, Some(OWN));
            assert!(matches!(result, Err(Failure::Path(found, _)) if found == path));
            assert_eq!(fs::read_to_string(&path).expect("a file"), text);
        }
        let link = root.join("link");
        symlink(root.join("commondir"), &link).expect("a link");
        assert!(create_in_git(&link, Some(OWN)).is_err());
    }

    /// VERIFIES jail:run-returns-the-status-of-the-command
    #[test]
    fn the_status_of_the_command_wins() {
        let exit = |code: i32| ExitStatus::from_raw(code << 8);
        let killed = ExitStatus::from_raw;
        for (command, bwrap, stop, expected) in [
            (Some(3), exit(3), None, End::Status(3)),
            (Some(0), exit(0), Some(Signal::TERM), End::Status(0)),
            (Some(70), exit(70), None, End::Status(70)),
            // Only a command that started has a status.
            (None, exit(1), None, End::NotStarted),
            // The interrupt key ends `bwrap`, and so the command.
            (None, killed(2), None, End::Status(130)),
            // A stop signal came before the command started.
            (None, exit(1), Some(Signal::TERM), End::Status(143)),
        ] {
            assert_eq!(end(command, bwrap, stop), expected, "{command:?} {bwrap}");
        }
    }

    /// VERIFIES jail:run-returns-the-status-of-the-command
    /// VERIFIES jail:failed-start-runs-nothing
    #[test]
    fn the_script_tells_what_stands_at_a_command() {
        let folder = tempfile::tempdir().expect("a folder");
        let root = folder.path();
        for (name, mode) in [("a/plain", 0o600), ("b/tool", 0o700), ("b/plain", 0o600)] {
            let file = root.join(name);
            fs::create_dir_all(file.parent().expect("a folder")).expect("a folder");
            fs::write(&file, "").expect("a file");
            fs::set_permissions(&file, fs::Permissions::from_mode(mode)).expect("a mode");
        }
        fs::create_dir(root.join("a/tool")).expect("a folder");
        let path = format!("{0}/a::{0}/b", root.display());
        for (name, expected) in [
            // The folder with the same name does not stop the search.
            ("tool", 0),
            ("plain", 126),
            ("none", 127),
            ("", 127),
            ("b/tool", 0),
            ("b/plain", 126),
            // An empty part of the PATH is the current folder.
            ("b", 126),
            ("./b", 126),
            ("b/none", 127),
            ("*", 127),
            ("type", 127),
            ("if", 127),
            ("export", 127),
        ] {
            let mut script = std::process::Command::new("/bin/sh");
            script.args(["-c", LOOK, "sh", name]).current_dir(root);
            let status = script.env_clear().env("PATH", &path).status();
            assert_eq!(status.expect("a status").code(), Some(expected), "{name}");
        }
    }

    /// VERIFIES jail:configuration-sets-variables
    /// VERIFIES jail:failed-start-runs-nothing
    #[test]
    fn a_nul_in_a_variable_adds_no_option_and_creates_nothing() {
        let folder = tempfile::tempdir().expect("a folder");
        let new = folder.path().join("new");
        let mut layout = Layout::default();
        layout.create.push((new.clone(), Node::Folder));
        for (name, value) in [("A", "a\0--bind"), ("A\0--bind", "a")] {
            let start = Start {
                layout: &layout,
                variables: &[(name.into(), value.into())].into(),
                command: &[],
                token: None,
                empty: &new,
                forwards_size: false,
                opens_signals: false,
            };
            let result = command(&start, None);
            assert!(matches!(result, Err(Failure::System(why)) if why.to_string().contains("nul")));
            assert!(!new.exists());
        }
    }

    /// VERIFIES jail:failed-start-runs-nothing
    #[test]
    fn the_setuid_bit_is_a_possible_cause() {
        assert_eq!(no_jail("bwrap: no\n", 0o100_755), "no");
        assert!(
            no_jail("bwrap: no\n", 0o104_755).starts_with("no (a possible cause is the setuid")
        );
    }

    #[test]
    fn a_line_of_the_status_holds_the_process_or_the_exit_code() {
        for (line, child_pid, exit_code) in [
            (
                r#"{ "child-pid": 12, "mnt-namespace": 4026533609 }"#,
                Some(12),
                None,
            ),
            (r#"{ "exit-code": 3 }"#, None, Some(3)),
            (r#"{ "later": true }"#, None, None),
        ] {
            let expected = Status {
                child_pid,
                exit_code,
            };
            assert_eq!(
                serde_json::from_str::<Status>(line).expect("a status"),
                expected
            );
        }
    }

    /// VERIFIES jail:read-only-inside-writable
    #[test]
    fn no_path_opens_through_a_link() {
        let folder = tempfile::tempdir().expect("a folder");
        let root = folder.path().canonicalize().expect("a real folder");
        fs::create_dir_all(root.join("a/b")).expect("a folder");
        symlink(root.join("a"), root.join("link")).expect("a link");
        assert!(open(&root.join("a/b"), OFlags::PATH).is_ok());
        for path in ["link", "link/b"] {
            let path = root.join(path);
            let found = open(&path, OFlags::PATH);
            assert!(matches!(found, Err(Failure::Link(link)) if link == path));
            // A folder that is there behind the link does not count.
            for path in [path.clone(), path.join("new"), path.join("new/deep")] {
                for kind in [Node::Folder, Node::File] {
                    let made = create(&path, &kind);
                    assert!(matches!(made, Err(Failure::Link(_))), "{path:?}");
                }
            }
        }
        assert!(!root.join("a/new").exists() && !root.join("a/b/new").exists());
    }

    /// VERIFIES jail:missing-path-is-handled-by-its-kind
    #[test]
    fn a_new_folder_belongs_to_the_user_only() {
        let folder = tempfile::tempdir().expect("a folder");
        let root = folder.path().canonicalize().expect("a real folder");
        let new = root.join("a/b");
        for _ in 0..2 {
            create(&new, &Node::Folder).expect("a new folder");
            let mode = fs::metadata(&new).expect("a folder").permissions().mode();
            assert_eq!(mode & 0o777, 0o700);
        }
    }

    #[test]
    fn a_new_file_belongs_to_the_user_only_and_replaces_none() {
        let folder = tempfile::tempdir().expect("a folder");
        let root = folder.path().canonicalize().expect("a real folder");
        let new = root.join("a/file");
        create(&new, &Node::File).expect("a new file");
        for (path, expected) in [(root.join("a"), 0o700), (new.clone(), 0o600)] {
            let mode = fs::metadata(&path).expect("a path").permissions().mode();
            assert_eq!(mode & 0o777, expected, "{path:?}");
        }
        fs::write(&new, "text").expect("a file");
        create(&new, &Node::File).expect("the same file");
        assert_eq!(fs::read(&new).expect("a file"), b"text");
    }
}
