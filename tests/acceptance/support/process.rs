//! Running processes: a wait with a limit, a session that stays open, and the
//! end of each process that a test started.

use std::fs;
use std::io::{BufRead, BufReader, ErrorKind, Write};
use std::process::{Child, ChildStdin, Command, ExitStatus, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::thread;
use std::time::{Duration, Instant};

/// The limit of a wait that takes no known time.
pub const LIMIT: Duration = Duration::from_secs(20);

const STEP: Duration = Duration::from_millis(20);

/// Polls until `probe` gives a value, and fails the test after `limit`.
pub fn until<T>(limit: Duration, what: &str, mut probe: impl FnMut() -> Option<T>) -> T {
    let start = Instant::now();
    loop {
        if let Some(value) = probe() {
            return value;
        }
        assert!(start.elapsed() < limit, "{limit:?} passed before {what}");
        thread::sleep(STEP);
    }
}

/// Polls for the whole time, and fails the test when `probe` is false once.
pub fn throughout(time: Duration, what: &str, mut probe: impl FnMut() -> bool) {
    let start = Instant::now();
    while start.elapsed() < time {
        assert!(probe(), "after {:?}, not true: {what}", start.elapsed());
        thread::sleep(STEP);
    }
}

/// Sends a signal, such as `TERM`, to a process.
pub fn signal(name: &str, pid: u32) {
    let status = Command::new("sh")
        .args([
            "-c",
            "kill -s \"$1\" \"$2\"",
            "kill",
            name,
            &pid.to_string(),
        ])
        .status()
        .expect("sh starts");
    assert!(status.success(), "cannot send {name} to {pid}");
}

/// Makes each process whose parent ended a child of the test, so that
/// `descendants` finds it.
pub fn adopt_orphans() {
    rustix::process::set_child_subreaper(Some(rustix::process::getpid()))
        .expect("the test adopts orphans");
}

/// The processes that the test started, and those that they started. No other
/// process of the host is one of them, so a test can open their environment.
pub fn descendants() -> Vec<u32> {
    let parents: Vec<(u32, u32)> = fs::read_dir("/proc")
        .expect("/proc is readable")
        .filter_map(|item| item.ok()?.file_name().to_str()?.parse().ok())
        .filter_map(|pid| {
            let stat = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
            // The name before the last `)` can hold any sign.
            let parent = stat.rsplit_once(')')?.1.split_whitespace().nth(1)?;
            Some((pid, parent.parse().ok()?))
        })
        .collect();
    let mut found = vec![std::process::id()];
    let mut next = 0;
    while let Some(&parent) = found.get(next) {
        next += 1;
        let children = parents.iter().filter(|(_, of)| *of == parent);
        found.extend(children.map(|(pid, _)| pid));
    }
    found.split_off(1)
}

/// The text of a file of a process, with a line for each entry. It is empty when
/// the process is gone.
pub fn process_file(pid: u32, name: &str) -> String {
    fs::read(format!("/proc/{pid}/{name}")).map_or_else(
        |_| String::new(),
        |bytes| String::from_utf8_lossy(&bytes).replace('\0', "\n"),
    )
}

/// The processes of the test whose environment holds the entry, with their
/// arguments. With `closed`, a process that protects its memory counts too,
/// because nobody can read its environment.
pub fn processes_with(entry: &str, closed: bool) -> Vec<(u32, String)> {
    descendants()
        .into_iter()
        .filter(|&pid| match fs::read(format!("/proc/{pid}/environ")) {
            Ok(text) => text
                .split(|&byte| byte == 0)
                .any(|line| line == entry.as_bytes()),
            Err(why) => closed && why.kind() == ErrorKind::PermissionDenied,
        })
        .map(|pid| {
            let line = process_file(pid, "cmdline");
            (pid, line.trim_end().replace('\n', " "))
        })
        // A process that ended has no arguments.
        .filter(|(_, line)| !line.is_empty())
        .collect()
}

/// A script that prints the environment and the command line of each process of
/// its own jail. The kernel refuses the environment of each other process. The
/// script first compares the user namespaces. In a jail with no namespace of its
/// own, it could open each process of the user, so it stops there.
pub fn own_processes() -> String {
    let host = fs::read_link("/proc/self/ns/user").expect("a user namespace");
    format!(
        "own=$(readlink /proc/self/ns/user); \
         if [ -z \"$own\" ] || [ \"$own\" = '{}' ]; then echo 'no namespace of its own'; exit 9; fi; \
         for process in /proc/[0-9]*; do \
         if [ \"$(readlink \"$process/ns/user\" 2>/dev/null)\" = \"$own\" ]; \
         then cat \"$process/environ\" \"$process/cmdline\" 2>/dev/null | tr '\\0' '\\n'; fi; done",
        host.display()
    )
}

/// The address and the port of each TCP socket on which the process listens.
pub fn listeners(pid: u32) -> Vec<(String, u16)> {
    let sockets: Vec<String> = fs::read_dir(format!("/proc/{pid}/fd"))
        .expect("the files of the process")
        .filter_map(|entry| fs::read_link(entry.ok()?.path()).ok())
        .filter_map(|link| {
            Some(
                link.to_str()?
                    .strip_prefix("socket:[")?
                    .strip_suffix(']')?
                    .to_owned(),
            )
        })
        .collect();
    let mut found = Vec::new();
    for table in ["/proc/net/tcp", "/proc/net/tcp6"] {
        for line in fs::read_to_string(table)
            .unwrap_or_default()
            .lines()
            .skip(1)
        {
            let fields: Vec<&str> = line.split_whitespace().collect();
            // 0A is the state of a socket that listens.
            if fields[3] == "0A" && sockets.iter().any(|socket| socket == fields[9]) {
                let (address, port) = fields[1].split_once(':').expect("an address");
                found.push((
                    address.to_owned(),
                    u16::from_str_radix(port, 16).expect("a port"),
                ));
            }
        }
    }
    found.sort();
    found
}

/// `127.0.0.1` in the form of `listeners`, on each byte order.
pub fn loopback() -> String {
    format!("{:08X}", u32::from_ne_bytes([127, 0, 0, 1]))
}

/// A child process that ends with its owner.
pub struct Running(pub Child);

impl Running {
    /// The exit status, or `None` while the process runs.
    pub fn ended(&mut self) -> Option<ExitStatus> {
        self.0.try_wait().expect("the process can be waited for")
    }

    /// Waits for the end of the process.
    pub fn wait(&mut self, limit: Duration) -> ExitStatus {
        until(limit, "the end of the process", || self.ended())
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        // The process can be gone already.
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

const DONE: &str = "@@done";

/// A shell in the jail that stays open and runs one script after another.
pub struct Session {
    /// Ends the process with the session.
    _process: Running,
    input: ChildStdin,
    lines: Receiver<String>,
}

impl Session {
    /// Starts `command`, which must run a shell that reads its standard input.
    pub fn start(mut command: Command) -> Self {
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .expect("the session starts");
        let input = child.stdin.take().expect("the input is a pipe");
        let output = BufReader::new(child.stdout.take().expect("the output is a pipe"));
        let (sender, lines) = channel();
        thread::spawn(move || {
            for line in output.lines().map_while(Result::ok) {
                if sender.send(line).is_err() {
                    break;
                }
            }
        });
        let mut session = Self {
            _process: Running(child),
            input,
            lines,
        };
        let (code, output) = session.run("echo ready");
        assert_eq!(
            (code, output.as_str()),
            (0, "ready\n"),
            "the session is not ready"
        );
        session
    }

    /// Tells whether a command succeeds.
    pub fn can(&mut self, command: &str) -> bool {
        self.run(command).0 == 0
    }

    /// Runs a script, and returns its exit code with its whole output.
    pub fn run(&mut self, script: &str) -> (i32, String) {
        let sent = writeln!(
            self.input,
            "( {script}\n) 2>&1 </dev/null; echo \"{DONE} $?\""
        )
        .and_then(|()| self.input.flush());
        assert!(sent.is_ok(), "the session ended before: {script}");
        let start = Instant::now();
        let mut output = String::new();
        loop {
            let left = (LIMIT * 2).saturating_sub(start.elapsed());
            match self.lines.recv_timeout(left) {
                Ok(line) => {
                    if let Some((text, code)) = line.split_once(DONE) {
                        output.push_str(text);
                        return (code.trim().parse().expect("a status"), output);
                    }
                    output.push_str(&line);
                    output.push('\n');
                }
                Err(RecvTimeoutError::Timeout) => panic!("no end of: {script}\n{output}"),
                Err(RecvTimeoutError::Disconnected) => {
                    panic!("the session ended during: {script}\n{output}")
                }
            }
        }
    }
}
