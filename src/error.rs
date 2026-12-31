//! The errors that end a command. Each one has its kind and its exit code from
//! the interface contract, and names the next step.

use std::fmt::Write as _;
use std::io;
use std::path::{Path, PathBuf};

use crate::domain::key::printable;
use crate::domain::problem::{Mistakes, Problem};

/// The exit codes of the program.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Exit {
    Done,
    Usage,
    Unavailable,
    Jail,
    /// The program refuses the command here.
    Refused,
    Output,
    Config,
    /// The status of the command of `run`.
    Command(u8),
}

impl Exit {
    pub const fn code(self) -> u8 {
        match self {
            Self::Done => 0,
            Self::Usage => 64,
            Self::Unavailable => 69,
            Self::Jail => 70,
            Self::Refused => 77,
            Self::Output => 74,
            Self::Config => 78,
            Self::Command(code) => code,
        }
    }
}

/// An error that ends a command.
#[derive(Debug, thiserror::Error)]
pub enum AppError {
    #[error("{message}")]
    Usage { message: String, next: String },
    #[error("no catalog entry has the name {0}")]
    UnknownEntry(String),
    #[error("no enabled service has the name {0}")]
    UnknownService(String),
    #[error("the host has no program `{0}`")]
    NoProgram(&'static str),
    #[error("the configuration holds an error:{}", lines_of(.0))]
    InvalidConfig(Vec<Problem>),
    #[error("the jail cannot start: {message}")]
    Jail { message: String, next: String },
    #[error("the jail does not show a program with the name {}", printable(.0))]
    NoCommand(String),
    #[error("the command {} is not executable", printable(.0))]
    NotExecutable(String),
    #[error(
        "the path {} leads through the link {}, which a command in the jail can change",
        shown(.path),
        shown(.link)
    )]
    ChangeableLink { path: PathBuf, link: PathBuf },
    #[error(
        "the {0} {path} does not exist, and a command in the jail can create it",
        path = shown(.1)
    )]
    Creatable(&'static str, PathBuf),
    #[error("{message}")]
    Refused { message: String, next: String },
    #[error("the variable of the path {} holds a relative path or a `..`", printable(.0))]
    WrongVariable(String),
    #[error("{message}, and this command runs in the jail")]
    NotInTheJail {
        message: &'static str,
        next: &'static str,
    },
    #[error("the gateway cannot run: {message}")]
    Gateway { message: String, next: String },
    #[error("{path} cannot be created: {1}", path = shown(.0))]
    NotCreated(PathBuf, io::Error),
    #[error("the output cannot be written: {0}")]
    Output(#[from] io::Error),
}

fn shown(path: &Path) -> String {
    printable(&path.to_string_lossy())
}

fn lines_of(problems: &[Problem]) -> String {
    problems.iter().fold(String::new(), |mut lines, problem| {
        // A write to a string never fails.
        let _ = write!(lines, "\n  {}: {}", problem.place(), problem.message());
        lines
    })
}

impl From<Mistakes> for AppError {
    fn from(mistakes: Mistakes) -> Self {
        Self::InvalidConfig(mistakes.problems)
    }
}

impl AppError {
    /// The name of the error for a program.
    pub const fn kind(&self) -> &'static str {
        match self {
            Self::Usage { .. } => "usage",
            Self::UnknownEntry(_) => "unknown-entry",
            Self::UnknownService(_) => "unknown-service",
            Self::NoProgram(_) => "missing-program",
            Self::Jail { .. } | Self::NoCommand(_) | Self::NotExecutable(_) => "jail-failed",
            Self::InvalidConfig(_)
            | Self::ChangeableLink { .. }
            | Self::Creatable(..)
            | Self::Refused { .. }
            | Self::WrongVariable(_) => "invalid-config",
            Self::NotInTheJail { .. } => "refused-in-jail",
            Self::Gateway { .. } => "gateway-down",
            Self::NotCreated(..) => "write-failed",
            Self::Output(_) => "output-failed",
        }
    }

    pub const fn exit(&self) -> Exit {
        match self {
            Self::Usage { .. } | Self::UnknownEntry(_) | Self::UnknownService(_) => Exit::Usage,
            Self::InvalidConfig(_)
            | Self::ChangeableLink { .. }
            | Self::Creatable(..)
            | Self::Refused { .. }
            | Self::WrongVariable(_) => Exit::Config,
            Self::Jail { .. } => Exit::Jail,
            Self::NotExecutable(_) => Exit::Command(126),
            Self::NoCommand(_) => Exit::Command(127),
            Self::NotInTheJail { .. } => Exit::Refused,
            Self::NoProgram(_) | Self::NotCreated(..) | Self::Gateway { .. } => Exit::Unavailable,
            Self::Output(_) => Exit::Output,
        }
    }

    /// The next step of the user.
    pub fn next(&self) -> &str {
        match self {
            Self::Usage { next, .. }
            | Self::Jail { next, .. }
            | Self::Refused { next, .. }
            | Self::Gateway { next, .. } => next,
            Self::UnknownEntry(_) => "agents-bunker catalog list",
            Self::UnknownService(_) => "agents-bunker service list",
            Self::NoProgram(_) => "install the program, and put it on the PATH",
            Self::InvalidConfig(_) => "agents-bunker doctor config",
            Self::NoCommand(_) => {
                "correct the name, or show the folder of the program with `jail.show`"
            }
            Self::NotExecutable(_) => "make the file executable",
            Self::ChangeableLink { .. } => {
                "find out who made the link, and put a folder or a file in its place"
            }
            Self::Creatable(..) => {
                "create it empty on the host, or start a session that cannot write its folder"
            }
            Self::WrongVariable(_) => "set the variable to an absolute path with no `..`",
            Self::NotInTheJail { next, .. } => next,
            Self::NotCreated(..) => {
                "make sure that you can write in its folder, and run the command again"
            }
            Self::Output(_) => {
                "make sure that the output can be written, and run the command again"
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// VERIFIES program:json-errors-are-objects
    /// VERIFIES program:exit-codes-are-fixed
    #[test]
    fn a_missing_program_has_a_kind_of_its_own() {
        let error = AppError::NoProgram("git");
        assert_eq!((error.kind(), error.exit().code()), ("missing-program", 69));
    }
}
