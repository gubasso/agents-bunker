//! The lists `show` and `write` of the configuration and of each catalog file in
//! use: the place of each line, and the search for what a wildcard matches.

use std::collections::BTreeSet;
use std::path::{Component, Path, PathBuf};

use crate::config::types::Jail;
use crate::context::{Context, set};
use crate::domain::key::printable;
use crate::domain::layout::{Entry, Node, Role, behind_links, link_below, real, real_place};
use crate::domain::lines::{Decision, Line, List, Listing, Rule, Rules};
use crate::domain::text::ListLine;
use crate::error::AppError;
use crate::services::session::shown;

/// The two lists of a file. The file is named as a message names it, and the
/// configuration has no name.
pub type Lists<'a> = (Option<String>, &'a [ListLine], &'a [ListLine]);

/// A path that a list names.
pub struct Named {
    /// The list, as a message names it.
    pub list: String,
    /// The path as the list writes it.
    pub text: String,
    pub path: PathBuf,
}

/// A line that names one place.
pub struct OnePlace {
    pub named: Named,
    rule: Rule,
    /// The real place.
    place: PathBuf,
    /// A link at the path itself counts.
    follows: bool,
    /// It is behind a link below a projects folder.
    is_behind: bool,
    of_user: bool,
}

/// Each line of the files in use, at its place.
#[derive(Default)]
pub struct Places {
    pub files: Vec<Rules>,
    pub named: Vec<OnePlace>,
    /// The real place of each line that opens nothing there because of a link below a
    /// projects folder, the list, and what the user must know.
    pub behind: Vec<(PathBuf, List, String)>,
    /// The first variable that names no folder. A link on the way to it that a session
    /// can change is the first mistake to tell.
    pub wrong: Option<AppError>,
}

/// The path that a text of a list means, or nothing for a variable that is not
/// set. The start of the path comes from the variable, except where the text itself
/// holds the `..`.
/// SATISFIES jail:variables-can-name-folders
pub fn place(context: &Context<'_>, text: &str) -> Result<Option<PathBuf>, AppError> {
    let climbs = |path: &Path| path.components().any(|part| part == Component::ParentDir);
    match context.path(text) {
        Some(path) if !path.is_absolute() || climbs(&path) && !climbs(Path::new(text)) => {
            Err(AppError::WrongVariable(text.to_owned()))
        }
        path => Ok(path),
    }
}

/// The variable that a text of a list starts with, and its value, where it is set.
pub fn variable_of<'t>(context: &Context<'_>, text: &'t str) -> Option<(&'t str, PathBuf)> {
    let first = text.split('/').next()?;
    let name = first.trim_start_matches('!').strip_prefix('$')?;
    Some((name, set(context.variable, name)?.into()))
}

/// The folders of `jail.projects`.
pub fn projects_of(context: &Context<'_>, jail: &Jail) -> Result<Vec<PathBuf>, AppError> {
    let projects = jail.projects.iter();
    let projects = projects.map(|text| place(context, text.as_str()));
    projects.filter_map(Result::transpose).collect()
}

/// Tells whether a path is in one of these folders, by its name or by its real place.
pub fn is_project(path: &Path, projects: &[PathBuf], host: &dyn Fn(&Path) -> Node) -> bool {
    let mut projects = projects.iter();
    projects.any(|it| path.starts_with(it) || path.starts_with(real(it, true, host).0))
}

