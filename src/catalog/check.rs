//! The files of the catalog that the configuration uses, and the mistakes that
//! the type of one file cannot show.

use std::collections::{BTreeMap, BTreeSet};

use schemars::JsonSchema;
use serde::de::DeserializeOwned;

use super::entries::{Catalog, Kind};
use super::types::{AgentFile, CredentialList, NEVER, ServiceFile, ToolFile};
use crate::domain::decision::{METHOD, METHODS, PATTERN, Pattern, are_methods, is_method};
use crate::domain::document::Document;
use crate::domain::problem::{Fault, Problem, Quoted};
use crate::domain::text::{FolderName, PathText, VariableName, is_path};

/// A catalog file that a program can check.
pub trait CatalogFile: DeserializeOwned + JsonSchema {
    const KIND: Kind;

    /// The path of each mistake in a file whose fields have the right types.
    fn mistakes(&self) -> Vec<(Vec<String>, Fault)> {
        Vec::new()
    }
}

/// The files in use, by their names.
#[derive(Debug, Default)]
pub struct InUse {
    pub services: BTreeMap<String, ServiceFile>,
    pub tools: BTreeMap<String, ToolFile>,
    pub agents: BTreeMap<String, AgentFile>,
    /// Each agent file of the catalog, in use or not.
    pub every_agent: BTreeMap<String, AgentFile>,
    /// Each tool file of the catalog that the program can read, in use or not.
    pub every_tool: BTreeMap<String, ToolFile>,
    pub checks: BTreeMap<String, CredentialList>,
}

impl InUse {
    pub fn holds(&self, kind: Kind, name: &str) -> bool {
        match kind {
            Kind::Services => self.services.contains_key(name),
            Kind::Tools => self.tools.contains_key(name),
            Kind::Agents => self.agents.contains_key(name),
            Kind::Checks => self.checks.contains_key(name),
        }
    }

    /// Reads the files of the names, and the agent files that they extend. A
    /// name with no file is a mistake of the file that names it, so this
    /// function leaves it out.
    pub fn read(
        catalog: &Catalog,
        services: &BTreeSet<&str>,
        tools: &BTreeSet<&str>,
        agents: &BTreeSet<&str>,
    ) -> Result<Self, Vec<Problem>> {
        let mut problems = Vec::new();
        // SATISFIES catalog:broken-entry-is-named
        let every = |of: Kind| {
            let entries = catalog.iter().filter(move |(kind, ..)| *kind == of);
            entries.map(|(_, name, _)| name).collect()
        };
        let used = Self {
            services: read_all(catalog, services, &mut problems),
            tools: read_all(catalog, tools, &mut problems),
            // The next list holds each mistake of these files too.
            agents: read_agents(catalog, agents, agents, &mut Vec::new()),
            every_agent: read_agents(catalog, &every(Kind::Agents), agents, &mut problems),
            every_tool: read_all(catalog, &every(Kind::Tools), &mut Vec::new()),
            checks: read_all(catalog, &BTreeSet::from(["credentials"]), &mut problems),
        };
        if problems.is_empty() {
            Ok(used)
        } else {
            Err(problems)
        }
    }
}

impl InUse {
    /// Puts one more agent file in use, with each file that it extends.
    pub fn add_agent(&mut self, catalog: &Catalog, name: &str) -> Result<(), Vec<Problem>> {
        let mut problems = Vec::new();
        let name = &BTreeSet::from([name]);
        let agents = read_agents(catalog, name, name, &mut problems);
        self.agents.extend(agents);
        if problems.is_empty() {
            Ok(())
        } else {
            Err(problems)
        }
    }

    /// The agent of a file. A shipped file that one of the user with its name extends has a
    /// `/` after its name, and both are the same agent.
    pub fn agent<'a>(&'a self, name: &'a str) -> Agent<'a> {
        let file = |name: &'a str| Some((name.trim_end_matches('/'), self.every_agent.get(name)?));
        let next = |(_, of): &(&'a str, &'a AgentFile)| file(of.extends.as_deref()?);
        Agent(std::iter::successors(file(name.trim_end_matches('/')), next).collect())
    }
}

/// An agent file, and then each file that it extends. The first file that sets
/// a field wins, and the lists of all files join.
/// SATISFIES agents:agent-file-extends-another
pub struct Agent<'a>(Vec<(&'a str, &'a AgentFile)>);

