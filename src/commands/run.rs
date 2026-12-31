//! The command `run`.

use std::ffi::OsString;
use std::fs;
use std::io;
use std::os::fd::RawFd;
use std::os::unix::process::CommandExt as _;
use std::process::Command;

use rustix::process::{DumpableBehavior, set_dumpable_behavior};

use crate::adapters::bubblewrap::{HostBubblewrap, Variables};
use crate::cli::RunArgs;
use crate::context::Context;
use crate::error::{AppError, Exit};
use crate::services::session;

pub fn run(context: &Context<'_>, arguments: &RunArgs) -> Result<Exit, AppError> {
    // A dump of this process could hold a login token.
    // SATISFIES tokens:credential-is-in-no-process-list
    set_dumpable_behavior(DumpableBehavior::NotDumpable).map_err(|why| AppError::Jail {
        message: format!("the kernel does not turn off the core dump of the program: {why}"),
        next: "take the call `prctl` out of the filter of system calls that starts the program"
            .to_owned(),
    })?;
    let (profile, command) = (arguments.profile.as_deref(), &arguments.command);
    if context.is_in_jail() {
        let (command, variables) = session::inside(context, profile, command)?;
        return Err(in_this_jail(&command, variables));
    }
    // SATISFIES jail:two-marks-prove-the-jail
    if context.claims_jail() {
        return Err(AppError::Jail {
            message: "the variable AGENTS_BUNKER_JAIL is set outside the jail".to_owned(),
            next: "unset AGENTS_BUNKER_JAIL".to_owned(),
        });
    }
    close_open_files().map_err(|why| AppError::Jail {
        message: format!("the open files of the caller do not close: {why}"),
        next: "make sure that /proc shows the processes".to_owned(),
    })?;
    let variables = std::env::vars_os().collect();
    let program = std::env::current_exe().ok();
    session::start(
        context,
        &HostBubblewrap,
        program,
        variables,
        profile,
        command,
    )
    .map(Exit::Command)
}

/// Closes each file and folder that the caller left open, except stdin, stdout,
/// and stderr. The program itself must hold none open here.
/// SATISFIES jail:unlisted-path-is-absent
fn close_open_files() -> io::Result<()> {
    let number = |entry: fs::DirEntry| entry.file_name().to_str()?.parse().ok();
    // An entry keeps the folder of the list open, so only the numbers stay.
    let numbers = fs::read_dir("/proc/self/fd")?
        .map(|entry| entry.map(number))
        .collect::<io::Result<Vec<Option<RawFd>>>>()?;
    for number in numbers.into_iter().flatten().filter(|number| *number > 2) {
        // The number of that folder is in the list too, and is closed already.
        let _ = nix::unistd::close(number);
    }
    Ok(())
}

/// Puts the command in the place of this process, and returns only when it
/// cannot start.
/// SATISFIES jail:run-inside-the-jail-runs-as-is
fn in_this_jail(command: &[OsString], variables: Variables) -> AppError {
    let Some((name, arguments)) = command.split_first() else {
        return session::no_command(command, false);
    };
    let why = Command::new(name).args(arguments).envs(variables).exec();
    session::no_command(command, why.kind() != io::ErrorKind::NotFound)
}

#[cfg(test)]
mod tests {
    use std::os::fd::IntoRawFd as _;

    use super::*;

    /// Runs itself again, because the numbers belong to the whole process.
    /// VERIFIES jail:unlisted-path-is-absent
    #[test]
    fn only_the_three_streams_stay_open() {
        const AGAIN: &str = "AGAIN";
        if std::env::var_os(AGAIN).is_some() {
            let numbers = ["/", "/dev/null"].map(|path| {
                let file = fs::File::open(path).expect("an open file");
                file.into_raw_fd()
            });
            let is_open = |number: &RawFd| fs::exists(format!("/proc/self/fd/{number}"));
            let count = |numbers: &[RawFd]| {
                let open = numbers.iter().map(|number| is_open(number).expect("/proc"));
                open.filter(|is_open| *is_open).count()
            };
            assert_eq!(count(&numbers), 2);
            close_open_files().expect("a list of the open files");
            assert_eq!((count(&numbers), count(&[0, 1, 2])), (0, 3));
            return;
        }
        let output = Command::new(std::env::current_exe().expect("the tests"))
            .args([
                "--exact",
                "commands::run::tests::only_the_three_streams_stay_open",
            ])
            .env(AGAIN, "1")
            .output()
            .expect("a run");
        let text = String::from_utf8_lossy(&output.stdout);
        assert!(output.status.success(), "{text}");
        assert!(text.contains("1 passed"), "{text}");
    }
}
