//! One handler for each command. It calls the parts below, and picks the exit
//! code.

mod catalog;
mod config;
mod doctor;
mod gateway;
mod run;
mod service;
mod setup;

#[cfg(test)]
pub use config::plain_and_json;

use std::ffi::OsString;

use clap::Parser as _;
use clap::error::ErrorKind;

use crate::adapters::files::HostFiles;
use crate::adapters::git::HostGit;
use crate::cli::{CatalogCommand, Cli, Command, ConfigCommand, GatewayCommand, ServiceCommand};
use crate::context::Context;
use crate::domain::key::printable;
use crate::error::{AppError, Exit};
use crate::output;
use crate::services::session;

/// Runs the command that the arguments name.
pub fn run(args: &[OsString]) -> Exit {
    let (result, as_json) = match Cli::try_parse_from(args) {
        Ok(cli) => {
            let as_json = cli.command.is_json();
            (dispatch(cli.command), as_json)
        }
        // The parser did not finish, so only the argument itself tells the form.
        Err(why) => (usage(why, args), args.iter().any(|it| it == "--json")),
    };
    result.unwrap_or_else(|error| {
        output::error(&error, as_json);
        error.exit()
    })
}

fn dispatch(command: Command) -> Result<Exit, AppError> {
    let variable = |name: &str| std::env::var_os(name);
    let context = || Context::new(&HostFiles, &HostGit, &variable);
    let at_home = |no_home: fn() -> AppError| {
        context().map_err(|why| match why {
            AppError::Usage { .. } => no_home(),
            why => why,
        })
    };
    match command {
        Command::Run(arguments) => run::run(&at_home(session::no_home)?, &arguments),
        Command::Config(ConfigCommand::List(arguments)) => config::list(&context()?, &arguments),
        Command::Config(ConfigCommand::Get(arguments)) => config::get(&context()?, &arguments),
        Command::Config(ConfigCommand::Options(arguments)) => config::options(&arguments),
        Command::Config(ConfigCommand::Migrate) => config::migrate(&context()?),
        Command::Catalog(CatalogCommand::List(arguments)) => catalog::list(&context()?, &arguments),
        Command::Catalog(CatalogCommand::View(arguments)) => catalog::view(&context()?, &arguments),
        Command::Service(ServiceCommand::List(arguments)) => service::list(&context()?, &arguments),
        Command::Gateway(GatewayCommand::Run) => gateway::run(&at_home(setup::no_home)?),
        Command::Setup(_) => setup::setup(&at_home(setup::no_home)?),
        Command::Doctor(arguments) => doctor::doctor(&context()?, &arguments),
    }
}

/// Prints the help or the version, or turns a mistake of the caller into an
/// error.
/// SATISFIES program:no-name-controls-the-terminal
fn usage(why: clap::Error, args: &[OsString]) -> Result<Exit, AppError> {
    // The parser quotes an argument as it is, so it reads the visible form of each one.
    let visible = args.iter().map(|it| printable(&it.to_string_lossy()));
    let why = Cli::try_parse_from(visible).err().unwrap_or(why);
    let text = why.to_string();
    match why.kind() {
        ErrorKind::DisplayHelp | ErrorKind::DisplayVersion => {
            output::text(&text)?;
            Ok(Exit::Done)
        }
        ErrorKind::DisplayHelpOnMissingArgumentOrSubcommand => {
            output::complain(&text);
            Ok(Exit::Usage)
        }
        _ => {
            let message = text.split("\n\n").next().unwrap_or_default();
            Err(AppError::Usage {
                message: message.trim_start_matches("error: ").to_owned(),
                next: "agents-bunker --help".to_owned(),
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs itself again with a wrong variable.
    /// VERIFIES program:help-on-every-command
    #[test]
    fn a_wrong_variable_stops_only_a_command_that_reads_it() {
        const AGAIN: &str = "AGAIN";
        if std::env::var_os(AGAIN).is_some() {
            for (line, code) in [
                ("--help", 0),
                ("--version", 0),
                ("run -h", 0),
                ("config options", 0),
                ("config list", 78),
                ("doctor config", 78),
                ("run -- true", 78),
                ("setup --yes", 78),
                ("gateway run", 78),
            ] {
                let arguments = std::iter::once("agents-bunker").chain(line.split(' '));
                let arguments: Vec<OsString> = arguments.map(Into::into).collect();
                assert_eq!(run(&arguments).code(), code, "{line}");
            }
            return;
        }
        let name = "commands::tests::a_wrong_variable_stops_only_a_command_that_reads_it";
        let output = std::process::Command::new(std::env::current_exe().expect("the tests"))
            .args(["--exact", name])
            .env("XDG_CONFIG_HOME", "docs")
            .env(AGAIN, "1")
            .output()
            .expect("a run");
        let text = String::from_utf8_lossy(&output.stdout);
        assert!(output.status.success(), "{text}");
        assert!(text.contains("1 passed"), "{text}");
    }
}
