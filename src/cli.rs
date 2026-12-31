//! The arguments of each command.

use std::ffi::OsString;

use clap::{Args, Parser, Subcommand, ValueEnum};

use crate::catalog::entries::Kind;

/// Runs a coding agent in a jail, and serves its network services
#[derive(Debug, Parser)]
#[command(name = "agents-bunker", version)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Start a command in the jail
    Run(RunArgs),
    /// Show the settings and the format of the configuration
    #[command(subcommand)]
    Config(ConfigCommand),
    /// Show the service, tool, and agent files
    #[command(subcommand)]
    Catalog(CatalogCommand),
    /// Show the enabled services
    #[command(subcommand)]
    Service(ServiceCommand),
    /// Run the gateway, which serves the network services
    #[command(subcommand)]
    Gateway(GatewayCommand),
    /// Create each missing writable path of the jail
    Setup(SetupArgs),
    /// Find what is wrong, and name the next step
    Doctor(DoctorArgs),
}

#[derive(Debug, Args)]
pub struct RunArgs {
    /// The agent file to use [default: the one that names the command]
    #[arg(long, value_name = "NAME")]
    pub profile: Option<String>,
    /// The command and its arguments
    #[arg(required = true, trailing_var_arg = true, value_name = "COMMAND")]
    pub command: Vec<OsString>,
}

#[derive(Debug, Subcommand)]
pub enum ConfigCommand {
    /// Print each value in use with its level and the place that sets it
    List(ConfigListArgs),
    /// Print the value in use of one key
    Get(ConfigGetArgs),
    /// Print each available setting with its type, values, default, and meaning
    Options(OptionsArgs),
    /// Print the configuration in the current format, and change no file
    Migrate,
}

/// The project whose values count.
#[derive(Debug, Args)]
pub struct ProjectArgs {
    /// A folder, which starts with `/`, `~`, or `.`, or a repository such as `acme/foo` [default: the current folder]
    #[arg(long)]
    pub project: Option<String>,
    /// Count the values of no project
    #[arg(long, conflicts_with = "project")]
    pub general: bool,
}

#[derive(Debug, Args)]
pub struct ConfigListArgs {
    /// One or more whole parts of a key, such as `jail`
    pub prefix: Option<String>,
    #[command(flatten)]
    pub project: ProjectArgs,
    /// Print one JSON object
    #[arg(long)]
    pub json: bool,
}

#[derive(Debug, Args)]
pub struct ConfigGetArgs {
    /// The key, such as `services.github.allow.push`
    pub key: String,
    /// Print each place that sets the key, and not only the one in use
    #[arg(long)]
    pub all_levels: bool,
    #[command(flatten)]
    pub project: ProjectArgs,
    /// Print one JSON object
    #[arg(long)]
    pub json: bool,
}

#[derive(Debug, Args)]
pub struct OptionsArgs {
    /// One or more whole parts of a key, such as `jail`
    pub prefix: Option<String>,
    /// Print one JSON object
    #[arg(long)]
    pub json: bool,
}

#[derive(Debug, Subcommand)]
pub enum CatalogCommand {
    /// Print each entry with its origin, and whether the configuration uses it
    List(ListArgs),
    /// Print the file of an entry
    View(ViewArgs),
}

#[derive(Debug, Args)]
pub struct ListArgs {
    /// Print only the entries of this kind
    pub kind: Option<Kind>,
    /// Print one JSON object
    #[arg(long)]
    pub json: bool,
}

#[derive(Debug, Args)]
pub struct ViewArgs {
    /// The entry, such as `services/github`
    #[arg(value_name = "KIND/NAME")]
    pub entry: String,
    /// Print the shipped file, also where a file of the user replaces it
    #[arg(long)]
    pub shipped: bool,
}

#[derive(Debug, Subcommand)]
pub enum ServiceCommand {
    /// Print each enabled service with its port, its addresses, and its rules
    List(ServiceListArgs),
}

#[derive(Debug, Args)]
pub struct ServiceListArgs {
    /// Print only the service with this name
    pub name: Option<String>,
    /// Print one JSON object
    #[arg(long)]
    pub json: bool,
}

#[derive(Debug, Subcommand)]
pub enum GatewayCommand {
    /// Run the gateway here until Ctrl+C or another stop signal
    Run,
}

#[derive(Debug, Args)]
pub struct SetupArgs {
    /// Make the changes with no question
    #[arg(long, required = true)]
    pub yes: bool,
}

#[derive(Debug, Args)]
pub struct DoctorArgs {
    /// The configuration with the files of the catalog, the lines of `jail.show` and `jail.write`, the gateway, or the login files that a session can read
    pub category: Category,
    #[command(flatten)]
    pub project: ProjectArgs,
    /// Print one JSON object
    #[arg(long)]
    pub json: bool,
}

/// A category of checks.
#[derive(Clone, Copy, Debug, ValueEnum)]
pub enum Category {
    Config,
    Jail,
    Network,
    Agents,
}

impl Command {
    /// Tells whether a program reads the output.
    pub const fn is_json(&self) -> bool {
        match self {
            Self::Config(
                ConfigCommand::List(ConfigListArgs { json, .. })
                | ConfigCommand::Get(ConfigGetArgs { json, .. })
                | ConfigCommand::Options(OptionsArgs { json, .. }),
            )
            | Self::Service(ServiceCommand::List(ServiceListArgs { json, .. }))
            | Self::Catalog(CatalogCommand::List(ListArgs { json, .. }))
            | Self::Doctor(DoctorArgs { json, .. }) => *json,
            Self::Run(_)
            | Self::Gateway(_)
            | Self::Setup(_)
            | Self::Config(ConfigCommand::Migrate)
            | Self::Catalog(CatalogCommand::View(_)) => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use clap::error::ErrorKind;

    use super::*;

    /// VERIFIES program:help-on-every-command
    #[test]
    fn each_form_of_the_help_prints_the_same() {
        let help = |line: &str| {
            let arguments = std::iter::once("agents-bunker").chain(line.split(' '));
            let shown = Cli::try_parse_from(arguments).expect_err("a help");
            assert_eq!(shown.kind(), ErrorKind::DisplayHelp, "{line}");
            shown.to_string()
        };
        for (long, other) in [
            ("--help", "-h"),
            ("--help", "help"),
            ("run --help", "run -h"),
            ("config get --help", "config get -h"),
            ("service list --help", "service list -h"),
            ("gateway run --help", "gateway run -h"),
            ("doctor --help", "doctor -h"),
        ] {
            assert_eq!(help(long), help(other), "{other}");
        }
    }

    /// VERIFIES program:exit-codes-are-fixed
    #[test]
    fn a_flag_of_run_stands_before_the_command() {
        for (line, expected) in [
            ("run a --help", Some("a --help")),
            ("run -- a b", Some("a b")),
            (
                "run a -- --help --profile x",
                Some("a -- --help --profile x"),
            ),
            ("run -- a -- b", Some("a -- b")),
            ("run -- --a", Some("--a")),
            ("run --profile x a --profile y", Some("a --profile y")),
            ("run --profile x -- a", Some("a")),
            ("run --profile x", None),
            ("run --nope a", None),
            ("run", None),
            ("run --", None),
        ] {
            let parsed =
                Cli::try_parse_from(std::iter::once("agents-bunker").chain(line.split(' ')));
            let command = parsed.ok().map(|cli| match cli.command {
                Command::Run(run) => run.command.join(&OsString::from(" ")),
                other => panic!("{other:?}"),
            });
            assert_eq!(command, expected.map(OsString::from), "{line}");
        }
    }
}
