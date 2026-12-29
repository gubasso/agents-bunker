//! One handler for each command. It calls the parts below, and picks the exit
//! code.

mod catalog;
mod config;
mod doctor;

use std::ffi::OsString;

use clap::Parser as _;
use clap::error::ErrorKind;

use crate::adapters::files::HostFiles;
use crate::cli::{CatalogCommand, Cli, Command, ConfigCommand};
use crate::context::Context;
use crate::error::{AppError, Exit};
use crate::output;

/// Runs the command that the arguments name.
pub fn run(arguments: &[OsString]) -> Exit {
    let (result, as_json) = match Cli::try_parse_from(arguments) {
        Ok(cli) => (dispatch(&cli.command), cli.command.is_json()),
        // The parser did not finish, so only the argument itself tells the form.
        Err(why) => (usage(&why), arguments.iter().any(|text| text == "--json")),
    };
    result.unwrap_or_else(|error| {
        output::error(&error, as_json);
        error.exit()
    })
}

fn dispatch(command: &Command) -> Result<Exit, AppError> {
    let context = || Context::new(&HostFiles, |name| std::env::var_os(name));
    match command {
        Command::Config(ConfigCommand::Options(arguments)) => config::options(arguments),
        Command::Config(ConfigCommand::Migrate) => config::migrate(&context()?),
        Command::Catalog(CatalogCommand::List(arguments)) => catalog::list(&context()?, arguments),
        Command::Catalog(CatalogCommand::View(arguments)) => catalog::view(&context()?, arguments),
        Command::Doctor(arguments) => doctor::doctor(&context()?, arguments),
    }
}

/// Prints the help or the version, or turns a mistake of the caller into an
/// error.
fn usage(why: &clap::Error) -> Result<Exit, AppError> {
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
