//! The checks of the diagnosis.

use std::path::PathBuf;

use serde::Serialize;

use super::load::load;
use super::project::{Project, linked_tables};
use crate::catalog::check::InUse;
use crate::catalog::entries::Kind;
use crate::config::types::Config;
use crate::config::values::{Entry, Place, Scope, Values};
use crate::context::Context;
use crate::domain::key::{Key, printable};
use crate::domain::problem::{Fault, Mistakes, Problem};
use crate::error::AppError;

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
    /// The command runs in the jail.
    pub in_jail: bool,
    pub scope: Scope,
    /// The values in use, or none while the configuration holds an error.
    pub values: Values,
    pub checks: Vec<Check>,
    /// Each check that did not run, because the configuration holds an error.
    pub skipped: Vec<&'static str>,
    pub problems: Vec<Problem>,
    /// The configuration file.
    pub file: PathBuf,
    /// No check of the configuration was left out.
    pub is_complete: bool,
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
/// Runs on the host only.
const PROJECT_TABLES: &str = "project-tables";

/// Checks the configuration and the files of the catalog.
/// SATISFIES doctor:config-shows-the-context
/// SATISFIES doctor:config-check-survives-a-broken-file
pub fn config(context: &Context<'_>, project: &Project) -> Result<Report, AppError> {
    let mut loaded = load(context);
    for name in context.wrong_folders() {
        let mut mistakes = loaded.err().unwrap_or(Mistakes {
            problems: Vec::new(),
            is_complete: true,
        });
        mistakes.problems.push(Problem {
            origin: String::new(),
            line: None,
            key: Key(vec![name.to_owned()]),
            fault: Fault::Relative,
        });
        loaded = Err(mistakes);
    }
    let mut report = match loaded {
        Ok(loaded) => {
            let scope = project.scope(context, &loaded.config, &loaded.used)?;
            let values = loaded.values(&scope);
            Report {
                in_jail: context.is_in_jail(),
                checks: vec![
                    config_valid(&[]),
                    permissions_opened(&values),
                    shipped_file_changed(&loaded.catalog.changed()),
                    project_tables(&linked_tables(context, &loaded.config)),
                ],
                scope,
                values,
                skipped: Vec::new(),
                problems: Vec::new(),
                file: context.file.clone(),
                is_complete: true,
            }
        }
        Err(mistakes) => Report {
            in_jail: context.is_in_jail(),
            // No service is known, so only the project itself has a name.
            scope: project.scope(context, &Config::default(), &InUse::default())?,
            values: Values::default(),
            checks: vec![config_valid(&mistakes.problems)],
            skipped: vec![PERMISSIONS_OPENED, SHIPPED_FILE_CHANGED, PROJECT_TABLES],
            problems: mistakes.problems,
            file: context.file.clone(),
            is_complete: mistakes.is_complete,
        },
    };
    if report.in_jail {
        report.checks.retain(|check| check.id != PROJECT_TABLES);
        report.skipped.retain(|id| *id != PROJECT_TABLES);
    }
    Ok(report)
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
    let first = names.first().map_or("", String::as_str);
    let next = format!(
        "compare your copy with `agents-bunker catalog view {first} --shipped`, and then take its `shipped_checksum`"
    );
    let texts = [
        "each copy comes from the current shipped file",
        "the shipped file changed since the copy",
    ];
    soft(SHIPPED_FILE_CHANGED, texts, &names, next)
}

/// Names each project table that does not count because of a link in its name.
/// SATISFIES jail:links-stay-links
fn project_tables(names: &[String]) -> Check {
    let texts = ["no link stops a table", "a link stops these tables"];
    let next = "write the real path of the project in place of the name, for example the output of `realpath .` in its main checkout, and make sure that it is the right project";
    soft(PROJECT_TABLES, texts, names, next.to_owned())
}