impl<'a> Agent<'a> {
    /// The name of the first file.
    pub fn name(&self) -> &'a str {
        self.0.first().map_or("", |(name, _)| name)
    }

    /// Each file with its name.
    pub fn files(&self) -> impl DoubleEndedIterator<Item = (&'a str, &'a AgentFile)> {
        self.0.iter().copied()
    }

    /// Each key of `session.folders`, with the file that gives it and its value.
    pub fn folders(&self) -> BTreeMap<&'a str, (&'a str, &'a FolderName)> {
        let of = |(file, of): (&'a str, &'a AgentFile)| {
            let folders = of.session.folders.iter();
            folders.map(move |(key, name)| (key.as_str(), (file, name)))
        };
        self.files().rev().flat_map(of).collect()
    }

    /// The arguments, those of the file at the end of the chain first.
    pub fn args(&self) -> impl Iterator<Item = &'a String> {
        self.files().rev().flat_map(|(_, file)| &file.args)
    }

    /// The variables of all files.
    pub fn env(&self) -> BTreeMap<&'a String, &'a String> {
        self.files().rev().flat_map(|(_, file)| &file.env).collect()
    }

    /// Why the login files must be in the jail, or nothing where it hides them.
    pub fn visible_reason(&self) -> Option<&'a str> {
        self.files()
            .find_map(|(_, file)| file.login.visible_reason.as_deref())
    }

    pub fn login_files(&self) -> impl Iterator<Item = &'a PathText> {
        self.files().flat_map(|(_, file)| &file.login.files)
    }

    /// The variable of the login token.
    pub fn token_env(&self) -> Option<&'a str> {
        let name = |(_, file): (_, &'a AgentFile)| file.login.token_env.as_ref();
        self.files().find_map(name).map(VariableName::as_str)
    }

    /// The variable for the number of the pipe with the token.
    pub fn pipe_env(&self) -> Option<&'a str> {
        let name = |(_, file): (_, &'a AgentFile)| file.login.pipe_env.as_ref();
        self.files().find_map(name).map(VariableName::as_str)
    }

    /// What the user does to get a login token.
    pub fn token_step(&self) -> Option<&'a str> {
        self.files()
            .find_map(|(_, file)| file.login.token_step.as_deref())
    }
}

fn read_all<T: CatalogFile>(
    catalog: &Catalog,
    names: &BTreeSet<&str>,
    problems: &mut Vec<Problem>,
) -> BTreeMap<String, T> {
    names
        .iter()
        .filter_map(|name| Some(((*name).to_owned(), read_entry(catalog, name, problems)?.1)))
        .collect()
}

/// Reads the file of an entry, or adds each mistake in it.
fn read_entry<'a, T: CatalogFile>(
    catalog: &'a Catalog,
    name: &str,
    problems: &mut Vec<Problem>,
) -> Option<(&'a Document, T)> {
    let entry = catalog.get(T::KIND, name)?;
    let document = entry.document.as_ref().map_err(|why| vec![why.clone()]);
    match document.and_then(|document| Ok((document, read(document)?))) {
        Ok(found) => Some(found),
        Err(found) => {
            problems.extend(found);
            None
        }
    }
}

/// Reads the agent files, and each file that they extend. Only a file in use needs
/// each required field.
fn read_agents(
    catalog: &Catalog,
    names: &BTreeSet<&str>,
    in_use: &BTreeSet<&str>,
    problems: &mut Vec<Problem>,
) -> BTreeMap<String, AgentFile> {
    let mut agents = BTreeMap::new();
    let mut documents = BTreeMap::new();
    let mut seen = BTreeSet::new();
    let mut open: Vec<String> = names.iter().map(|&name| name.to_owned()).collect();
    while let Some(name) = open.pop() {
        if !seen.insert(name.clone()) {
            continue;
        }
        let Some((document, mut file)) = read_entry::<AgentFile>(catalog, &name, problems) else {
            continue;
        };
        // SATISFIES catalog:user-file-replaces-the-shipped-one
        let extends_itself = file.extends.as_ref() == Some(&name);
        let shipped = Catalog::shipped(Kind::Agents, &name).filter(|_| extends_itself);
        if let Some(shipped) = shipped.and_then(|it| read(&it).ok()) {
            // No file can have this key.
            let key = format!("{name}/");
            file.extends = Some(key.clone());
            agents.insert(key, shipped);
        } else if let Some(other) = &file.extends {
            if catalog.get(Kind::Agents, other).is_none() {
                let entry = Quoted::entry(Kind::Agents.name(), other);
                problems.push(document.problem(&["extends"], Fault::NoEntry { entry }));
            }
            open.push(other.clone());
        }
        documents.insert(name.clone(), document);
        agents.insert(name, file);
    }
    for (name, document) in documents {
        // A way back needs no more steps than there are files.
        let next = |file: &&AgentFile| agents.get(file.extends.as_deref()?);
        let files = std::iter::successors(agents.get(&name), next).take(agents.len());
        let files: Vec<&AgentFile> = files.collect();
        if files.iter().any(|it| it.extends.as_ref() == Some(&name)) {
            problems.push(document.problem(&["extends"], Fault::ExtendsItself));
        }
        // A file can take each required field from one that it extends.
        let is_whole = files.last().is_some_and(|it| it.extends.is_none());
        let has = |field: fn(&AgentFile) -> bool| files.iter().any(|it| field(it));
        let has_pipe = has(|it| it.login.pipe_env.is_some());
        let has_pipe = has_pipe || !has(|it| it.login.token_env.is_some());
        for (path, is_set) in [
            (&["command"][..], has(|it| it.command.is_some())),
            (&["description"], has(|it| it.description.is_some())),
            (&["login", "pipe_env"], has_pipe),
        ] {
            if is_whole && in_use.contains(&*name) && !is_set {
                problems.push(document.problem(path, Fault::Missing));
            }
        }
    }
    agents
}

