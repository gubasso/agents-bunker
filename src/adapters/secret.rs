//! The source of a secret: a file or a command of the user.

use std::ffi::OsString;
use std::fs::{self, File, Metadata};
use std::io::{self, BufRead as _, BufReader, IsTerminal as _, PipeReader, Read};
use std::os::unix::ffi::OsStringExt as _;
use std::os::unix::fs::MetadataExt as _;
use std::os::unix::process::ExitStatusExt as _;
use std::path::Path;
use std::process::{Command, ExitStatus, Stdio};

use rustix::io::ioctl_fionbio;
use rustix::pipe::fcntl_setpipe_size;
use rustix::process::geteuid;

use crate::domain::key::printable;

/// The most bytes of a first line.
const LONGEST: usize = 8192;

/// Why a source gives no secret.
pub enum Failure {
    /// Another user can read or change the file. It holds the correction.
    Open(String),
    /// The source is missing, or it fails.
    Nothing(String),
}

impl From<io::Error> for Failure {
    fn from(why: io::Error) -> Self {
        Self::Nothing(why.to_string())
    }
}

/// The first line of a file that only the user can read and change.
/// SATISFIES tokens:agent-login-has-a-source
pub fn of_file(path: &Path) -> Result<OsString, Failure> {
    let found = regular(path)?;
    if found.uid() != geteuid().as_raw() {
        let owner = match found.uid() {
            0 => "root".to_owned(),
            other => format!("the user {other}"),
        };
        let next = "make yourself the owner in the tool that writes the file, or name another file";
        return Err(Failure::Open(format!("its owner is {owner}: {next}")));
    }
    if found.mode() & 0o066 != 0 {
        let path = printable(&path.to_string_lossy());
        return Err(Failure::Open(format!("chmod go= {path}")));
    }
    first_line(File::open(path)?)
}

/// The first line of a file with any owner and any mode.
/// SATISFIES tokens:secret-has-a-source
pub fn of_any_file(path: &Path) -> Result<OsString, Failure> {
    regular(path)?;
    first_line(File::open(path)?)
}

/// What the system says of a file. A pipe or a device can wait with no end.
fn regular(path: &Path) -> Result<Metadata, Failure> {
    let found = fs::metadata(path)?;
    let why = || Failure::Nothing("it is no regular file".to_owned());
    found.is_file().then_some(found).ok_or_else(why)
}

/// SATISFIES tokens:secret-has-a-source
fn first_line(from: impl Read) -> Result<OsString, Failure> {
    let mut line = Vec::new();
    // One more byte and the line break.
    let from = from.take(LONGEST as u64 + 2);
    BufReader::new(from).read_until(b'\n', &mut line)?;
    line.pop_if(|last| *last == b'\n');
    let why = match line.len() {
        0 => "its first line is empty",
        1..=LONGEST => return Ok(OsString::from_vec(line)),
        _ => "its first line is too long, above 8 KiB",
    };
    Err(Failure::Nothing(why.to_owned()))
}

/// The first line that a command prints. An error shows the error output of the command,
/// and never its output, which can hold the secret.
/// SATISFIES tokens:agent-login-has-a-source
/// SATISFIES program:output-holds-no-secret
pub fn of_command(command: &str) -> Result<OsString, Failure> {
    let asks = io::stdin().is_terminal() && io::stderr().is_terminal();
    let (status, output, errors) = run(command, asks)?;
    let cause = match (status.code(), status.signal()) {
        (Some(0), _) => return first_line(&*output),
        (Some(code), _) => format!("it ended with the exit code {code}"),
        // The limit and another SIGKILL look the same.
        (None, Some(9)) if !asks => "the signal 9 ended it, possibly because it ran longer than \
             30 seconds or its output is too long, above 64 KiB"
            .to_owned(),
        (None, signal) => format!("the signal {} ended it", signal.unwrap_or_default()),
    };
    let withheld = if output.is_empty() {
        ""
    } else {
        ". Its output is withheld, because it can hold the secret. To see it, run the command in \
         a terminal of the host"
    };
    let errors = String::from_utf8_lossy(&errors);
    let why = format!("{cause}, and it ran in the folder `/`{withheld}\n{errors}");
    Err(Failure::Nothing(why.trim_end().to_owned()))
}

/// Runs a command, and returns its status, its output, and its error output. Where it cannot
/// ask the user, SIGKILL ends it at the limit.
/// SATISFIES jail:configuration-sets-variables
fn run(command: &str, asks: bool) -> io::Result<(ExitStatus, Vec<u8>, Vec<u8>)> {
    let ((output, to_output), (errors, to_errors)) = (io::pipe()?, io::pipe()?);
    // Nobody reads during the run, and only the output has a limit.
    let _ = fcntl_setpipe_size(&errors, 1 << 20);
    let mut shell = Command::new(if asks { "sh" } else { "timeout" });
    if !asks {
        // It makes a process group, and its limit holds also after the end of this program.
        shell
            .args(["--signal=KILL", "30", "sh"])
            .stdin(Stdio::null())
            .stderr(to_errors);
    }
    let shell = shell.args(["-c", command]).current_dir("/");
    let status = shell.stdout(to_output).status()?;
    Ok((status, content(output)?, content(errors)?))
}

/// What a pipe holds now. A process that the command left behind can hold it open.
fn content(mut pipe: PipeReader) -> io::Result<Vec<u8>> {
    ioctl_fionbio(&pipe, true)?;
    let mut content = Vec::new();
    // Where the pipe is still open, the end of what it holds is an error.
    let _ = pipe.read_to_end(&mut content);
    Ok(content)
}