/// A check that warns where it found something. The texts are the one of a pass
/// and the one before the names.
fn soft(id: &'static str, [good, bad]: [&str; 2], names: &[String], next: String) -> Check {
    let is_good = names.is_empty();
    Check {
        id,
        category: CATEGORY,
        weight: Weight::Soft,
        status: if is_good { Status::Pass } else { Status::Warn },
        message: if is_good {
            good.to_owned()
        } else {
            format!("{bad}: {}", names.join(", "))
        },
        next: (!is_good).then_some(next),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::files::HostFiles;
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
            ("version = 1\nnope = 1\n", None, None, 3),
        ] {
            let (files, git) = (FakeFiles::default().with(place, config), FakeGit::default());
            let variable = |name: &str| (name == "HOME").then(|| "/home/user".into());
            let context = Context::new(&files, &git, &variable).expect("a context");
            let project = Project::find(&context, name, name.is_none()).expect("a project");
            let report = super::config(&context, &project).expect("a report");
            let check = report
                .checks
                .iter()
                .find(|check| check.id == PERMISSIONS_OPENED);
            assert_eq!(check.map(|check| check.message.clone()), expected);
            assert_eq!(report.skipped.len(), skipped);
            assert_eq!(report.values.settings.is_empty(), skipped > 0);
        }
    }

    /// VERIFIES jail:links-stay-links
    #[test]
    fn a_table_that_a_link_closes_has_a_warning_on_the_host() {
        let table = |name: &str| format!("[projects.\"{name}\".env]\nA = \"WALNUT\"\n");
        for (names, status, texts) in [
            (&["~/Projects/foo"][..], Status::Pass, vec![]),
            (
                &["~/Projects/foo", "~/l", "~/none"],
                Status::Warn,
                vec!["\"~/l\"", "\"~/none\""],
            ),
        ] {
            let temporary = tempfile::tempdir().expect("a folder");
            let root = temporary.path().canonicalize().expect("a real folder");
            let config: String = names.iter().map(|name| table(name)).collect();
            let config = format!("version = 1\n{config}");
            let path = |name: &str| root.join(name);
            std::fs::create_dir_all(path("Projects/foo")).expect("a folder");
            std::fs::write(path("config.toml"), config).expect("a file");
            std::os::unix::fs::symlink("Projects/foo", path("l")).expect("a link");
            std::os::unix::fs::symlink("nothing", path("none")).expect("a link");
            let variable = |name: &str| match name {
                "HOME" => Some(root.clone().into()),
                "AGENTS_BUNKER_CONFIG_FILE" => Some(path("config.toml").into()),
                _ => None,
            };
            let git = FakeGit::default();
            let context = Context::new(&HostFiles, &git, &variable).expect("a context");
            let mut report = super::config(&context, &Project::General).expect("a report");
            report.checks.retain(|check| check.id == PROJECT_TABLES);
            let check = report.checks.pop().expect("the check");
            assert_eq!(check.status, status);
            assert_eq!(check.next.is_some(), status == Status::Warn);
            let message = check.message;
            assert!(texts.iter().all(|text| message.contains(text)), "{message}");
            assert!(
                !message.contains("~/Projects/foo") && !message.contains("WALNUT"),
                "{message}"
            );
        }
    }

    #[test]
    fn the_check_of_the_project_tables_is_not_in_the_jail() {
        for (jail, is_there) in [("", true), ("1", false)] {
            for more in ["", "nope = 1\n"] {
                let file = "/home/user/.config/agents-bunker/config.toml";
                let files = FakeFiles::default()
                    .with(file, format!("version = 1\n{more}"))
                    .with("/run/agents-bunker/file", "");
                let variable = |name: &str| match name {
                    "HOME" => Some("/home/user".into()),
                    "AGENTS_BUNKER_JAIL" => Some(jail.into()),
                    _ => None,
                };
                let git = FakeGit::default();
                let context = Context::new(&files, &git, &variable).expect("a context");
                let report = super::config(&context, &Project::General).expect("a report");
                let ids = report.checks.iter().map(|check| check.id);
                let mut ids = ids.chain(report.skipped);
                assert_eq!(
                    ids.any(|id| id == PROJECT_TABLES),
                    is_there,
                    "{jail} {more}"
                );
            }
        }
    }

    /// VERIFIES doctor:config-check-survives-a-broken-file
    #[test]
    fn a_run_that_leaves_out_a_check_says_so() {
        let folder = "/home/user/.config/agents-bunker";
        let ports = "[services.github]\nport = 9999\n[services.jira]\nurl = \"https://a.invalid\"\nport = 9999\n";
        for (config, tool, problems, is_complete) in [
            ("", None, 0, true),
            // Each check ran.
            (ports, None, 1, true),
            // The file does not parse.
            ("[", None, 1, false),
            // A wrong key hides the port.
            (&format!("nope = 1\n{ports}"), None, 1, false),
            ("agents = 1\n", None, 1, false),
            // The file of this name can hold more.
            ("tools = [\"none\"]\n", None, 1, false),
            ("tools = [\"mine\"]\n", Some("nope = 1\n"), 1, false),
        ] {
            let text = format!("version = 1\n{config}");
            let mut files = FakeFiles::default().with(&format!("{folder}/config.toml"), text);
            if let Some(tool) = tool {
                files = files.with(&format!("{folder}/tools/mine.toml"), tool);
            }
            let git = FakeGit::default();
            let variable = |name: &str| (name == "HOME").then(|| "/home/user".into());
            let context = Context::new(&files, &git, &variable).expect("a context");
            let project = Project::find(&context, None, true).expect("a project");
            let report = super::config(&context, &project).expect("a report");
            assert_eq!(
                report.is_complete, is_complete,
                "{config}: {:?}",
                report.problems
            );
            assert!(report.problems.len() >= problems, "{config}");
            assert_eq!(report.problems.is_empty(), problems == 0, "{config}");
        }
    }
}