/// Reads one catalog file, or returns each mistake in it.
pub fn read<T: CatalogFile>(document: &Document) -> Result<T, Vec<Problem>> {
    let file: T = document.read()?;
    let problems: Vec<Problem> = file
        .mistakes()
        .into_iter()
        .map(|(path, fault)| document.problem(&path, fault))
        .collect();
    if problems.is_empty() {
        Ok(file)
    } else {
        Err(problems)
    }
}

/// A path of fixed parts.
fn at(path: &[&str]) -> Vec<String> {
    path.iter().map(|&part| part.to_owned()).collect()
}

/// Each name in a table of variables that no variable can have.
pub fn wrong_variables<'a>(
    path: &[&str],
    names: impl Iterator<Item = &'a String>,
) -> Vec<(Vec<String>, Fault)> {
    let wrong = names.filter(|name| VariableName::new(name).is_none());
    wrong
        .map(|name| (at(&[path, &[name]].concat()), Fault::NoVariable))
        .collect()
}

impl CatalogFile for AgentFile {
    const KIND: Kind = Kind::Agents;

    fn mistakes(&self) -> Vec<(Vec<String>, Fault)> {
        let mut found = wrong_variables(&["env"], self.env.keys());
        let names = self.session.folders.keys().filter(|key| !is_path(key));
        found.extend(wrong_variables(&["session", "folders"], names));
        found
    }
}

impl CatalogFile for ToolFile {
    const KIND: Kind = Kind::Tools;

    fn mistakes(&self) -> Vec<(Vec<String>, Fault)> {
        wrong_variables(&["env"], self.env.keys())
    }
}

/// The placeholders that this version of the program does not fill in.
const LATER: [&str; 2] = ["{gateway_socket}", "{settings."];
const NO_LATER: &str = "a text with no `{gateway_socket}` and no `{settings.<key>}`, which this \
    version does not fill in, so take it out, or write the value itself";

impl CatalogFile for ServiceFile {
    const KIND: Kind = Kind::Services;

    fn mistakes(&self) -> Vec<(Vec<String>, Fault)> {
        let known = |action: &str| self.actions.contains_key(action);
        let wrong = |expected: &str| Fault::Wrong {
            expected: expected.to_owned(),
            value: None,
        };
        let mut found = wrong_variables(&["session", "env"], self.session.env.keys());
        if self.hosts.is_some() && !self.socket {
            found.push((at(&["hosts"]), Fault::NoSocket));
        }
        // A session must not get such a text as it stands.
        let env = self.session.env.iter();
        let env = env.map(|(name, value)| (at(&["session", "env", name]), value));
        let files = self.session.files.iter().enumerate().map(|(index, file)| {
            let path = at(&["session", "files", &index.to_string(), "content"]);
            (path, &file.content)
        });
        let texts = env.chain(files);
        let unfilled = texts.filter(|(_, text)| LATER.iter().any(|it| text.contains(it)));
        found.extend(unfilled.map(|(path, _)| (path, wrong(NO_LATER))));
        // SATISFIES catalog:broken-entry-is-named
        for (name, action) in &self.actions {
            let fault = match (self.projects, action.listed_only) {
                (true, false) if name != "read" => Fault::NotListed,
                (false, true) => Fault::ListedOnly,
                _ => continue,
            };
            found.push((at(&["actions", name, "listed_only"]), fault));
        }
        if !is_method(&self.test.method) {
            found.push((at(&["test", "method"]), wrong(METHOD)));
        }
        for (index, rule) in self.rules.iter().enumerate() {
            let index = index.to_string();
            if rule.action != NEVER && !known(&rule.action) {
                found.push((at(&["rules", &index, "action"]), Fault::NoAction));
            }
            let lookup = rule.project.lookup.as_ref();
            let is_right = lookup.is_none_or(|it| is_method(&it.method));
            for (key, is_right, expected) in [
                (&["methods"][..], are_methods(&rule.methods), METHODS),
                (&["path"], Pattern::new(&rule.path).is_some(), PATTERN),
                (&["project", "lookup", "method"], is_right, METHOD),
            ] {
                if !is_right {
                    found.push((at(&[&["rules", &index], key].concat()), wrong(expected)));
                }
            }
            let needs_lookup = rule.project.id_field.is_some() || rule.path.contains("{id}");
            if needs_lookup && rule.project.lookup.is_none() {
                found.push((at(&["rules", &index, "project", "lookup"]), Fault::Missing));
            }
        }
        for (name, action) in &self.commands {
            if !known(action) {
                found.push((at(&["commands", name]), Fault::NoAction));
            }
        }
        found
    }
}

impl CatalogFile for CredentialList {
    const KIND: Kind = Kind::Checks;
}
