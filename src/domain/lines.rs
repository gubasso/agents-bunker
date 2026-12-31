//! The lines of the lists `show` and `write`, and what they decide for a path.
//!
//! A line that matches a path decides for everything below it too. So each line, in
//! the order of the list, takes the place of what the lines before it said there and
//! below, and the closest place above a path decides.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::{Path, PathBuf};

use ignore::gitignore::{Gitignore, GitignoreBuilder};

use super::layout::Role;
use super::text::is_path;

/// The folders that no search for a writable path enters.
pub const SKIPPED: [&str; 4] = [".git", "node_modules", "target", ".direnv"];

/// One line as the user writes it.
#[derive(Clone, Debug, Default)]
pub struct Line {
    /// The whole line.
    pub text: String,
    pub opens: bool,
    /// The line ends in `/`, so it names a folder.
    pub is_folder: bool,
    /// The place before the first part with a wildcard, with no `\`. It is empty for a
    /// line that matches at each depth.
    pub fixed: String,
    /// The other parts and their matcher, or nothing for a line that names one place.
    pub rest: Option<(String, Gitignore)>,
    /// The number of its file. A file comes after each one that it extends.
    pub file: usize,
}

impl Line {
    /// Reads a line, or says why it is outside the grammar.
    /// SATISFIES jail:user-extends-the-layout
    /// SATISFIES write-set:bad-pattern-stops-the-start
    pub fn read(text: &str) -> Result<Self, String> {
        // As in gitignore, a space at the end counts only after a `\` of its own.
        let mut line = text;
        while let Some(shorter) = line.strip_suffix(' ').filter(|it| !ends_open(it)) {
            line = shorter;
        }
        let closed = line.strip_prefix('!');
        let line = closed.unwrap_or(line);
        let body = line.strip_suffix('/').unwrap_or(line);
        if line.contains('\t') {
            return Err("it holds a tab".to_owned());
        }
        if body.is_empty() {
            return Err("it names no path, or the root itself".to_owned());
        }
        let parts: Vec<&str> = body.split('/').collect();
        let start = usize::from(is_path(line));
        for part in &parts[start..] {
            if ends_open(part) {
                let why = "nothing follows a `\\` in its part of the path";
                return Err(format!("{why}, so write `\\\\` for the character itself"));
            }
            match plain(part).as_deref() {
                Some("") => return Err("a part between two `/` is empty".to_owned()),
                Some(".") => return Err("it has a `.` part".to_owned()),
                Some("..") => return Err("it has a `..` part".to_owned()),
                None if part.contains("**") && *part != "**" => {
                    return Err("`**` must be a whole part of the path".to_owned());
                }
                _ => {}
            }
        }
        if start == 0 && parts.len() > 1 && parts[0] != "**" {
            let mark = closed.map_or("", |_| "!");
            return Err(format!(
                "a path needs a start, so write `{mark}~/{line}` for one place, or \
                 `{mark}**/{line}` for each depth"
            ));
        }
        let names = parts[start..].iter().map_while(|part| plain(part));
        let mut fixed: Vec<String> = parts[..start].iter().map(|it| (*it).to_owned()).collect();
        fixed.extend(names.filter(|_| start == 1));
        let rest = parts[fixed.len()..].join("/");
        let matcher = matcher(&rest, start == 1)?;
        Ok(Self {
            text: text.to_owned(),
            opens: closed.is_none(),
            is_folder: body != line,
            // The root itself has an empty name.
            fixed: match fixed.join("/") {
                root if root.is_empty() && start == 1 => "/".to_owned(),
                fixed => fixed,
            },
            rest: (!rest.is_empty()).then_some((rest, matcher)),
            file: 0,
        })
    }

    /// Tells whether the parts with a wildcard match a folder.
    pub fn names(&self, folder: &Path) -> bool {
        let rest = self.rest.as_ref();
        rest.is_some_and(|(_, matcher)| matcher.matched(folder, true).is_ignore())
    }
}

/// Tells whether a text ends in a `\` that has no character to escape.
fn ends_open(text: &str) -> bool {
    (text.len() - text.trim_end_matches('\\').len()) % 2 == 1
}

