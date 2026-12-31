//! The values in use for one context, each with the places that set it.

use std::collections::{BTreeMap, BTreeSet};

use toml::{Table, Value};

use super::types::{Config, Format, Processes, Service};
use crate::catalog::check::InUse;
use crate::catalog::entries::{Catalog, Kind};
use crate::catalog::types::ServiceFile;
use crate::domain::document::Document;
use crate::domain::key::{Key, printable};
use crate::domain::level::{Given, Giver, Level, levels, variables};
use crate::domain::problem::Origin;
use crate::domain::project::{address_start, path_of, without_end};
use crate::domain::schema::{Node, Schema};

/// The first parts of the key of each variable of a session.
pub const SESSION: [&str; 2] = ["session", "env"];

/// The project whose values count.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Scope {
    /// No project.
    #[default]
    General,
    /// A repository by its name, which counts in each service.
    Name(String),
    Folder(Folder),
}

/// The folder of a project, which counts only in the service that has the
/// address of its `origin`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Folder {
    /// The absolute path of the main checkout.
    pub path: String,
    /// The path of the address of `origin`.
    pub repository: Option<String>,
    /// The enabled service with this address, and the name of the project there.
    pub service: Option<(String, String)>,
    /// The names of the tables `projects."<folder>"` for this folder.
    pub tables: Vec<String>,
}

impl Folder {
    /// Takes the facts of the repository of a folder.
    pub fn new(
        path: String,
        tables: Vec<String>,
        origin: Option<&str>,
        config: &Config,
        used: &InUse,
    ) -> Self {
        let service = origin.and_then(|origin| service_of(origin, config, used));
        Self {
            path,
            repository: origin.and_then(path_of).map(str::to_owned),
            service,
            tables,
        }
    }
}

/// The enabled service that git sends an address to, and the name of the project
/// there. Git takes the longest start that fits.
fn service_of(origin: &str, config: &Config, used: &InUse) -> Option<(String, String)> {
    let mut found: Option<(usize, &str)> = None;
    for (name, service) in &config.services {
        let Some(file) = used.services.get(service.template(name)) else {
            continue;
        };
        let Some(url) = service.url.as_ref().or(file.url.as_ref()) else {
            continue;
        };
        for form in &file.git.addresses {
            let start = address_start(form, url.as_str());
            if origin.starts_with(&start) && found.is_none_or(|(longest, _)| start.len() > longest)
            {
                found = Some((start.len(), name));
            }
        }
    }
    let (start, name) = found?;
    let project = without_end(origin.get(start..)?);
    Some((name.to_owned(), project.to_owned()))
}

impl Scope {
    /// The name of the project in a service.
    fn name_in(&self, service: &str) -> Option<&str> {
        match self {
            Self::General => None,
            Self::Name(name) => Some(name),
            Self::Folder(folder) => {
                let (of_origin, name) = folder.service.as_ref()?;
                (of_origin == service).then_some(name)
            }
        }
    }

    /// The project, the repository, and the service, as an output names them.
    pub fn facts(&self) -> [Option<&str>; 3] {
        match self {
            Self::General => [None; 3],
            Self::Name(name) => [None, Some(name), None],
            Self::Folder(folder) => {
                let service = folder.service.as_ref();
                [
                    Some(&folder.path),
                    folder.repository.as_deref(),
                    service.map(|(service, _)| service.as_str()),
                ]
            }
        }
    }

    fn tables(&self) -> &[String] {
        match self {
            Self::Folder(folder) => &folder.tables,
            Self::General | Self::Name(_) => &[],
        }
    }
}

/// One place that sets a value.
#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    pub level: Level,
    pub value: Value,
    /// The file, or nothing for a default of the program.
    pub origin: Option<Origin>,
    pub line: Option<usize>,
}

impl Place {
    /// The file and the line, or nothing for a default of the program.
    pub fn text(&self) -> Option<String> {
        let origin = printable(self.origin.as_ref()?);
        let line = self.line.map(|line| format!(":{line}"));
        Some(origin + &line.unwrap_or_default())
    }
}

/// One key with each place that sets it.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub key: Key,
    /// The key is an entry of a table with free names.
    is_free: bool,
    /// The highest level first. The first place is in use. A key with no value
    /// has none.
    pub places: Vec<Place>,
}