impl Places {
    /// Adds the lists of a file and of each one that it extends, which count as one file.
    /// `hidden` are the folders of the host that they hide in each session, each with the
    /// number of its file, `projects` those of `jail.projects`, `host` tells what the jail
    /// shows at a path, and `list_of` gives the entries of a folder.
    pub fn add(
        &mut self,
        context: &Context<'_>,
        lists: &[Lists<'_>],
        hidden: Vec<(usize, PathBuf)>,
        projects: &[PathBuf],
        host: &dyn Fn(&Path) -> Node,
        list_of: &Listing<'_>,
    ) -> Result<(), AppError> {
        let of_user = lists.iter().any(|(file, ..)| file.is_none());
        let hidden = hidden.into_iter().map(|(file, place)| {
            let line = Line {
                is_folder: true,
                file,
                ..Line::default()
            };
            let (list, place) = (List::Show, Some(place));
            Rule { list, line, place }
        });
        let mut rules: Vec<Rule> = hidden.collect();
        let numbered = lists.iter().enumerate();
        let texts = numbered.flat_map(|(number, (file, show, write))| {
            let show = show.iter().map(|text| (List::Show, text));
            let write = write.iter().map(|text| (List::Write, text));
            let both = show.chain(write);
            both.map(move |(list, text)| (number, file, list, text.as_str()))
        });
        for (number, file, list, text) in texts {
            // The form of the text is right already.
            let Ok(mut line) = Line::read(text) else {
                continue;
            };
            line.file = number;
            if line.fixed.is_empty() {
                let place = None;
                rules.push(Rule { list, line, place });
                continue;
            }
            let Some(path) = place(context, &line.fixed)? else {
                continue;
            };
            // SATISFIES jail:missing-path-is-handled-by-its-kind
            if let Some((name, folder)) = variable_of(context, text)
                && behind_links(&folder, host) != Node::Folder
            {
                self.wrong.get_or_insert_with(|| AppError::Jail {
                    message: format!("`${name}` names {}, which is no folder", shown(&folder)),
                    next: format!("create the folder, or change the variable `${name}`"),
                });
            }
            if line.rest.is_some() {
                // A line with a wildcard follows no link.
                // SATISFIES jail:links-stay-links
                let place = real_place(&path, projects, host);
                let place = Some(place.unwrap_or(path));
                rules.push(Rule { list, line, place });
                continue;
            }
            // The jail shows a link and opens nothing through it. A line that is only a
            // variable names the folder behind a link.
            let is_variable = line.fixed.starts_with('$') && !line.fixed.contains('/');
            let follows = list == List::Write || !line.opens || is_variable;
            // SATISFIES jail:links-stay-links
            let mut way = path.ancestors().skip((!follows).into());
            let first = way.next().filter(|_| line.opens);
            let first = first.and_then(|it| link_below(it, projects, host));
            let is_behind = first.is_some();
            let place = real(&path, follows, host).0;
            if let Some(first) = first {
                self.add_behind(&path, &first, &place, list);
            }
            // The program creates a missing path of a catalog file, and none behind a link.
            // SATISFIES write-set:patterns-open-more-folders
            // SATISFIES jail:missing-path-is-handled-by-its-kind
            let is_missing = of_user && behind_links(&path, host) == Node::Missing;
            let is_skipped = (is_behind || is_missing) && is_project(&path, projects, host);
            if list == List::Write && line.opens && is_skipped {
                continue;
            }
            if line.is_folder && behind_links(&place, host) == Node::File {
                continue;
            }
            // SATISFIES jail:user-extends-the-layout
            let is_shown_below = |it: &Rule| {
                let shows = it.list == List::Show && it.line.opens && it.line.file < number;
                let below = it.named().filter(|it| **it != place);
                shows && below.is_some_and(|it| it.starts_with(&place))
            };
            let is_closed = || rules.iter().any(|it| it.closes_for(number, &place));
            let is_write = list == List::Write && line.opens;
            if is_write && rules.iter().any(is_shown_below) && is_closed() {
                continue;
            }
            let rule = Rule {
                list,
                line,
                place: Some(place.clone()),
            };
            // This line stays in the check of the links, and opens nothing.
            rules.extend((!is_behind).then(|| rule.clone()));
            let key = if list == List::Show { "show" } else { "write" };
            let list = file.as_ref().map_or_else(
                || format!("`jail.{key}`"),
                |file| format!("`{key}` of {file}"),
            );
            let text = text.to_owned();
            self.named.push(OnePlace {
                named: Named { list, text, path },
                rule,
                place,
                follows,
                is_behind,
                of_user,
            });
        }
        let projects = projects.iter().map(|folder| real(folder, true, host).0);
        // A line with a wildcard follows no link.
        let is_start = |start: &Path| real(start, true, host) == (start.to_owned(), Node::Folder);
        // What each file closes counts, also where a file that extends it opens more.
        // SATISFIES agents:agent-file-extends-another
        let (projects, files) = (projects.collect(), lists.len());
        let rules = Rules::new(of_user, projects, rules, files, list_of, &is_start);
        self.files.extend(rules);
        Ok(())
    }

    /// Adds a path that opens nothing, because its first link stands below a projects
    /// folder and leads to this place.
    /// SATISFIES jail:links-stay-links
    pub fn add_behind(&mut self, path: &Path, link: &Path, place: &Path, list: List) {
        let [path, link, end] = [path, link, place].map(shown);
        let note = format!(
            "nothing opens at {path}, because the link {link} leads to {end}, and a session can \
             change a link. If you mean this place, name it in place of the path"
        );
        self.behind.push((place.to_owned(), list, note));
    }

    /// What the lines say about a path.
    pub fn decide(&self, path: &Path) -> Decision {
        Decision::new(&self.files, path)
    }

    /// Tells whether a line hides a path.
    pub fn hides(&self, path: &Path) -> bool {
        matches!(self.decide(path).role, Some(Role::Masked { .. }))
    }

    /// Each path that the lines open or close, with its role. Only a line with no
    /// wildcard opens one of these files with a secret.
    /// SATISFIES jail:missing-path-is-handled-by-its-kind
    /// SATISFIES tokens:secret-file-is-hidden-in-the-jail
    pub fn entries(&self, secrets: &BTreeSet<PathBuf>, host: &dyn Fn(&Path) -> Node) -> Vec<Entry> {
        let mut entries = Vec::new();
        for named in &self.named {
            let OnePlace { rule, place, .. } = named;
            let (opens, is_folder) = (rule.line.opens, rule.line.is_folder);
            let writes = opens && rule.list == List::Write;
            let is_created = !named.of_user && is_folder;
            // Nothing is closed at a missing path, except where the program creates it.
            let is_made = is_created && rule.list == List::Show;
            let is_void = !opens && !is_made && host(place) == Node::Missing;
            let kind = if is_folder { Node::Folder } else { Node::File };
            let behind = if writes || is_void {
                Role::Unopened
            } else {
                Role::Unwritable
            };
            let behind = (named.is_behind || is_void).then_some(behind);
            let Some(mut role) = behind.or_else(|| self.decide(place).role) else {
                continue;
            };
            match &mut role {
                Role::Masked { is_created: it, .. } => *it = is_created,
                Role::Writable if !writes => role = Role::Shown,
                Role::Writable if !named.of_user => role = Role::State(kind),
                Role::ReadOnly if named.follows => role = Role::Followed,
                _ => {}
            }
            let path = named.named.path.clone();
            entries.push(Entry { path, role });
        }
        let found = self.files.iter().flat_map(Rules::found);
        for path in found.filter(|path| !secrets.contains(*path) || self.hides(path)) {
            let node = host(path);
            let role = self.decide(path).role;
            // A line with a wildcard follows no link.
            // SATISFIES jail:links-stay-links
            let role = role.filter(|role| *role == Role::Shown || !matches!(node, Node::Link(_)));
            let path = path.clone();
            entries.extend(role.map(|role| Entry { path, role }));
        }
        entries
    }

    /// Each path of the configuration that is missing, so that nothing is closed there.
    /// SATISFIES jail:missing-path-is-handled-by-its-kind
    pub fn notes(&self, host: &dyn Fn(&Path) -> Node) -> Vec<String> {
        let closing = self
            .named
            .iter()
            .filter(|it| it.of_user && !it.rule.line.opens);
        let closing = closing.map(|it| &it.named);
        let missing = closing.filter(|it| behind_links(&it.path, host) == Node::Missing);
        let note = |it: &Named| {
            let (list, text) = (&it.list, printable(&it.text));
            format!("{list} holds {text}, which does not exist, so nothing is closed there")
        };
        missing.map(note).collect()
    }
}
