//! The memory of a process: who can read it, and whether the kernel writes a
//! dump of it. Each process here is a child of the test, because some hosts let
//! only a parent trace a process.

use std::fs::{self, File};
use std::io;
use std::os::unix::fs::{FileExt, MetadataExt};
use std::os::unix::process::ExitStatusExt;

use nix::sys::ptrace;
use nix::sys::wait::waitpid;
use nix::unistd::Pid;
use rustix::process::Signal;

use super::process::{LIMIT, Running, signal};

/// The arguments of a shell that becomes the program behind them. It first sets
/// the core limit as high as the host allows, so that no limit stops a dump.
pub fn with_core_limit() -> Vec<String> {
    let script = "limit=$(ulimit -H -c); \
        if [ \"$limit\" = 0 ]; then echo 'this host allows no core dump' >&2; exit 1; fi; \
        ulimit -S -c \"$limit\" && exec \"$@\"";
    ["sh", "-c", script, "sh"].map(str::to_owned).to_vec()
}

/// Tries to read the memory and the environment of a process, and to trace it.
pub fn looks(pid: u32) -> [(&'static str, io::Result<()>); 3] {
    [
        ("read of the memory", read_memory(pid)),
        (
            "read of the environment",
            fs::read(format!("/proc/{pid}/environ")).map(drop),
        ),
        ("trace", trace(pid)),
    ]
}

fn read_memory(pid: u32) -> io::Result<()> {
    let memory = File::open(format!("/proc/{pid}/mem"))?;
    let maps = fs::read_to_string(format!("/proc/{pid}/maps"))?;
    let (start, _) = maps.split_once('-').expect("a part of the memory");
    let start = u64::from_str_radix(start, 16).expect("an address");
    memory.read_exact_at(&mut [0; 16], start)
}

/// Starts to trace a process, and lets it go on.
fn trace(pid: u32) -> io::Result<()> {
    let pid = Pid::from_raw(pid.try_into().expect("a process id"));
    ptrace::attach(pid)?;
    waitpid(pid, None)?;
    ptrace::detach(pid, None)?;
    Ok(())
}

/// Tells whether a process allows no dump of itself. Its files in `/proc` then
/// do not belong to its user.
fn allows_no_dump(process: &mut Running) -> bool {
    // The files of a process that ended do not belong to its user either.
    assert_eq!(process.ended(), None, "the process ended too early");
    let file = format!("/proc/{}/status", process.0.id());
    let owner = fs::metadata(file).expect("the state of the process").uid();
    owner != rustix::process::geteuid().as_raw()
}

/// Ends `process` with SIGABRT, and requires that this signal ends it and that
/// the kernel writes no dump of it. A process that allows a dump fails the test
/// and gets no signal. Where the host shows no difference to `open`, a program
/// with no protection, it sends no signal and returns `false`, because the test
/// then proves nothing.
#[track_caller]
pub fn ends_with_no_dump(process: &mut Running, open: &mut Running) -> bool {
    if allows_no_dump(open) {
        return false;
    }
    assert!(allows_no_dump(process), "the program allows a core dump");
    signal("ABRT", process.0.id());
    let status = process.wait(LIMIT);
    // A program that ended in another way shows nothing about a dump.
    let abort = Some(Signal::ABORT.as_raw());
    assert_eq!(status.signal(), abort, "another end: {status}");
    assert!(!status.core_dumped(), "the kernel wrote a dump: {status}");
    true
}