/// A part of a path with no `\`, or nothing for one with a wildcard.
fn plain(part: &str) -> Option<String> {
    let (mut name, mut letters) = (String::new(), part.chars());
    while let Some(letter) = letters.next() {
        match letter {
            '\\' => name.push(letters.next().unwrap_or(letter)),
            '*' | '?' | '[' => return None,
            _ => name.push(letter),
        }
    }
    Some(name)
}

/// The matcher of these parts, from a place or at each depth.
fn matcher(rest: &str, has_place: bool) -> Result<Gitignore, String> {
    if rest.contains(['{', '}']) && (rest.contains('[') || rest.contains("\\\\")) {
        let why = "a part with a wildcard holds a brace with `[` or `\\\\`";
        return Err(format!("{why}, so write `?` or `*` for the brace"));
    }
    // The matcher has `{a,b}` as one more wildcard, and gitignore has not.
    let rest = rest.replace("\\{", "{").replace("\\}", "}");
    let rest = rest.replace('{', "[{]").replace('}', "[}]");
    let start = if has_place { "/" } else { "**/" };
    let mut lines = GitignoreBuilder::new("/");
    lines.allow_unclosed_class(false);
    let added = lines.add_line(None, &format!("{start}{rest}"));
    let matcher = added.and_then(|lines| lines.build());
    matcher.map_err(|_| {
        "a `[` in it starts no valid `[...]`, so write `\\[` for the character itself".to_owned()
    })
}

/// One of the two lists.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum List {
    Show,
    Write,
}

/// A line at its place of the host.
#[derive(Clone, Debug)]
pub struct Rule {
    pub list: List,
    pub line: Line,
    /// The real place that the line names, or the folder before its wildcard.
    pub place: Option<PathBuf>,
}

impl Rule {
    /// The one place that the line names.
    pub fn named(&self) -> Option<&PathBuf> {
        self.place.as_ref().filter(|_| self.line.rest.is_none())
    }

    /// Tells whether a line with a wildcard matches a path that it reaches.
    fn matches(&self, path: &Path, is_folder: bool) -> bool {
        let below = self
            .place
            .as_ref()
            .map_or(path, |place| path.strip_prefix(place).unwrap_or(path));
        let is_match =
            |(_, matcher): &(String, Gitignore)| matcher.matched(below, is_folder).is_ignore();
        (is_folder || !self.line.is_folder) && self.line.rest.as_ref().is_some_and(is_match)
    }

    /// Tells whether this line closes a path, or a folder above it, for a file with this
    /// number, which extends the one of the line.
    /// SATISFIES jail:user-extends-the-layout
    pub fn closes_for(&self, file: usize, path: &Path) -> bool {
        let is_at = |it: &Path| self.named().is_some_and(|at| at == it) || self.matches(it, true);
        let is_before = self.list == List::Show && !self.line.opens && self.line.file < file;
        is_before && path.ancestors().any(is_at)
    }

    /// Tells whether the line can match an entry of a folder.
    fn reaches(&self, folder: &Path, is_inside: bool) -> bool {
        let Some((rest, _)) = &self.line.rest else {
            return false;
        };
        let is_near = |place: &PathBuf| {
            let most = place.components().count() + rest.split('/').count();
            folder.starts_with(place) && (rest.contains("**") || folder.components().count() < most)
        };
        self.place.as_ref().map_or(is_inside, is_near) && !self.skips(folder)
    }

    /// Tells whether the search of this line enters no such folder.
    fn skips(&self, folder: &Path) -> bool {
        let start = self.place.as_deref().unwrap_or_else(|| Path::new("/"));
        let mut below = folder.strip_prefix(start).into_iter().flatten();
        self.list == List::Write
            && self.line.opens
            && self.line.rest.is_some()
            && below.any(|name| SKIPPED.iter().any(|it| name == *it))
    }
}

/// Gives each entry of a folder, and whether it is a folder itself.
pub type Listing<'a> = dyn Fn(&Path) -> io::Result<Vec<(PathBuf, bool)>> + 'a;

/// The two lists of one file, with what each line decides.
#[derive(Clone)]
pub struct Rules {
    /// The file is the configuration.
    pub of_user: bool,
    /// The folders in which a line for each depth acts too.
    scope: Vec<PathBuf>,
    projects: Vec<PathBuf>,
    /// The lines of `write`, and then those of `show`.
    lines: Vec<Rule>,
    /// For each list, the places where a line decides, with the line.
    decided: [BTreeMap<PathBuf, usize>; 2],
    /// Each place that a line of `show` keeps read-only.
    pins: Vec<PathBuf>,
    /// Each folder that the search cannot see whole, so it is closed as a whole.
    pub unseen: Vec<(PathBuf, String)>,
}