impl Entry {
    pub fn is_under(&self, prefix: &Key) -> bool {
        self.key.0.starts_with(&prefix.0)
    }

    /// Tells whether a key names this entry or the table that holds it.
    pub fn is_of(&self, key: &Key) -> bool {
        self.key == *key
            || self.is_free
                && self
                    .key
                    .0
                    .split_last()
                    .is_some_and(|(_, table)| table == key.0)
    }

    /// The permission is more open than its default.
    pub fn is_opened(&self) -> bool {
        let is = |place: Option<&Place>, allowed: bool| {
            place.is_some_and(|place| place.value == Value::Boolean(allowed))
        };
        let default = self.places.last();
        matches!(&self.key.0[..], [first, _, table, _] if first == "services" && table == "allow")
            && is(self.places.first(), true)
            && is(default.filter(|place| place.level == Level::Default), false)
    }
}

/// Each value in use, sorted by the parts of its key.
#[derive(Clone, Debug, Default)]
pub struct Values {
    pub settings: Vec<Entry>,
    /// The variables that a session gets, by the key `session.env.<NAME>`.
    pub variables: Vec<Entry>,
}

impl Values {
    /// Lists the values of a configuration with no mistake.
    /// SATISFIES config:list-shows-values-and-sources
    pub fn new(
        document: &Document,
        config: &Config,
        catalog: &Catalog,
        used: &InUse,
        scope: &Scope,
    ) -> Self {
        let mut listed = Listed {
            file: File::new(document),
            services: BTreeMap::new(),
            config,
            catalog,
            used,
            scope,
            settings: Vec::new(),
        };
        for (name, service) in &config.services {
            if let Some(document) = listed.document(Kind::Services, service.template(name)) {
                listed.services.insert(name, File::new(document));
            }
        }
        let schema = Schema::of::<Config>();
        listed.walk(schema.root(), &[], false);
        let variables = listed.variables();
        let mut settings = listed.settings;
        settings.sort_by(|one, other| one.key.cmp(&other.key));
        Self {
            settings,
            variables,
        }
    }

    /// The values that the configuration gives to a variable, the one in use first.
    pub fn of_variable(&self, name: &str) -> impl Iterator<Item = &str> {
        let entries = self.variables.iter();
        let entries = entries.filter(move |it| it.key.0.last().is_some_and(|key| key == name));
        entries.flat_map(|it| it.places.iter().filter_map(|place| place.value.as_str()))
    }

    /// The value of `jail.processes` in use.
    pub fn processes(&self) -> Processes {
        let mut settings = self.settings.iter();
        let entry = settings.find(|entry| entry.key.0 == ["jail", "processes"]);
        let place = entry.and_then(|entry| entry.places.first());
        let value = place.and_then(|place| place.value.clone().try_into().ok());
        value.unwrap_or_default()
    }
}

/// A file with its values.
struct File<'a> {
    document: &'a Document,
    values: Table,
}

impl<'a> File<'a> {
    fn new(document: &'a Document) -> Self {
        Self {
            document,
            values: toml::from_str(&document.text).unwrap_or_default(),
        }
    }

    /// The value that the file sets at a path.
    fn get(&self, path: &[&str]) -> Option<&Value> {
        self.document.line(path)?;
        let (first, rest) = path.split_first()?;
        rest.iter()
            .try_fold(self.values.get(*first)?, |value, part| value.get(part))
    }

    fn place(&self, path: &[&str], level: Level) -> Option<Place> {
        Some(Place {
            level,
            value: self.get(path)?.clone(),
            origin: Some(self.document.origin.clone()),
            line: self.document.line(path),
        })
    }
}

struct Listed<'a> {
    file: File<'a>,
    /// The service file of each service.
    services: BTreeMap<&'a str, File<'a>>,
    config: &'a Config,
    catalog: &'a Catalog,
    used: &'a InUse,
    scope: &'a Scope,
    settings: Vec<Entry>,
}

