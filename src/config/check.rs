//! The mistakes that the types of the configuration cannot show, because they
//! depend on another key or on a catalog file.

use std::collections::{BTreeMap, BTreeSet};

use super::types::{Config, Port, Service};
use crate::catalog::check::{InUse, wrong_variables};
use crate::catalog::entries::{Catalog, Kind};
use crate::catalog::types::{RenewalMethod, ServiceFile, ToolKind};
use crate::domain::document::Document;
use crate::domain::key::Key;
use crate::domain::problem::{Fault, Mistakes, Problem, Quoted};
use crate::domain::project::is_name;
use crate::domain::text::PathText;

/// Reads the catalog files that the configuration uses, and returns each mistake
/// of the configuration and of these files.
pub fn check(document: &Document, config: &Config, catalog: &Catalog) -> Result<InUse, Mistakes> {
    let mut found = Found {
        document,
        catalog,
        problems: Vec::new(),
    };
    let mut names: BTreeMap<Kind, BTreeSet<&str>> = BTreeMap::new();
    for (kind, name, path) in named_files(config) {
        if found.entry(kind, name, &path) {
            names.entry(kind).or_default().insert(name);
        }
    }
    let names = |kind| names.get(&kind).cloned().unwrap_or_default();
    let used = InUse::read(
        catalog,
        &names(Kind::Services),
        &names(Kind::Tools),
        &names(Kind::Agents),
    );
    found.tools(config, used.as_ref().ok());
    found.variables(&["jail", "env"], &config.jail.env);
    found.ports(config, used.as_ref().ok());
    for (name, service) in &config.services {
        let file = used.as_ref().ok();
        let file = file.and_then(|used| used.services.get(service.template(name)));
        found.credentials(name, service);
        for project in service.projects.keys().filter(|project| !is_name(project)) {
            found.add(&["services", name, "projects", project], Fault::NoProject);
        }
        if let Some(file) = file {
            found.service(name, service, file);
        }
    }
    found.projects(config, used.as_ref().ok());
    found.logins(config, used.as_ref().ok());

    let mut problems = found.problems;
    problems.sort_by_key(|problem| problem.line);
    match used {
        Ok(used) if problems.is_empty() => Ok(used),
        Ok(_) => Err(Mistakes {
            // The file of a corrected name can hold more.
            is_complete: !problems
                .iter()
                .any(|it| matches!(it.fault, Fault::NoEntry { .. })),
            problems,
        }),
        Err(of_catalog) => {
            problems.extend(of_catalog);
            Err(problems.into())
        }
    }
}

/// Each catalog file that the configuration names, with the path of its key.
fn named_files(config: &Config) -> Vec<(Kind, &str, Vec<String>)> {
    let path = |parts: &[&str]| parts.iter().map(|&part| part.to_owned()).collect();
    let mut named = Vec::new();
    for (kind, list) in [(Kind::Agents, &config.agents), (Kind::Tools, &config.tools)] {
        for (index, name) in list.iter().enumerate() {
            let path = path(&[kind.name(), &index.to_string()]);
            named.push((kind, name.as_str(), path));
        }
    }
    for (name, service) in &config.services {
        let mut parts = vec!["services", name];
        parts.extend(service.template.as_ref().map(|_| "template"));
        named.push((Kind::Services, service.template(name), path(&parts)));
    }
    for (folder, project) in &config.projects {
        if let Some(tool) = &project.large_files.tool {
            let path = path(&["projects", folder, "large_files", "tool"]);
            named.push((Kind::Tools, tool, path));
        }
    }
    named
}

struct Found<'a> {
    document: &'a Document,
    catalog: &'a Catalog,
    problems: Vec<Problem>,
}

