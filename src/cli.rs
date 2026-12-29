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
    /// Find what is wrong, and name the next step
    Doctor(DoctorArgs),
}

#[derive(Debug, Subcommand)]
pub enum ConfigCommand {
    /// Print each available setting with its type, values, default, and meaning
    Options(OptionsArgs),
    /// Print the configuration in the current format, and change no file
    Migrate,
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

#[derive(Debug, Args)]
pub struct DoctorArgs {
    /// The checks to run
    pub category: Category,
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
            Self::Config(ConfigCommand::Options(OptionsArgs { json, .. }))
            | Self::Catalog(CatalogCommand::List(ListArgs { json, .. }))
            | Self::Doctor(DoctorArgs { json, .. }) => *json,
            Self::Config(ConfigCommand::Migrate) | Self::Catalog(CatalogCommand::View(_)) => false,
        }
    }
}
