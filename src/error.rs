//! The errors that end a command. Each one has its kind and its exit code from
//! the interface contract, and names the next step.

use std::fmt::Write as _;
use std::io;

use crate::domain::problem::Problem;

/// The exit codes of the program.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Exit {
    Done = 0,
    Usage = 64,
    Unavailable = 69,
    Config = 78,
}

/// An error that ends a command.
#[derive(Debug, thiserror::Error)]
pub enum AppError {
    #[error("{message}")]
    Usage { message: String, next: String },
    #[error("no catalog entry has the name {0}")]
    UnknownEntry(String),
    #[error("the configuration holds an error:{}", lines_of(.0))]
    InvalidConfig(Vec<Problem>),
    #[error("the output cannot be written: {0}")]
    Output(#[from] io::Error),
}

fn lines_of(problems: &[Problem]) -> String {
    problems.iter().fold(String::new(), |mut lines, problem| {
        // A write to a string never fails.
        let _ = write!(lines, "\n  {}: {}", problem.place(), problem.message());
        lines
    })
}

impl AppError {
    /// The name of the error for a program.
    pub const fn kind(&self) -> &'static str {
        match self {
            Self::Usage { .. } => "usage",
            Self::UnknownEntry(_) => "unknown-entry",
            Self::InvalidConfig(_) => "invalid-config",
            Self::Output(_) => "output-failed",
        }
    }

    pub const fn exit(&self) -> Exit {
        match self {
            Self::Usage { .. } | Self::UnknownEntry(_) => Exit::Usage,
            Self::InvalidConfig(_) => Exit::Config,
            Self::Output(_) => Exit::Unavailable,
        }
    }

    /// The next step of the user.
    pub fn next(&self) -> &str {
        match self {
            Self::Usage { next, .. } => next,
            Self::UnknownEntry(_) => "agents-bunker catalog list",
            Self::InvalidConfig(_) => "agents-bunker doctor config",
            Self::Output(_) => {
                "make sure that the output can be written, and run the command again"
            }
        }
    }
}
