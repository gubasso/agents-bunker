//! The command `doctor`.

use std::fmt::Write as _;

use serde::Serialize;

use crate::cli::DoctorArgs;
use crate::context::Context;
use crate::error::{AppError, Exit};
use crate::output;
use crate::services::diagnosis::{Check, Report, Status, config};

pub fn doctor(context: &Context<'_>, arguments: &DoctorArgs) -> Result<Exit, AppError> {
    let report = config(context);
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
    for problem in &report.problems {
        let _ = writeln!(text, "\n{}: {}", problem.place(), problem.message());
        let _ = writeln!(text, "  next: {}", problem.next());
    }
    text
}

#[derive(Serialize)]
struct Body<'a> {
    scope: &'static str,
    status: Status,
    skipped: &'a [&'static str],
    checks: &'a [Check],
    problems: Vec<Row<'a>>,
}

#[derive(Serialize)]
struct Row<'a> {
    origin: &'a str,
    line: Option<usize>,
    message: String,
    next: String,
}

impl<'a> From<&'a Report> for Body<'a> {
    fn from(report: &'a Report) -> Self {
        let problems = report.problems.iter();
        Self {
            scope: "host",
            status: report.status(),
            skipped: &report.skipped,
            checks: &report.checks,
            problems: problems
                .map(|problem| Row {
                    origin: &problem.origin,
                    line: problem.line,
                    message: problem.message(),
                    next: problem.next(),
                })
                .collect(),
        }
    }
}
