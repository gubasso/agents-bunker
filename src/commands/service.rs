//! The commands `service`.

use std::fmt::Write as _;

use serde::Serialize;

use crate::catalog::types::Rule;
use crate::cli::ServiceListArgs;
use crate::context::Context;
use crate::domain::key::printable;
use crate::error::{AppError, Exit};
use crate::output;
use crate::services::load::load;

#[derive(Serialize)]
struct Body<'a> {
    services: Vec<Row<'a>>,
}

#[derive(Serialize)]
struct Row<'a> {
    name: &'a str,
    template: &'a str,
    port: u16,
    url: &'a str,
    rules: &'a [Rule],
}

/// SATISFIES services:list-names-each-rule
pub fn list(context: &Context<'_>, arguments: &ServiceListArgs) -> Result<Exit, AppError> {
    let loaded = load(context).map_err(AppError::InvalidConfig)?;
    let services = loaded.config.services.iter();
    let services: Vec<Row<'_>> = services
        .filter(|(name, _)| arguments.name.as_ref().is_none_or(|wanted| wanted == *name))
        .filter_map(|(name, service)| {
            let template = service.template(name);
            let file = loaded.used.services.get(template)?;
            Some(Row {
                name,
                template,
                port: service.port.unwrap_or(file.port).into(),
                url: service.url.as_ref().or(file.url.as_ref())?.as_str(),
                rules: &file.rules,
            })
        })
        .collect();
    if let Some(name) = arguments.name.as_ref().filter(|_| services.is_empty()) {
        return Err(AppError::UnknownService(printable(name)));
    }
    if arguments.json {
        output::json(Body { services })?;
    } else {
        output::text(&plain(&services))?;
    }
    Ok(Exit::Done)
}

fn plain(services: &[Row<'_>]) -> String {
    let mut text = String::new();
    for service in services {
        let break_before = if text.is_empty() { "" } else { "\n" };
        // A write to a string never fails.
        let _ = writeln!(
            text,
            "{break_before}{}  port {}  {}  services/{}",
            printable(service.name),
            service.port,
            printable(service.url),
            printable(service.template),
        );
        for rule in service.rules {
            let request = format!("{} {}", rule.methods.join(","), rule.path);
            let _ = writeln!(
                text,
                "  {}: {}: {}",
                printable(&rule.action),
                printable(&request),
                printable(&rule.reason),
            );
        }
    }
    text
}