impl<'a> Listed<'a> {
    /// Adds each setting below a place of the schema.
    fn walk(&mut self, node: Node<'_>, path: &[&str], is_free: bool) {
        if let Some((_, inner)) = node.free_part() {
            for name in self.names(path) {
                self.walk(inner, &[path, &[&name]].concat(), true);
            }
            return;
        }
        let mut keys = node.properties().peekable();
        if keys.peek().is_some() {
            for (name, inner) in keys {
                self.walk(inner, &[path, &[name]].concat(), false);
            }
            return;
        }
        let entries = self.file.get(path).and_then(Value::as_table);
        let entries: Vec<String> = entries
            .filter(|_| node.is_open_table())
            .map_or_else(Vec::new, |table| table.keys().cloned().collect());
        if entries.is_empty() {
            let default = node.default().and_then(|value| Value::try_from(value).ok());
            self.add(path, default, is_free);
        }
        for name in entries {
            self.add(&[path, &[&name]].concat(), None, true);
        }
    }

    /// The names that stand for the free part of a key after `path`.
    fn names(&self, path: &[&str]) -> Vec<String> {
        match path {
            ["services"] => self.config.services.keys().cloned().collect(),
            ["logins"] => self.config.logins.keys().cloned().collect(),
            ["projects"] => self.scope.tables().to_vec(),
            ["services", name, table] => {
                let file = self.service(name).map(|(_, file)| file);
                match *table {
                    "allow" => file.map(|file| file.actions.keys().cloned().collect()),
                    "settings" => file.map(|file| file.settings.clone()),
                    // The line of an action also shows the table of a project.
                    _ => None,
                }
                .unwrap_or_default()
            }
            _ => Vec::new(),
        }
    }

    fn service(&self, name: &str) -> Option<(&'a Service, &'a ServiceFile)> {
        let service = self.config.services.get(name)?;
        let file = self.used.services.get(service.template(name))?;
        Some((service, file))
    }

    fn add(&mut self, path: &[&str], default: Option<Value>, is_free: bool) {
        let of_program = |value| Place {
            level: Level::Default,
            value,
            origin: None,
            line: None,
        };
        let user = self.file.place(path, Level::User);
        let of_file = |name: &str, path: &[&str]| {
            let file = self.services.get(name)?;
            file.place(path, Level::Default)
        };
        let places = match *path {
            // The line of `jail.processes` shows it.
            ["projects", _, "processes"] => return,
            ["jail", "processes"] => {
                let tables = self.scope.tables().iter();
                let of_project = tables.filter_map(|table| {
                    let path = ["projects", table, "processes"];
                    self.file.place(&path, Level::Project)
                });
                let default = default.map(of_program);
                of_project.chain(user).chain(default).collect()
            }
            ["projects", ..] => {
                let Some(place) = self.file.place(path, Level::Project) else {
                    // The project shows only what the configuration holds.
                    return;
                };
                vec![place]
            }
            ["services", name, "allow", action] => {
                let default = of_file(name, &["actions", action, "default"]);
                self.permission(name, action, user, default)
            }
            ["services", name, "url" | "port"] => {
                let default = of_file(name, &path[2..]);
                user.into_iter().chain(default).collect()
            }
            ["services", name, "template"] => {
                let default = of_program(name.into());
                user.into_iter().chain([default]).collect()
            }
            // A missing file counts as one of the current format.
            ["version"] => {
                let current = || of_program(i64::from(Format).into());
                vec![user.unwrap_or_else(current)]
            }
            _ => user.into_iter().chain(default.map(of_program)).collect(),
        };
        let key = Key(path.iter().map(|&part| part.to_owned()).collect());
        self.settings.push(Entry {
            key,
            is_free,
            places,
        });
    }