fn depth(path: &Path) -> usize {
    path.components().count()
}

impl Rules {
    /// Finds what the lines match, and gives the rules of each file, where its lines and
    /// those of the files before it decide. `is_start` tells whether a search can start in
    /// a folder.
    /// SATISFIES jail:user-extends-the-layout
    pub fn new(
        of_user: bool,
        projects: Vec<PathBuf>,
        mut lines: Vec<Rule>,
        files: usize,
        list: &Listing<'_>,
        is_start: &dyn Fn(&Path) -> bool,
    ) -> Vec<Self> {
        lines.sort_by_key(|rule| (rule.list == List::Show, rule.line.file));
        let mut rules = Self {
            of_user,
            scope: projects.iter().filter(|_| of_user).cloned().collect(),
            projects,
            lines,
            decided: Default::default(),
            pins: Vec::new(),
            unseen: Vec::new(),
        };
        let mut found = rules.search(list, is_start);
        let numbered = rules.lines.iter().enumerate();
        found.extend(numbered.filter_map(|(number, rule)| Some((number, rule.named()?.clone()))));
        // A folder comes before each path in it.
        found.sort();
        let of_file = |own| {
            let mut rules = rules.clone();
            for (number, path) in &found {
                if rules.lines[*number].line.file <= own {
                    rules.apply(*number, path, &found);
                }
            }
            let found: BTreeSet<PathBuf> = rules.found().cloned().collect();
            rules.unseen.retain(|(folder, _)| found.contains(folder));
            rules
        };
        (0..files).map(of_file).collect()
    }

    /// Tells whether a line has no effect at a path. A line that opens for writing and
    /// starts outside the projects opens nothing in them.
    /// SATISFIES write-set:projects-are-read-only
    fn is_apart(&self, rule: &Rule, path: &Path) -> bool {
        let is_project = |path: &Path| self.projects.iter().any(|it| path.starts_with(it));
        let opens = rule.list == List::Write && rule.line.opens;
        opens && is_project(path) && rule.place.as_ref().is_some_and(|it| !is_project(it))
    }

    /// Each path that a line with a wildcard matches, with the number of the line.
    fn search(
        &mut self,
        list: &Listing<'_>,
        is_start: &dyn Fn(&Path) -> bool,
    ) -> Vec<(usize, PathBuf)> {
        let mut found = Vec::new();
        let opening = self.lines.iter().filter(|rule| rule.line.opens);
        let inside: BTreeSet<&PathBuf> =
            opening.filter_map(Rule::named).chain(&self.scope).collect();
        let places = self.lines.iter().filter_map(|rule| rule.place.as_ref());
        let starts: BTreeSet<&PathBuf> = places
            .chain(&self.scope)
            .filter(|it| is_start(it))
            .collect();
        // The search of a folder ends before the one of a start inside it.
        let starts = starts.into_iter().rev();
        let mut open: Vec<(PathBuf, bool)> = starts.map(|start| (start.clone(), false)).collect();
        let mut entered = BTreeSet::new();
        while let Some((folder, is_open)) = open.pop() {
            let is_inside = is_open || folder.ancestors().any(|it| inside.contains(&it.to_owned()));
            let lines = self.lines.iter().enumerate();
            let lines: Vec<_> = lines
                .filter(|(_, rule)| rule.reaches(&folder, is_inside))
                .collect();
            if lines.is_empty() || !entered.insert(folder.clone()) {
                continue;
            }
            let entries = match list(&folder) {
                Ok(entries) => entries,
                Err(why) => {
                    let closing = lines.iter().filter(|(_, rule)| !rule.line.opens);
                    found.extend(closing.map(|(number, _)| (*number, folder.clone())));
                    self.unseen.push((folder, why.to_string()));
                    continue;
                }
            };
            for (path, is_folder) in entries {
                let matching = lines.iter().filter(|(_, rule)| {
                    rule.matches(&path, is_folder) && !self.is_apart(rule, &path)
                });
                let mut is_open = is_inside;
                for (number, rule) in matching {
                    found.push((*number, path.clone()));
                    is_open |= rule.line.opens && rule.place.is_some();
                }
                if is_folder {
                    open.push((path, is_open));
                }
            }
        }
        found
    }

