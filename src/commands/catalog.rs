//! The commands `catalog`.

use clap::ValueEnum as _;
use serde::Serialize;

use crate::catalog::entries::{Catalog, Kind};
use crate::cli::{ListArgs, ViewArgs};
use crate::context::Context;
use crate::domain::key::printable;
use crate::error::{AppError, Exit};
use crate::output;
use crate::services::load::{catalog, load};

pub fn list(context: &Context<'_>, arguments: &ListArgs) -> Result<Exit, AppError> {
    #[derive(Serialize)]
    struct Body<'a> {
        entries: Vec<Row<'a>>,
    }
    #[derive(Serialize)]
    struct Row<'a> {
        kind: Kind,
        name: &'a str,
        origin: &'static str,
        path: Option<&'a str>,
        in_use: bool,
        #[serde(skip)]
        description: String,
    }

    let loaded = load(context).map_err(AppError::InvalidConfig)?;
    let entries: Vec<Row<'_>> = loaded
        .catalog
        .iter()
        .filter(|(kind, ..)| arguments.kind.is_none_or(|wanted| wanted == *kind))
        .map(|(kind, name, entry)| Row {
            kind,
            name,
            origin: if entry.of_user { "user" } else { "shipped" },
            path: entry.of_user.then(|| entry.origin()),
            in_use: loaded.used.holds(kind, name),
            description: entry
                .document
                .as_ref()
                .ok()
                .and_then(|document| document.text_of("description"))
                .map_or_else(|| "-".to_owned(), printable),
        })
        .collect();
    if arguments.json {
        output::json(Body { entries })?;
        return Ok(Exit::Done);
    }
    let width = |text: fn(&Row<'_>) -> usize| entries.iter().map(text).max().unwrap_or_default();
    let names = width(|row| printable(row.name).chars().count());
    let lines = entries.iter().map(|row| {
        format!(
            "{:8}  {:names$}  {:7}  {:6}  {}\n",
            row.kind.name(),
            printable(row.name),
            row.origin,
            if row.in_use { "in use" } else { "-" },
            row.description,
        )
    });
    output::text(&lines.collect::<String>())?;
    Ok(Exit::Done)
}

pub fn view(context: &Context<'_>, arguments: &ViewArgs) -> Result<Exit, AppError> {
    let unknown = || AppError::UnknownEntry(printable(&arguments.entry));
    let (kind, name) = arguments.entry.split_once('/').ok_or_else(unknown)?;
    let kind = Kind::from_str(kind, false).map_err(|_| unknown())?;
    let invalid = |why| AppError::InvalidConfig(vec![why]);
    let shipped = || Catalog::for_a_copy(kind, name).ok_or_else(unknown);
    let text = if arguments.shipped {
        shipped()?
    } else {
        let catalog = catalog(context).map_err(invalid)?;
        match catalog.get(kind, name).filter(|entry| entry.of_user) {
            Some(entry) => {
                let document = entry.document.as_ref();
                document.map_err(|why| invalid(why.clone()))?.text.clone()
            }
            None => shipped()?,
        }
    };
    output::text(&text)?;
    Ok(Exit::Done)
}
