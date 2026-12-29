//! The arguments of each command.

use clap::{Args, Parser, Subcommand, ValueEnum};

use crate::catalog::entries::Kind;

/// Runs a coding agent in a jail, and serves its network services
#[derive(Debug, Parser)]
#[command(name = "agents-bunker", version, disable_help_subcommand = true)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Show the settings and the format of the configuration
    #[command(subcommand)]
    Config(ConfigCommand),
    /// Show the service, tool, and agent files
    #[command(subcommand)]
    Catalog(CatalogCommand),
    /// Show the enabled services
    #[command(subcommand)]
    Service(ServiceCommand),
    /// Find what is wrong, and name the next step
    Doctor(DoctorArgs),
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
    /// Print each enabled service with its port, its address, and its rules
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

#[derive(Debug, Args)]
pub struct DoctorArgs {
    /// The checks to run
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
            Self::Config(ConfigCommand::Migrate) | Self::Catalog(CatalogCommand::View(_)) => false,
        }
    }
}