    fn document(&self, kind: Kind, name: &str) -> Option<&'a Document> {
        self.catalog.get(kind, name)?.document.as_ref().ok()
    }

    fn permission(
        &self,
        name: &str,
        action: &str,
        user: Option<Place>,
        default: Option<Place>,
    ) -> Vec<Place> {
        let projects = self.config.services.get(name);
        let tables = projects
            .into_iter()
            .flat_map(|service| &service.projects)
            .filter_map(|(project, table)| {
                let path = ["services", name, "projects", project, "allow", action];
                let refuses = table.allow.get(action) == Some(&false);
                let place = self.file.place(&path, Level::Project)?;
                Some((project.as_str(), refuses, place))
            });
        let found = levels(self.scope.name_in(name), tables, user, default);
        found.into_iter().map(|(_, place)| place).collect()
    }

    /// Each variable that the configuration and the catalog give to a session.
    /// The variables of a large file tool are not here.
    fn variables(&self) -> Vec<Entry> {
        let mut givers = Vec::new();
        let mut add = |document, path: &[&'a str], level, variables, placeholders| {
            givers.push(Giver {
                from: (document, path.to_vec()),
                level,
                variables,
                placeholders,
            });
        };
        let user = self.file.document;
        for table in self.scope.tables() {
            if let Some((table, project)) = self.config.projects.get_key_value(table) {
                let path = ["projects", table, "env"];
                add(user, &path, Level::Project, &project.env, Vec::new());
            }
        }
        let env = &self.config.jail.env;
        add(user, &["jail", "env"], Level::User, env, Vec::new());
        // The files stand in the order of `<kind>/<name>`.
        let clients = self.config.services.iter();
        let mut clients: Vec<(&str, &str)> = clients
            .filter(|(_, service)| service.client_settings)
            .map(|(name, service)| (service.template(name), name.as_str()))
            .collect();
        clients.sort_unstable();
        for (template, name) in clients {
            let document = self.document(Kind::Services, template);
            if let Some((document, (service, file))) = document.zip(self.service(name)) {
                let path = ["session", "env"];
                let filled = placeholders(service, file);
                add(document, &path, Level::Default, &file.session.env, filled);
            }
        }
        let tools: BTreeSet<&String> = self.config.tools.iter().collect();
        for name in tools {
            let document = self.document(Kind::Tools, name);
            if let Some((document, file)) = document.zip(self.used.tools.get(name)) {
                add(document, &["env"], Level::Default, &file.env, Vec::new());
            }
        }
        let found = variables(givers).into_iter();
        found.map(|(name, given)| variable(&name, given)).collect()
    }
}

/// A variable of a session. Each place of it is a table of a document.
fn variable(name: &str, given: Given<(&Document, Vec<&str>)>) -> Entry {
    let places = given
        .into_iter()
        .map(|(level, (document, table), value)| Place {
            level,
            value: value.into(),
            origin: Some(document.origin.clone()),
            line: document.line(&[&table[..], &[name]].concat()),
        });
    let places = places.collect();
    let [first, second] = SESSION;
    Entry {
        key: Key([first, second, name].map(str::to_owned).to_vec()),
        is_free: true,
        places,
    }
}

/// The text of each placeholder in a variable of a service file.
fn placeholders(service: &Service, file: &ServiceFile) -> Vec<(&'static str, String)> {
    let host = file.local_host.address();
    let host = format!("{host}:{}", u16::from(service.port.unwrap_or(file.port)));
    vec![
        ("{gateway_url}", format!("http://{host}")),
        ("{gateway_host}", host),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(key: &str, is_free: bool, places: &[(Level, bool)]) -> Entry {
        let places = places.iter().map(|&(level, value)| Place {
            level,
            value: value.into(),
            origin: None,
            line: None,
        });
        Entry {
            key: Key::parse(key).expect("a key"),
            is_free,
            places: places.collect(),
        }
    }

    #[test]
    fn a_key_names_an_entry_or_its_table() {
        for (key, is_free, asked, expected) in [
            ("jail.env.A", true, "jail.env.A", true),
            ("jail.env.A", true, "jail.env", true),
            ("jail.env.A", true, "jail", false),
            ("jail.env.A", true, "jail.env.B", false),
            ("jail.show", false, "jail", false),
            ("jail.show", false, "jail.show", true),
        ] {
            let entry = entry(key, is_free, &[]);
            let asked = Key::parse(asked).expect("a key");
            assert_eq!(entry.is_of(&asked), expected, "{key} {asked}");
        }
    }

    #[test]
    fn a_permission_is_opened_where_its_default_refuses() {
        use Level::{Default, Project, User};
        const PUSH: &str = "services.github.allow.push";
        for (key, places, expected) in [
            (PUSH, &[(Project, true), (Default, false)][..], true),
            (PUSH, &[(User, true), (Default, false)], true),
            (
                PUSH,
                &[(Project, false), (User, true), (Default, false)],
                false,
            ),
            (PUSH, &[(User, true), (Default, true)], false),
            (PUSH, &[(Default, false)], false),
            (
                "services.github.rotate",
                &[(User, true), (Default, false)],
                false,
            ),
        ] {
            assert_eq!(
                entry(key, true, places).is_opened(),
                expected,
                "{key} {places:?}"
            );
        }
    }
}
