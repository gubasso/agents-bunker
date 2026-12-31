//! `agents-bunker` runs a coding agent in a jail, and serves the network services
//! of the user through a gateway that holds every credential.

mod adapters;
mod catalog;
mod cli;
mod commands;
mod config;
mod context;
mod domain;
mod error;
mod gateway;
mod output;
mod services;

use std::process::ExitCode;

fn main() -> ExitCode {
    let arguments: Vec<_> = std::env::args_os().collect();
    ExitCode::from(commands::run(&arguments).code())
}
