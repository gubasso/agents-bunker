//! The acceptance tests: black-box tests that run the built program and check
//! its public behavior, with one module for each specification.
//!
//! `AGENTS_BUNKER_BIN` names the program under test. The default is
//! `target/debug/agents-bunker`.

// A helper of a test fails the test by a panic, as the test itself does. The
// clippy configuration allows this only inside a test function.
#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]
// A catalog file has placeholders, such as `{host}`, which are no format.
#![allow(clippy::literal_string_with_formatting_args)]
// A test shows its whole scenario in one place.
#![allow(clippy::too_many_lines)]

mod support;

mod agents;
mod answers;
mod catalog;
mod config;
mod doctor;
mod gateway;
mod jail;
mod personal_values;
mod program;
mod safeguard;
mod saves;
mod services;
mod setup;
mod shipped_files;
mod skills;
mod storage;
mod tokens;
mod tools;
mod write_set;