    /// Lets a line decide at a path and below it.
    fn apply(&mut self, number: usize, path: &PathBuf, found: &[(usize, PathBuf)]) {
        let rule = &self.lines[number];
        let is_closed = self.depth_of(path, rule.list, false).is_some();
        let is_unseen = rule.line.rest.is_some() && self.unseen.iter().any(|(it, _)| it == path);
        let known = self.closest(path, rule.list);
        if known.is_some_and(|(line, _)| line == number) || is_unseen && is_closed {
            return;
        }
        if rule.list == List::Show && rule.line.opens && rule.named().is_some() {
            let is_write = |line: usize| self.lines[line].list == List::Write;
            let is_written = found
                .iter()
                .any(|(line, place)| is_write(*line) && place == path);
            // A line that takes back an earlier one changes nothing for writing.
            if !(is_written || self.of_user && is_closed) {
                self.pins.push(path.clone());
            }
        }
        let below = self.decided[rule.list as usize].range(path.clone()..);
        let below = below.map(|(place, _)| place);
        let below = below.take_while(|place| place.starts_with(path));
        let below = below.filter(|place| !self.is_apart(rule, place));
        let below: Vec<PathBuf> = below.cloned().collect();
        let places = &mut self.decided[rule.list as usize];
        for place in below {
            places.remove(&place);
        }
        places.insert(path.clone(), number);
    }

    /// Each place where a line with a wildcard decides.
    pub fn found(&self) -> impl Iterator<Item = &PathBuf> {
        let decided = self.decided.iter().flatten();
        let of_search = decided.filter(|(_, line)| self.lines[**line].line.rest.is_some());
        of_search.map(|(place, _)| place)
    }

    /// Each place where this line decides.
    pub fn decided_by(&self, list: List, text: &str) -> impl Iterator<Item = &PathBuf> {
        let decided = self.decided[list as usize].iter();
        let of_line = decided.filter(move |(_, line)| self.lines[**line].line.text == text);
        of_line.map(|(place, _)| place)
    }

    /// Each place in which a line with no start acts, and no place inside another one.
    pub fn acting(&self) -> impl Iterator<Item = &PathBuf> {
        let is_open = |rule: &Rule| rule.line.opens && rule.place.is_some();
        let decided = self.decided.iter().flatten();
        let open = decided.filter(|(_, line)| is_open(&self.lines[**line]));
        let mut open: Vec<_> = open.map(|(place, _)| place).chain(&self.scope).collect();
        // A folder comes before each path in it.
        open.sort();
        open.dedup_by(|place, above| place.starts_with(above));
        open.into_iter()
    }

    /// The line that decides at a path, and the depth of its place.
    fn closest(&self, path: &Path, list: List) -> Option<(usize, usize)> {
        let places = &self.decided[list as usize];
        let line = |place: &Path| Some((*places.get(place)?, depth(place)));
        path.ancestors().find_map(line)
    }

    /// The depth of the place where a line of the list opens a path, or closes it.
    fn depth_of(&self, path: &Path, list: List, opens: bool) -> Option<usize> {
        let (line, depth) = self.closest(path, list)?;
        let rule = &self.lines[line];
        (rule.line.opens == opens && !self.is_apart(rule, path)).then_some(depth)
    }

    /// Tells whether a line closes a path. A line of the configuration, or of a file that
    /// extends the one of this line, opens a place that it names inside the closed folder.
    /// SATISFIES jail:user-extends-the-layout
    fn closes(&self, path: &Path, list: List, user: Option<&Self>) -> bool {
        let closest = self.closest(path, list);
        let Some((line, most)) = closest.filter(|(line, _)| !self.lines[*line].line.opens) else {
            return false;
        };
        let file = self.lines[line].line.file;
        let own = self.lines.iter().filter(|rule| rule.line.file > file);
        let user = user.filter(|_| !self.of_user);
        let mut opening = own.chain(user.into_iter().flat_map(|user| &user.lines));
        !opening.any(|rule| {
            let is_inside = |it: &PathBuf| path.starts_with(it) && depth(it) > most;
            let opens = rule.line.opens && (list == List::Show || rule.list == List::Write);
            opens && rule.named().is_some_and(is_inside)
        })
    }