impl Found<'_> {
    fn add<S: AsRef<str>>(&mut self, path: &[S], fault: Fault) {
        self.problems.push(self.document.problem(path, fault));
    }

    /// Tells whether the catalog has a file.
    fn entry(&mut self, kind: Kind, name: &str, path: &[String]) -> bool {
        let exists = self.catalog.get(kind, name).is_some();
        if !exists {
            let entry = Quoted::entry(kind.name(), name);
            self.add(path, Fault::NoEntry { entry });
        }
        exists
    }

    fn variables(&mut self, path: &[&str], variables: &BTreeMap<String, String>) {
        for (path, fault) in wrong_variables(path, variables.keys()) {
            self.add(&path, fault);
        }
    }

    fn ports(&mut self, config: &Config, used: Option<&InUse>) {
        let mut taken: BTreeMap<Port, &str> = BTreeMap::new();
        for (name, service) in &config.services {
            let of_file = || Some(used?.services.get(service.template(name))?.port);
            let Some(port) = service.port.or_else(of_file) else {
                continue;
            };
            if let Some(other) = taken.insert(port, name) {
                let mut path = vec!["services", name];
                path.extend(service.port.map(|_| "port"));
                let other = Key(vec!["services".to_owned(), other.to_owned()]);
                self.add(&path, Fault::SamePort { other });
            }
        }
    }

    /// A service has one credential at most.
    fn credentials(&mut self, name: &str, service: &Service) {
        let mut first = None;
        for (key, set) in [
            ("token", service.token.is_some()),
            ("signing_key", service.signing_key.is_some()),
            ("rotate", service.rotate),
            ("key", service.key.is_some()),
        ] {
            match first {
                Some(first) if set => {
                    self.add(&["services", name, key], Fault::SecondCredential { first });
                }
                None if set => first = Some(key),
                _ => {}
            }
        }
    }

    fn service(&mut self, name: &str, service: &Service, file: &ServiceFile) {
        let url = service.url.as_ref().or(file.url.as_ref());
        let (key, is_set) = match service.template(name) {
            "storage" => ("remote", service.remote.is_some()),
            _ => ("url", url.is_some()),
        };
        if !is_set {
            self.add(&["services", name, key], Fault::Missing);
        }
        if service.key.is_some() && url.is_some_and(|url| !url.as_str().starts_with("ssh://")) {
            self.add(&["services", name, "key"], Fault::NoSsh);
        }
        for (key, set, method, text) in [
            (
                "signing_key",
                service.signing_key.is_some(),
                RenewalMethod::SignedExchange,
                "signed-exchange",
            ),
            ("rotate", service.rotate, RenewalMethod::Rotate, "rotate"),
        ] {
            let renewal = file.credential.renew.as_ref();
            if set && renewal.is_none_or(|renewal| renewal.method != method) {
                let entry = Quoted::entry(Kind::Services.name(), service.template(name));
                let fault = Fault::NoRenewal {
                    method: text,
                    entry,
                };
                self.add(&["services", name, key], fault);
            }
        }
        self.actions(&["services", name, "allow"], &service.allow, file);
        if !file.projects && !service.projects.is_empty() {
            self.add(&["services", name, "projects"], Fault::NoProjects);
        }
        for (project, table) in &service.projects {
            let path = ["services", name, "projects", project, "allow"];
            self.actions(&path, &table.allow, file);
        }
        let renews = service.signing_key.is_some() || service.rotate;
        for key in &file.settings {
            if renews && !service.settings.contains_key(key) {
                self.add(&["services", name, "settings", key], Fault::Missing);
            }
        }
        for key in service.settings.keys() {
            if !file.settings.contains(key) {
                let fault = Fault::unknown(key, file.settings.iter().map(String::as_str));
                self.add(&["services", name, "settings", key], fault);
            }
        }
    }

    fn actions(&mut self, path: &[&str], allow: &BTreeMap<String, bool>, file: &ServiceFile) {
        for action in allow.keys() {
            if !file.actions.contains_key(action) {
                let fault = Fault::unknown(action, file.actions.keys().map(String::as_str));
                self.add(&[path, &[action]].concat(), fault);
            }
        }
    }

    fn projects(&mut self, config: &Config, used: Option<&InUse>) {
        for (folder, project) in &config.projects {
            if PathText::new(folder).is_none() {
                self.add(&["projects", folder], Fault::NoFolder);
            }
            self.variables(&["projects", folder, "env"], &project.env);
            let large_files = &project.large_files;
            let storage = large_files.storage.as_ref();
            let is_storage = |name: &String| {
                let service = config.services.get(name);
                service.is_some_and(|service| service.remote.is_some())
            };
            if storage.is_some_and(|name| !is_storage(name)) {
                self.add(
                    &["projects", folder, "large_files", "storage"],
                    Fault::NoStorage,
                );
            }
            if let Some(name) = &large_files.tool {
                let path = ["projects", folder, "large_files", "tool"];
                self.kind(&path, name, used, ToolKind::LargeFiles, "large-files");
            }
        }
    }

    /// SATISFIES tokens:agent-login-has-a-source
    fn logins(&mut self, config: &Config, used: Option<&InUse>) {
        for name in config.logins.keys() {
            let path = ["logins", name].map(str::to_owned);
            let has_token = |used: &InUse| used.agent(name).token_env().is_some();
            if self.entry(Kind::Agents, name, &path) && !used.is_none_or(has_token) {
                self.add(&path, Fault::NoToken);
            }
        }
    }

    fn tools(&mut self, config: &Config, used: Option<&InUse>) {
        for (index, name) in config.tools.iter().enumerate() {
            let path = ["tools", &index.to_string()];
            self.kind(&path, name, used, ToolKind::Tool, "tool");
        }
    }

    fn kind(
        &mut self,
        path: &[&str],
        name: &str,
        used: Option<&InUse>,
        kind: ToolKind,
        expected: &'static str,
    ) {
        let tool = used.and_then(|used| used.tools.get(name));
        if tool.is_some_and(|tool| tool.kind != kind) {
            let entry = Quoted::entry(Kind::Tools.name(), name);
            self.add(path, Fault::WrongKind { entry, expected });
        }
    }
}
