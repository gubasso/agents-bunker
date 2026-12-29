//! The checks of the diagnosis.

use serde::Serialize;

use super::load::load;
use super::project::Project;
use crate::catalog::check::InUse;
use crate::catalog::entries::Kind;
use crate::config::types::Config;
use crate::config::values::{Entry, Place, Scope, Values};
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
    /// A fact, which always passes.
    Note,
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
    pub scope: Scope,
    /// The values in use, or none while the configuration holds an error.
    pub values: Values,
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
const PERMISSIONS_OPENED: &str = "permissions-opened";
const SHIPPED_FILE_CHANGED: &str = "shipped-file-changed";

/// Checks the configuration and the files of the catalog.
/// SATISFIES doctor:config-shows-the-context
pub fn config(context: &Context<'_>, project: &Project) -> Report {
    match load(context) {
        Ok(loaded) => {
            let scope = project.scope(context, &loaded.config, &loaded.used);
            let values = loaded.values(&scope);
            Report {
                checks: vec![
                    config_valid(&[]),
                    permissions_opened(&values),
                    shipped_file_changed(&loaded.catalog.changed()),
                ],
                scope,
                values,
                skipped: Vec::new(),
                problems: Vec::new(),
            }
        }
        Err(problems) => Report {
            // No service is known, so only the project itself has a name.
            scope: project.scope(context, &Config::default(), &InUse::default()),
            values: Values::default(),
            checks: vec![config_valid(&problems)],
            skipped: vec![PERMISSIONS_OPENED, SHIPPED_FILE_CHANGED],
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

/// Names each permission that is more open than its default.
fn permissions_opened(values: &Values) -> Check {
    let opened = values.settings.iter().filter(|entry| entry.is_opened());
    let names: Vec<String> = opened.map(name_and_place).collect();
    let message = if names.is_empty() {
        "no permission is more open than its default".to_owned()
    } else {
        format!("more open than the default: {}", names.join(", "))
    };
    Check {
        id: PERMISSIONS_OPENED,
        category: CATEGORY,
        weight: Weight::Note,
        status: Status::Pass,
        message,
        next: None,
    }
}

fn name_and_place(entry: &Entry) -> String {
    let place = entry.places.first().and_then(Place::text);
    let place = place.map(|place| format!(" ({place})"));
    format!("{}{}", entry.key, place.unwrap_or_default())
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::files::fake::FakeFiles;
    use crate::adapters::git::fake::FakeGit;

    /// VERIFIES doctor:config-shows-the-context
    #[test]
    fn the_check_names_each_opened_permission_with_its_place() {
        let github = "version = 1\n[services.github]\nallow.push = true\nallow.merge = true\n[services.github.projects.\"acme/foo\"]\nallow.tags = true\n";
        let place = "/home/user/.config/agents-bunker/config.toml";
        for (config, name, expected, skipped) in [
            (
                "version = 1\n",
                None,
                Some("no permission is more open than its default".to_owned()),
                0,
            ),
            (
                github,
                None,
                Some(format!(
                    "more open than the default: services.github.allow.push ({place}:3)"
                )),
                0,
            ),
            (
                github,
                Some("acme/foo"),
                Some(format!(
                    "more open than the default: services.github.allow.push ({place}:3), services.github.allow.tags ({place}:6)"
                )),
                0,
            ),
            // While the configuration holds an error, no value is in use.
            ("version = 1\nnope = 1\n", None, None, 2),
        ] {
            let (files, git) = (FakeFiles::default().with(place, config), FakeGit::default());
            let variable = |name: &str| (name == "HOME").then(|| "/home/user".into());
            let context = Context::new(&files, &git, &variable).expect("a context");
            let project = Project::find(&context, name, name.is_none()).expect("a project");
            let report = super::config(&context, &project);
            let check = report
                .checks
                .iter()
                .find(|check| check.id == PERMISSIONS_OPENED);
            assert_eq!(check.map(|check| check.message.clone()), expected);
            assert_eq!(report.skipped.len(), skipped);
            assert_eq!(report.values.settings.is_empty(), skipped > 0);
        }
    }
}