    /// Tells whether a path stays read-only, because it is in a folder that this file closes.
    /// Only the file itself opens it there for writing, or a line of the configuration or
    /// of a file that extends this one, which names a place in that folder.
    /// SATISFIES jail:user-extends-the-layout
    fn keeps(&self, path: &Path, user: Option<&Self>) -> bool {
        let shown = &self.decided[List::Show as usize];
        let is_closing = |line: &usize| !self.lines[*line].line.opens;
        let closes = |it: &&Path| shown.get(*it).is_some_and(is_closing);
        let lines = user.into_iter().chain([self]).flat_map(|it| &it.lines);
        let writing = lines.filter(|it| it.list == List::Write && it.line.opens);
        let mut named = writing
            .filter_map(Rule::named)
            .filter(|it| path.starts_with(it));
        let is_open = self.of_user || self.depth_of(path, List::Write, true).is_some();
        let folder = path.ancestors().find(closes).filter(|_| !is_open);
        folder.is_some_and(|at| !named.any(|it| it.starts_with(at) && it != at))
    }

    /// Each place that a line with no wildcard opens.
    fn named(&self) -> impl Iterator<Item = &PathBuf> {
        let opening = self.lines.iter().filter(|rule| rule.line.opens);
        opening.filter_map(Rule::named)
    }

    /// The folders in which a hidden file can move with its folder. It has none where a
    /// line with a start or an inner slash closes it too, or where a later line can show
    /// it again.
    /// SATISFIES jail:read-only-inside-writable
    fn free(&self, path: &Path, user: Option<&Self>) -> Vec<PathBuf> {
        let (line, _) = self.closest(path, List::Show).unwrap_or_default();
        let closes_a_place = |rule: &Rule| {
            let rest = rule.line.rest.as_ref().filter(|_| rule.place.is_none());
            let is_name = rest.is_some_and(|(rest, _)| !rest.contains('/'));
            let is_here = rule.named().is_some_and(|it| it == path) || rule.matches(path, true);
            !rule.line.opens && !is_name && is_here
        };
        // Another file names a place inside another folder that this line hides.
        let is_hidden = |place: &Path| self.lines[line].matches(place, true);
        let mut named = user.into_iter().chain([self]).flat_map(Self::named);
        if self.lines.iter().any(closes_a_place)
            || self.lines[line..].iter().any(|it| it.line.opens)
            || named.any(|place| place.ancestors().skip(1).any(is_hidden))
        {
            return Vec::new();
        }
        self.named().chain(&self.scope).cloned().collect()
    }
}

/// What the lines of all files say about a path.
#[derive(Debug, Default)]
pub struct Decision {
    /// The role of the path in the layout.
    pub role: Option<Role>,
    /// A `!` line of `write` closes the path.
    pub is_closed: bool,
}

