//! The command `doctor`.

use std::fmt::Write as _;

use serde::Serialize;

use super::config;
use crate::cli::{Category, DoctorArgs};
use crate::context::Context;
use crate::domain::key::printable;
use crate::error::{AppError, Exit};
use crate::output;
use crate::services::diagnosis::{self, Check, ConfigReport, Report, Status};
use crate::services::project::Project;

pub fn doctor(context: &Context<'_>, arguments: &DoctorArgs) -> Result<Exit, AppError> {
    let project = &arguments.project;
    let report = match arguments.category {
        Category::Config => {
            let project = Project::find(context, project.project.as_deref(), project.general)?;
            diagnosis::config(context, &project)?
        }
        _ if project.project.is_some() || project.general => {
            return Err(AppError::Usage {
                message: "only the category `config` takes a project".to_owned(),
                next: "agents-bunker doctor config".to_owned(),
            });
        }
        Category::Jail => diagnosis::jail(context)?,
        Category::Network => diagnosis::network(context),
        Category::Agents => diagnosis::agents(context),
    };
    if arguments.json {
        output::json(Body::from(&report))?;
    } else {
        output::text(&plain(&report))?;
    }
    Ok(match report.status() {
        Status::Fail => Exit::Config,
        Status::Pass | Status::Warn => Exit::Done,
    })
}

fn plain(report: &Report) -> String {
    let mut text = String::new();
    // A write to a string never fails.
    if let Some(shown) = &report.config {
        let ConfigReport { scope, values, .. } = shown;
        let names = ["project", "repository", "service"];
        for (name, fact) in names.iter().zip(scope.facts()) {
            let fact = fact.map(printable);
            let _ = writeln!(text, "{name}: {}", fact.as_deref().unwrap_or("-"));
        }
        text.push_str(&config::plain(values, false));
        if !shown.problems.is_empty() {
            let file = printable(&shown.file.to_string_lossy());
            let _ = writeln!(text, "{file}: the values show after the correction");
        }
    }
    for check in &report.checks {
        let status = match check.status {
            Status::Pass => "pass",
            Status::Warn => "warn",
            Status::Fail => "fail",
        };
        let _ = writeln!(text, "{status}  {}: {}", check.id, check.message);
        if let Some(next) = &check.next {
            let _ = writeln!(text, "      next: {next}");
        }
    }
    for id in &report.skipped {
        let _ = writeln!(text, "skip  {id}: the configuration holds an error");
    }
    for problem in report.config.iter().flat_map(|shown| &shown.problems) {
        let _ = writeln!(text, "\n{}: {}", problem.place(), problem.message());
        let _ = writeln!(text, "  next: {}", problem.next());
    }
    if report
        .config
        .as_ref()
        .is_some_and(|shown| !shown.is_complete)
    {
        text.push_str(
            "\nCorrect these first, then run `agents-bunker doctor config` again: more checks follow.\n",
        );
    }
    text
}

#[derive(Serialize)]
struct Body<'a> {
    scope: &'static str,
    status: Status,
    skipped: &'a [&'static str],
    checks: &'a [Check],
    #[serde(flatten)]
    config: Option<ConfigBody<'a>>,
}

#[derive(Serialize)]
struct ConfigBody<'a> {
    #[serde(flatten)]
    values: config::Body<'a>,
    problems: Vec<Row<'a>>,
    problems_complete: bool,
}

#[derive(Serialize)]
struct Row<'a> {
    origin: Option<&'a str>,
    line: Option<usize>,
    message: String,
    next: String,
}

impl<'a> From<&'a Report> for Body<'a> {
    fn from(report: &'a Report) -> Self {
        Self {
            scope: if report.in_jail { "jail" } else { "host" },
            status: report.status(),
            skipped: &report.skipped,
            checks: &report.checks,
            config: report.config.as_ref().map(ConfigBody::from),
        }
    }
}

impl<'a> From<&'a ConfigReport> for ConfigBody<'a> {
    fn from(shown: &'a ConfigReport) -> Self {
        Self {
            values: config::Body::new(&shown.scope, &shown.values, false),
            problems: shown
                .problems
                .iter()
                .map(|problem| Row {
                    origin: Some(&*problem.origin).filter(|origin| !origin.is_empty()),
                    line: problem.line,
                    message: problem.message(),
                    next: problem.next(),
                })
                .collect(),
            problems_complete: shown.is_complete,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::files::fake::FakeFiles;
    use crate::adapters::git::fake::FakeGit;

    /// VERIFIES doctor:config-check-survives-a-broken-file
    /// VERIFIES jail:variables-can-name-folders
    #[test]
    fn the_report_names_a_variable_with_a_relative_path() {
        for wrong in ["XDG_STATE_HOME", "XDG_DATA_HOME", "XDG_CACHE_HOME"] {
            for (value, is_wrong) in [("WALNUT", true), ("/x", false), ("", false)] {
                let (files, git) = (FakeFiles::default(), FakeGit::default());
                let variable = |name: &str| match name {
                    "HOME" => Some("/home/user".into()),
                    _ => (name == wrong).then(|| value.into()),
                };
                let context = Context::new(&files, &git, &variable).expect("a context");
                let report = diagnosis::config(&context, &Project::General).expect("a report");
                let text = plain(&report);
                assert_eq!(report.status() == Status::Fail, is_wrong, "{text}");
                assert_eq!(text.contains(wrong), is_wrong, "{text}");
                assert!(!text.contains("WALNUT"), "{text}");
                let json = serde_json::to_value(Body::from(&report)).expect("an object");
                // Each check of the file ran.
                assert_eq!(json["problems_complete"], true, "{json}");
                let problems = json["problems"].as_array().expect("a list");
                assert_eq!(problems.len(), usize::from(is_wrong), "{json}");
                assert!(problems.iter().all(|it| it["origin"].is_null()), "{json}");
            }
        }
    }

    /// VERIFIES doctor:config-check-survives-a-broken-file
    #[test]
    fn both_outputs_say_when_more_checks_follow() {
        for (config, is_complete) in [("version = 1\n", true), ("version = 1\nnope = 1\n", false)] {
            let file = "/home/user/.config/agents-bunker/config.toml";
            let (files, git) = (FakeFiles::default().with(file, config), FakeGit::default());
            let variable = |name: &str| (name == "HOME").then(|| "/home/user".into());
            let context = Context::new(&files, &git, &variable).expect("a context");
            let report = diagnosis::config(&context, &Project::General).expect("a report");
            let text = plain(&report);
            assert_eq!(text.contains("more checks follow"), !is_complete, "{text}");
            let note = format!("{file}: the values show after the correction\n");
            assert_eq!(text.contains(&note), !is_complete, "{text}");
            assert_eq!(text.contains("jail.projects"), is_complete, "{text}");
            let json = serde_json::to_value(Body::from(&report)).expect("an object");
            assert_eq!(json["problems_complete"], is_complete, "{json}");
        }
    }
}
