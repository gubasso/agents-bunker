//! The checks of the diagnosis.

use serde::Serialize;

use super::load::load;
use crate::catalog::entries::Kind;
use crate::context::Context;
use crate::domain::key::printable;
use crate::domain::problem::Problem;

/// The result of a check, from the best to the worst.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Pass,
    Warn,
    Fail,
}

/// What a check that does not pass means.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Weight {
    /// Something does not work, or is not protected.
    Hard,
    /// A warning.
    Soft,
}

/// The result of one check.
#[derive(Debug, Serialize)]
pub struct Check {
    pub id: &'static str,
    pub category: &'static str,
    #[serde(rename = "kind")]
    pub weight: Weight,
    pub status: Status,
    pub message: String,
    #[serde(rename = "remediation")]
    pub next: Option<String>,
}

/// The results of the checks of the configuration.
#[derive(Debug)]
pub struct Report {
    pub checks: Vec<Check>,
    /// Each check that did not run, because the configuration holds an error.
    pub skipped: Vec<&'static str>,
    pub problems: Vec<Problem>,
}

impl Report {
    /// The worst result of a check.
    pub fn status(&self) -> Status {
        let results = self.checks.iter().map(|check| check.status);
        results.max().unwrap_or(Status::Pass)
    }
}

const CATEGORY: &str = "config";
const SHIPPED_FILE_CHANGED: &str = "shipped-file-changed";

/// Checks the configuration and the files of the catalog.
pub fn config(context: &Context<'_>) -> Report {
    match load(context) {
        Ok(loaded) => Report {
            checks: vec![
                config_valid(&[]),
                shipped_file_changed(&loaded.catalog.changed()),
            ],
            skipped: Vec::new(),
            problems: Vec::new(),
        },
        Err(problems) => Report {
            checks: vec![config_valid(&problems)],
            skipped: vec![SHIPPED_FILE_CHANGED],
            problems,
        },
    }
}

fn config_valid(problems: &[Problem]) -> Check {
    let (status, message, next) = match problems.len() {
        0 => (Status::Pass, "the configuration is valid".to_owned(), None),
        count => (
            Status::Fail,
            format!("the configuration is not valid, errors: {count}"),
            Some("correct each error, and run `agents-bunker doctor config` again".to_owned()),
        ),
    };
    Check {
        id: "config-valid",
        category: CATEGORY,
        weight: Weight::Hard,
        status,
        message,
        next,
    }
}

fn shipped_file_changed(changed: &[(Kind, &str)]) -> Check {
    let names: Vec<String> = changed
        .iter()
        .map(|(kind, name)| format!("{}/{}", kind.name(), printable(name)))
        .collect();
    let (status, message, next) = match &names[..] {
        [] => (
            Status::Pass,
            "each copy comes from the current shipped file".to_owned(),
            None,
        ),
        [first, ..] => (
            Status::Warn,
            format!(
                "the shipped file changed since the copy: {}",
                names.join(", ")
            ),
            Some(format!(
                "compare your copy with `agents-bunker catalog view {first} --shipped`, and then take its `shipped_checksum`"
            )),
        ),
    };
    Check {
        id: SHIPPED_FILE_CHANGED,
        category: CATEGORY,
        weight: Weight::Soft,
        status,
        message,
        next,
    }
}