impl Decision {
    /// Reads each file by itself. A path is closed where one file closes it, except
    /// where a line of the configuration names a place inside a folder that a catalog
    /// file closes.
    /// SATISFIES jail:user-extends-the-layout
    pub fn new(files: &[Rules], path: &Path) -> Self {
        let user = files.iter().find(|file| file.of_user);
        let (mut hidden, mut is_closed, mut is_shown) = (None::<Vec<PathBuf>>, false, false);
        let (mut writable, mut pinned) = (None, None);
        for file in files {
            if file.closes(path, List::Show, user) {
                let mut free = file.free(path, user);
                free.retain(|it| hidden.as_ref().is_none_or(|known| known.contains(it)));
                hidden = Some(free);
            }
            is_closed |= file.closes(path, List::Write, user);
            is_shown |= file.depth_of(path, List::Show, true).is_some();
            writable = writable.max(file.depth_of(path, List::Write, true));
            let pins = file.pins.iter().filter(|place| path.starts_with(place));
            pinned = pinned.max(pins.map(|place| depth(place)).max());
        }
        writable = writable.filter(|_| !files.iter().any(|it| it.keeps(path, user)));
        let is_read_only = is_closed || pinned.is_some() && pinned >= writable;
        // Nobody writes at a path that a line of `write` closes, also after a rename.
        let hidden = hidden.map(|free| if is_closed { Vec::new() } else { free });
        let role = match (hidden, is_read_only, writable) {
            (Some(free), ..) => Some(Role::Masked {
                free,
                is_created: false,
            }),
            (None, true, None) if !is_shown => Some(Role::Unwritable),
            (None, true, _) => Some(Role::ReadOnly),
            (None, false, Some(_)) => Some(Role::Writable),
            (None, false, None) => is_shown.then_some(Role::Shown),
        };
        Self { role, is_closed }
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn rule_of(list: List, line: Line) -> Rule {
        let place = (!line.fixed.is_empty()).then(|| PathBuf::from(&line.fixed));
        Rule { list, line, place }
    }

    /// The entries of a folder, where only this path is there. One that ends in `/` is
    /// a folder.
    fn entries_of(path: &str, folder: &Path) -> Vec<(PathBuf, bool)> {
        let is_folder = |place: &Path| path.ends_with('/') || place != Path::new(path);
        let places = Path::new(path).ancestors();
        let inside = places.filter(|place| place.parent() == Some(folder));
        inside
            .map(|place| (place.to_owned(), is_folder(place)))
            .collect()
    }

    /// Tells whether a file is the configuration, with its `show` and its `write`.
    type File<'t> = (bool, &'t [&'t str], &'t [&'t str]);

    /// The role of a path, on a host with this path and no link.
    fn role(files: &[File<'_>], path: &str) -> Option<Role> {
        let rules = files.iter().flat_map(|&(of_user, show, write)| {
            let of = |list, texts: &[&str]| {
                let read =
                    |text: &&str| Line::read(text).unwrap_or_else(|why| panic!("{text}: {why}"));
                let rules = texts.iter().map(|text| rule_of(list, read(text)));
                rules.collect::<Vec<_>>()
            };
            let lines = [of(List::Show, show), of(List::Write, write)].concat();
            let scope = if of_user {
                vec!["/p".into()]
            } else {
                Vec::new()
            };
            Rules::new(
                of_user,
                scope,
                lines,
                1,
                &|folder| Ok(entries_of(path, folder)),
                &|_| true,
            )
        });
        Decision::new(&rules.collect::<Vec<_>>(), Path::new(path)).role
    }

    const HIDDEN: Option<Role> = Some(Role::Masked {
        free: Vec::new(),
        is_created: false,
    });

    /// VERIFIES jail:user-extends-the-layout
    #[test]
    fn the_last_line_that_matches_wins() {
        for (lines, paths) in [
            (
                &["/tool/", "!/tool/secrets"][..],
                &[
                    ("/tool/", true),
                    ("/tool/a", true),
                    ("/tool/secrets/", false),
                    ("/tool/secrets/k", false),
                ][..],
            ),
            (
                &["/tool/", "!/tool/secrets/", "/tool/secrets/public"],
                &[
                    ("/tool/a", true),
                    ("/tool/secrets/k", false),
                    ("/tool/secrets/public/", true),
                    ("/tool/secrets/public/x", true),
                ],
            ),
            (
                &["!/tool/secrets", "/tool/"],
                &[("/tool/secrets/", true), ("/tool/secrets/k", true)],
            ),
            (
                &["/tool/", "!*.key", "/tool/keys/"],
                &[
                    ("/tool/a.key", false),
                    ("/tool/d/a.key", false),
                    ("/tool/d.key/x", false),
                    ("/tool/keys/a.key", true),
                    ("/other", false),
                ],
            ),
            (
                &["/tool/*", "!/tool/a"],
                &[
                    ("/tool/a/", false),
                    ("/tool/b/", true),
                    ("/tool/b/c", true),
                    ("/tool/a/c", false),
                ],
            ),
        ] {
            let files: [File<'_>; 1] = [(true, lines, &[])];
            for (path, is_open) in paths {
                let found = role(&files, path);
                let shows = matches!(found, Some(Role::Shown | Role::ReadOnly));
                assert_eq!(shows, *is_open, "{lines:?} {path}: {found:?}");
            }
        }
    }

    /// VERIFIES jail:user-extends-the-layout
    #[test]
    fn a_path_is_closed_where_one_file_closes_it() {
        use Role::{ReadOnly, Unwritable, Writable};
        // The lists of a catalog file, those of the configuration, and the result.
        for (catalog, user, path, expected) in [
            (["/t/", ""], ["!/t/k", ""], "/t/k", HIDDEN),
            (["!/t/k", ""], ["/t/", ""], "/t/k", HIDDEN),
            // Only a place inside that a line names with no wildcard opens again.
            (["!/t/", ""], ["/t/a/run", ""], "/t/a/run", Some(ReadOnly)),
            (["!/t/", ""], ["/t/a/*", ""], "/t/a/run", HIDDEN),
            (["!/t/", ""], ["/t/", ""], "/t/a", HIDDEN),
            (["!/t/", ""], ["", "/t/a"], "/t/a", Some(Writable)),
            (["", "!/t/"], ["", "/t/a"], "/t/a", Some(Writable)),
            (["", "!/t/"], ["/t/a", ""], "/t/a", Some(ReadOnly)),
            // A line of `show` with no wildcard keeps its place read-only.
            (["/t/set", ""], ["", "/t/"], "/t/set", Some(ReadOnly)),
            (["/t/set", "/t/set"], ["", "/t/"], "/t/set", Some(Writable)),
            (["/t/s*", ""], ["", "/t/"], "/t/set", Some(Writable)),
            (["", "/t/"], ["/t/set", ""], "/t/set", Some(ReadOnly)),
            // The write set of a session obeys `write` too.
            (["", ""], ["", "!/p/run"], "/p/run", Some(Unwritable)),
            // A line for each depth acts in what its own file opens.
            (["!*.key", ""], ["/t/", ""], "/t/a.key", Some(ReadOnly)),
            (["/t/", ""], ["!*.key", ""], "/t/a.key", Some(ReadOnly)),
            (["", ""], ["!*.key", ""], "/p/a/a.key", None),
            (["", ""], ["*.md", ""], "/q/a.md", None),
            (["/t/", ""], ["", ""], "/t/a", Some(ReadOnly)),
            // This folder cannot move to the place that the configuration opens.
            (
                ["!*.key", "/t/"],
                ["/t/b/s.key/x", ""],
                "/t/a/s.key",
                HIDDEN,
            ),
        ] {
            let lines = |lists: [&'static str; 2]| {
                lists.map(|it| if it.is_empty() { vec![] } else { vec![it] })
            };
            let (of_user, of_catalog) = (lines(user), lines(catalog));
            let files: [File<'_>; 2] = [
                (true, &of_user[0], &of_user[1]),
                (false, &of_catalog[0], &of_catalog[1]),
            ];
            let mut found = role(&files, path);
            if path == "/p/a/a.key" {
                // This one can move in the folder of the projects.
                let Some(Role::Masked { free, .. }) = &found else {
                    panic!("{found:?}");
                };
                assert_eq!(free, &[PathBuf::from("/p")]);
                found = None;
            }
            assert_eq!(found, expected, "{catalog:?} {user:?} {path}");
        }
        // A line that takes a `!` line back changes nothing for writing.
        let files: [File<'_>; 1] = [(true, &["!/p/t/", "/p/t/a"], &["/p/"])];
        assert_eq!(role(&files, "/p/t/a"), Some(Writable));
    }

    /// VERIFIES jail:user-extends-the-layout
    /// VERIFIES write-set:patterns-open-more-folders
    #[test]
    fn each_form_of_a_line_matches_its_paths() {
        for (line, matches, others) in [
            ("/t/*.md", &["/t/a.md"][..], &["/t/a.txt", "/t/b/a.md"][..]),
            ("/t/?/x", &["/t/a/x"], &["/t/ab/x"]),
            ("/t/[ab]", &["/t/a", "/t/b/"], &["/t/c", "/t/ab"]),
            ("/t/[!a]", &["/t/b"], &["/t/a"]),
            ("/t/**/x", &["/t/x", "/t/a/x", "/t/a/b/x"], &["/t/ax"]),
            ("/t/*/", &["/t/a/"], &["/t/a"]),
            // A letter after a `\\` is no wildcard, with a start or with none.
            ("/t/x\\*y", &["/t/x*y"], &["/t/xay"]),
            ("x\\*y", &["/p/a/x*y"], &["/p/a/xay"]),
            // A `\\` or a letter with no meaning in gitignore matches itself.
            ("/t/\\*", &["/t/*"], &["/t/a"]),
            ("/t/{a,b}*", &["/t/{a,b}c"], &["/t/a", "/t/bc"]),
            ("/t/\\{a*", &["/t/{ab"], &["/t/ab"]),
            ("/t/#*", &["/t/#a"], &["/t/a"]),
            ("/t/a\\ ", &["/t/a "], &["/t/a"]),
            ("/t/a  ", &["/t/a"], &["/t/a  "]),
        ] {
            let of_line = [line];
            let files: [File<'_>; 1] = [(true, &of_line, &[])];
            for path in matches {
                assert!(role(&files, path).is_some(), "{line} {path}");
            }
            for path in others {
                assert_eq!(role(&files, path), None, "{line} {path}");
            }
        }
        // The search for a writable path leaves these folders out.
        let files: [File<'_>; 1] = [(true, &[], &["/t/**/x"])];
        assert_eq!(role(&files, "/t/a/x"), Some(Role::Writable));
        for name in SKIPPED {
            assert_eq!(role(&files, &format!("/t/{name}/x")), None, "{name}");
        }
    }

    /// VERIFIES write-set:bad-pattern-stops-the-start
    #[test]
    fn a_line_outside_the_grammar_is_refused() {
        for (line, why) in [
            ("", "no path"),
            ("!", "no path"),
            ("/", "the root"),
            ("!/", "the root"),
            ("docs/a.key", "needs a start"),
            ("~/a\tb", "a tab"),
            ("~/a//b", "is empty"),
            ("~/a/./b", "a `.` part"),
            ("!~/a/../b", "a `..` part"),
            ("~/a/\\../b", "a `..` part"),
            ("~/a**/b", "`**`"),
            ("~/[a", "write `\\[` for"),
            ("!*[z-a]", "write `\\[` for"),
            ("!~/a/x\\", "write `\\\\` for"),
            ("!~/a/d\\/", "write `\\\\` for"),
            ("!~/a/d\\/f", "write `\\\\` for"),
            ("!x\\", "write `\\\\` for"),
            ("!~/t/[{]*", "write `?` or `*` for the brace"),
            ("!{a}[b]", "write `?` or `*` for the brace"),
            ("~/a\\\\{b*", "write `?` or `*` for the brace"),
        ] {
            let found = Line::read(line)
                .err()
                .unwrap_or_else(|| panic!("{line:?} passes"));
            assert!(found.contains(why), "{line:?}: {found}");
        }
    }

    /// VERIFIES jail:user-extends-the-layout
    #[test]
    fn a_letter_after_a_backslash_is_no_wildcard() {
        for (line, place) in [
            ("~/a/x\\*y", "~/a/x*y"),
            // Only a space with a `\\` of its own counts at the end.
            ("~/a/x  ", "~/a/x"),
            ("!~/a/x\\\\ ", "~/a/x\\"),
            ("!~/a/x\\  ", "~/a/x "),
            ("!~/a/x\\\\\\ ", "~/a/x\\ "),
        ] {
            let found = Line::read(line).expect(line);
            assert!(
                found.fixed == place && found.rest.is_none(),
                "{line:?}: {found:?}"
            );
        }
    }

    /// The home folder itself has no name below its start.
    #[test]
    fn a_line_of_the_home_folder_opens_it() {
        let line = Line::read("~/").expect("a line");
        assert!(line.fixed == "~" && line.rest.is_none());
        assert!(role(&[(true, &[], &[]), (false, &["/h/"], &[])], "/a").is_none());
    }

    proptest! {
        /// VERIFIES write-set:bad-pattern-stops-the-start
        #[test]
        fn a_random_line_never_stops_the_reader(
            line in "!?(~/|/|\\$A/|\\*\\*/)?[ab*?!/.{},\\\\\\[\\] \u{e9}\\^-]{0,12}/?",
            path in "/[ab]{1,2}(/[ab.\u{e9}]{1,3}){0,3}",
        ) {
            if let Ok(line) = Line::read(&line) {
                let lines = vec![rule_of(List::Show, line)];
                let list = |folder: &Path| Ok(entries_of(&path, folder));
                let rules = Rules::new(true, vec!["/".into()], lines, 1, &list, &|_| true);
                Decision::new(&rules, Path::new(&path));
            }
        }
    }
}
