//! The commands `gateway`.

use std::io;

use rustix::process::{DumpableBehavior, set_dumpable_behavior};
use tokio::runtime::{Builder, Runtime};
use tokio::signal::unix::{Signal, SignalKind, signal};

use super::setup::no_home;
use crate::context::Context;
use crate::error::{AppError, Exit};
use crate::services::lists::place;
use crate::services::load::load;
use crate::services::session::has_home;
use crate::{gateway, output};

/// Runs the gateway until a stop signal.
/// SATISFIES setup:gateway-starts-with-the-session
pub fn run(context: &Context<'_>) -> Result<Exit, AppError> {
    // SATISFIES setup:setup-refuses-in-the-jail
    if context.is_in_jail() {
        return Err(AppError::NotInTheJail {
            message: "the gateway runs on the host",
            next: "ask the user to run `agents-bunker gateway run` on the host",
        });
    }
    // SATISFIES setup:setup-makes-a-host-ready
    if !has_home(context) {
        return Err(no_home());
    }
    for name in ["CONFIG", "DATA", "STATE", "CACHE"] {
        place(context, &format!("$XDG_{name}_HOME"))?;
    }
    // No other process of the user can then trace this one or read its memory.
    // SATISFIES tokens:credential-is-in-no-process-list
    set_dumpable_behavior(DumpableBehavior::NotDumpable).map_err(|why| AppError::Gateway {
        message: format!("the kernel does not protect its memory: {why}"),
        next: "take the call `prctl` out of the filter of system calls that starts the program"
            .to_owned(),
    })?;
    let (runtime, mut stops) = events().map_err(|why| AppError::Gateway {
        message: format!("the system gives it no event loop or no signal handler: {why}"),
        next: "make sure that the limits of the system leave it free descriptors".to_owned(),
    })?;
    let _lock = gateway::lock(context)?;
    // SATISFIES setup:gateway-refuses-a-broken-start
    match load(context) {
        Ok(loaded) => gateway::open(&runtime, context, &loaded),
        Err(mistakes) => output::error(&mistakes.into(), false),
    }
    let [terminate, hangup, interrupt] = &mut stops;
    runtime.block_on(async {
        tokio::select! {
            _ = terminate.recv() => (),
            _ = hangup.recv() => (),
            _ = interrupt.recv() => (),
        }
    });
    // A lookup of a name can still run, and the end does not wait for it.
    runtime.shutdown_background();
    Ok(Exit::Done)
}

/// The event loop, and the stop signals. They come before the lock, so that each one
/// ends a gateway with its code.
fn events() -> io::Result<(Runtime, [Signal; 3])> {
    let runtime = Builder::new_current_thread().enable_all().build()?;
    let guard = runtime.enter();
    let stops = [
        signal(SignalKind::terminate())?,
        signal(SignalKind::hangup())?,
        signal(SignalKind::interrupt())?,
    ];
    drop(guard);
    Ok((runtime, stops))
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead as _, BufReader};
    use std::os::unix::fs::MetadataExt as _;
    use std::process::{Command, Stdio};
    use std::{env, fs};

    use rustix::process::{Pid, Signal as Stop, getuid, kill_process};

    use super::*;
    use crate::adapters::files::fake::FakeFiles;
    use crate::adapters::git::fake::FakeGit;
    use crate::context::JAIL;
    use crate::domain::layout::MARK;

    /// VERIFIES setup:setup-refuses-in-the-jail
    /// VERIFIES setup:setup-makes-a-host-ready
    /// VERIFIES program:exit-codes-are-fixed
    #[test]
    fn a_wrong_start_names_its_cause() {
        let files = FakeFiles::default().with("/h/file", "");
        let files = files.with(&format!("{MARK}/file"), "");
        for (variables, code, named) in [
            (&[("HOME", "/h"), (JAIL, "1")][..], 77, "ask the user"),
            (&[("XDG_CONFIG_HOME", "/h")], 78, "HOME"),
            (&[("HOME", "/none")], 78, "HOME"),
            (&[("HOME", "/h/file")], 78, "HOME"),
            (&[("HOME", "h"), ("XDG_CONFIG_HOME", "/h")], 78, "HOME"),
            (
                &[("HOME", "/h"), ("XDG_CONFIG_HOME", "/h/..")],
                78,
                "XDG_CONFIG_HOME",
            ),
            (
                &[("HOME", "/h"), ("XDG_DATA_HOME", "a")],
                78,
                "XDG_DATA_HOME",
            ),
            (
                &[("HOME", "/h"), ("XDG_STATE_HOME", "/h/../a")],
                78,
                "XDG_STATE_HOME",
            ),
            (
                &[("HOME", "/h"), ("XDG_CACHE_HOME", "a")],
                78,
                "XDG_CACHE_HOME",
            ),
        ] {
            let git = FakeGit::default();
            let variable = |name: &str| {
                let mut given = variables.iter().filter(|(given, _)| *given == name);
                given.next().map(|(_, value)| value.into())
            };
            let context = Context::new(&files, &git, &variable).expect("a context");
            let why = run(&context).expect_err("a stop");
            assert_eq!(why.exit().code(), code, "{variables:?}");
            let text = format!("{why} {}", why.next());
            assert!(text.contains(named), "{text}");
        }
    }

    /// Runs itself again, because the signals belong to the whole process.
    /// VERIFIES setup:gateway-starts-with-the-session
    /// VERIFIES setup:gateway-refuses-a-broken-start
    /// VERIFIES tokens:credential-is-in-no-process-list
    #[test]
    fn a_gateway_with_a_broken_configuration_waits_for_a_stop_signal() {
        const AGAIN: &str = "AGAIN";
        if env::var_os(AGAIN).is_some() {
            let line = ["agents-bunker", "gateway", "run"].map(Into::into);
            assert_eq!(crate::commands::run(&line), Exit::Done);
            return;
        }
        let name = "commands::gateway::tests::a_gateway_with_a_broken_configuration_waits_for_a_stop_signal";
        let home = tempfile::tempdir().expect("a folder");
        let config = home.path().join(".config/agents-bunker/config.toml");
        fs::create_dir_all(config.parent().expect("a folder")).expect("a folder");
        for (stop, text) in [
            (Stop::TERM, "version = 1\n[jail]\nshow = [\"\n"),
            (Stop::HUP, "version = 0\n"),
            (Stop::INT, "version = 1\nwrong = 1\n"),
        ] {
            fs::write(&config, text).expect("a file");
            let mut gateway = Command::new(env::current_exe().expect("the tests"))
                .args(["--exact", name])
                .env_clear()
                .envs([("HOME", home.path()), (AGAIN, "1".as_ref())])
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .expect("a start");
            let log = gateway.stderr.take().expect("the log");
            let mut lines = BufReader::new(log).lines().map(|line| line.expect("text"));
            let path = config.to_str().expect("text");
            assert!(lines.any(|line| line.contains(path)), "{text}");
            // The kernel takes the files of a process that no other one can trace
            // away from its user.
            let status = format!("/proc/{}/status", gateway.id());
            let owner = fs::metadata(status).expect("the process").uid();
            assert_ne!(owner, getuid().as_raw());
            assert!(gateway.try_wait().expect("the process").is_none());

            let pid = Pid::from_child(&gateway);
            kill_process(pid, stop).expect("a signal");
            let output = gateway.wait_with_output().expect("an end");
            let text = String::from_utf8_lossy(&output.stdout);
            assert!(output.status.success(), "{stop:?}: {text}");
            assert!(text.contains("1 passed"), "{text}");
        }
    }
}
