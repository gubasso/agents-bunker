//! The files of the catalog that the configuration uses, and the mistakes that
//! the type of one file cannot show.

use std::collections::{BTreeMap, BTreeSet};

use schemars::JsonSchema;
use serde::de::DeserializeOwned;

use super::entries::{Catalog, Kind};
use super::types::{AgentFile, CredentialList, NEVER, ServiceFile, ToolFile};
use crate::domain::document::Document;
use crate::domain::problem::{Fault, Problem, Quoted};
use crate::domain::text::VariableName;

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
        let used = Self {
            services: read_all(catalog, services, &mut problems),
            tools: read_all(catalog, tools, &mut problems),
            agents: read_agents(catalog, agents, &mut problems),
            checks: read_all(catalog, &BTreeSet::from(["credentials"]), &mut problems),
        };
        if problems.is_empty() {
            Ok(used)
        } else {
            Err(problems)
        }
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

/// Reads the agent files, and each file that they extend.
fn read_agents(
    catalog: &Catalog,
    names: &BTreeSet<&str>,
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
        let Some((document, file)) = read_entry::<AgentFile>(catalog, &name, problems) else {
            continue;
        };
        match &file.extends {
            Some(other) if catalog.get(Kind::Agents, other).is_none() => {
                let entry = Quoted::entry(Kind::Agents.name(), other);
                problems.push(document.problem(&["extends"], Fault::NoEntry { entry }));
            }
            Some(other) => open.push(other.clone()),
            None => {}
        }
        documents.insert(name.clone(), document);
        agents.insert(name, file);
    }
    for (name, document) in documents {
        if extends_itself(&agents, &name) {
            problems.push(document.problem(&["extends"], Fault::ExtendsItself));
        }
    }
    agents
}

/// Tells whether the files that an agent file extends lead back to it.
fn extends_itself(agents: &BTreeMap<String, AgentFile>, name: &str) -> bool {
    let next = |name: &str| agents.get(name)?.extends.as_deref();
    // A way back needs no more steps than there are files.
    std::iter::successors(next(name), |name| next(name))
        .take(agents.len())
        .any(|other| other == name)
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
pub fn wrong_variables(
    path: &[&str],
    variables: &BTreeMap<String, String>,
) -> Vec<(Vec<String>, Fault)> {
    let wrong = variables
        .keys()
        .filter(|name| VariableName::new(name).is_none());
    wrong
        .map(|name| (at(&[path, &[name]].concat()), Fault::NoVariable))
        .collect()
}

impl CatalogFile for AgentFile {
    const KIND: Kind = Kind::Agents;

    fn mistakes(&self) -> Vec<(Vec<String>, Fault)> {
        let mut found = wrong_variables(&["env"], &self.env);
        if self.login.token_env.is_some() && self.login.pipe_env.is_none() {
            found.push((at(&["login", "pipe_env"]), Fault::Missing));
        }
        found
    }
}

impl CatalogFile for ToolFile {
    const KIND: Kind = Kind::Tools;

    fn mistakes(&self) -> Vec<(Vec<String>, Fault)> {
        let mut found = wrong_variables(&["env"], &self.env);
        if !self.login.files.is_empty() && self.login.visible_reason.is_none() {
            found.push((at(&["login", "visible_reason"]), Fault::Missing));
        }
        found
    }
}

impl CatalogFile for ServiceFile {
    const KIND: Kind = Kind::Services;

    fn mistakes(&self) -> Vec<(Vec<String>, Fault)> {
        let known = |action: &str| self.actions.contains_key(action);
        let mut found = wrong_variables(&["session", "env"], &self.session.env);
        for (index, rule) in self.rules.iter().enumerate() {
            let index = index.to_string();
            if rule.action != NEVER && !known(&rule.action) {
                found.push((at(&["rules", &index, "action"]), Fault::NoAction));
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
