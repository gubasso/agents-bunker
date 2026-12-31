//! What a session writes, and what stays closed in it.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use super::{Paths, SYSTEM};
use crate::adapters::git::is_own;
use crate::domain::commondir::{OWN, line_against};
use crate::domain::layout::{Entry, Host, Node, Role, broken_link, real, real_place};
use crate::domain::lines::{List, SKIPPED};
use crate::error::AppError;
use crate::services::folders::DATA;
use crate::services::lists::place;
use crate::services::session::{STATE, end_of, joined, shown};

/// What a session writes because of its start folder.
#[derive(Default)]
struct WriteSet {
    /// The start folder and the places of its repository.
    places: Vec<PathBuf>,
    /// The folder around the main checkout, which takes new entries.
    beside: Option<PathBuf>,
    /// Each entry of that folder that stays read-only.
    closed: Vec<PathBuf>,
    notes: Vec<String>,
}

impl WriteSet {
    fn entries(&self) -> impl Iterator<Item = Entry> {
        let entry = |role: Role| {
            move |path: &PathBuf| Entry {
                path: path.clone(),
                role: role.clone(),
            }
        };
        let open = self.places.iter().chain(&self.beside);
        let open = open.map(entry(Role::Writable));
        open.chain(self.closed.iter().map(entry(Role::ReadOnly)))
    }
}

/// Tells whether a place is the entry of a linked worktree in its git folder.
fn is_entry(place: &Path, host: &Host<'_>) -> bool {
    let is_listed = place.parent().is_some_and(|it| it.ends_with("worktrees"));
    is_listed && host(&place.join("gitdir")) != Node::Missing
}

impl Paths<'_> {
    /// The paths of the program and those of the lists, for a session that starts in
    /// this folder. What the program hides or protects wins over each line. `new`
    /// gets each path that the program creates and the session only reads.
    /// SATISFIES jail:missing-path-is-handled-by-its-kind
    /// SATISFIES jail:user-extends-the-layout
    pub(in crate::services::session) fn all(
        &mut self,
        start: &Path,
        new: &mut Vec<(PathBuf, Node)>,
    ) -> Result<Vec<Entry>, AppError> {
        self.judge_start(start)?;
        let node = |path: &Path| self.node(path);
        let end = |entry: &Entry| real(&entry.path, true, &node).0;
        let is_hidden = |entry: &&mut Entry| {
            let is_shown = matches!(
                entry.role,
                Role::ReadOnly
                    | Role::Followed
                    | Role::Writable
                    | Role::Moved
                    | Role::Protected
                    | Role::Projects
                    | Role::Configuration
                    | Role::ConfigurationFolder
                    | Role::Git
                    | Role::NameServers
                    | Role::Sealed
            );
            is_shown && self.lists.hides(&end(entry))
        };
        // A hidden path opens nothing, but it still stays in its place.
        let mut entries = self.entries.clone();
        for entry in entries.iter_mut().filter(is_hidden) {
            // The program creates a missing folder of `jail.protected`, also a hidden one.
            // SATISFIES jail:read-only-inside-writable
            let is_missing = node(&end(entry)) == Node::Missing;
            let (free, is_created) = (Vec::new(), entry.role == Role::Protected);
            let role = is_missing.then_some(Role::Masked { free, is_created });
            (entry.path, entry.role) = (end(entry), role.unwrap_or(Role::Unwritable));
        }
        let git = self.context.folder.with_file_name("git");
        let own = [&self.context.folder, &git];
        let mut kept: BTreeSet<PathBuf> = own.map(|it| real(it, true, &node).0).into();
        let protected = self.entries.iter().filter(|it| it.role == Role::Protected);
        kept.extend(protected.map(&end));
        let mut set = self.write_set(start, &kept);
        // An agent file opens a login that no agent can hide.
        let logins = entries.iter_mut().filter(|it| it.role == Role::Writable);
        let logins = logins.filter(|it| self.is_kept(&end(it), &kept));
        logins.for_each(|it| it.role = Role::Followed);
        let is_secret = |entry: &&Entry| matches!(entry.role, Role::Secret | Role::Login);
        let secrets = self.entries.iter().filter(is_secret).map(&end).collect();
        let writes = |role: &Role| matches!(role, Role::Writable | Role::State(_));
        // SATISFIES agents:token-variable-is-handed-over
        let is_empty = |place: &Path| {
            let is_own = |it: &Entry| self.folders.places.contains_key(&it.path);
            let mut empty = self.entries.iter().filter(|it| it.role == Role::Sealed);
            empty.any(|it| is_own(it) && place.starts_with(&it.path))
        };
        for mut entry in self.lists.entries(&secrets, &node) {
            let (place, found) = real(&entry.path, true, &node);
            let is_missing = found == Node::Missing;
            // SATISFIES agents:needed-login-is-an-accepted-risk
            let is_login = is_missing && writes(&entry.role) && self.logins.contains(&place);
            if is_login || is_empty(&place) {
                continue;
            }
            let is_open = match entry.role {
                // A path that is needed and missing stops the start, also here.
                Role::Writable => !is_missing,
                Role::State(_) => !is_missing || broken_link(&entry.path, &node).is_none(),
                _ => false,
            };
            if is_open && self.is_kept(&place, &kept) {
                if let (Role::State(kind), true) = (entry.role, is_missing) {
                    new.push((place, kind));
                }
                entry.role = Role::Followed;
            }
            entries.push(entry);
        }
        // SATISFIES write-set:patterns-open-more-folders
        let is_open = |it: &PathBuf| self.opens(it) && self.is_free(it, &kept);
        let of_projects = entries.iter_mut().filter(|it| it.role == Role::Projects);
        of_projects
            .filter(|it| set.beside.as_ref() == Some(&end(it)) || is_open(&end(it)))
            .for_each(|it| it.role = Role::Writable);
        // A guarded path comes last, so each other reason to close it counts first.
        let projects = self.projects.iter().map(|it| end_of(self.context, it));
        let projects: Vec<PathBuf> = projects.collect();
        let is_project =
            |it: &PathBuf| projects.iter().any(|top| it.starts_with(top)) && self.opens(it);
        let open = entries.iter().filter(|it| writes(&it.role));
        let open = open.map(&end).filter(is_project);
        // Inside a checkout, only a line opens a nested repository.
        let top = set.places.iter().filter(|it| start.starts_with(it)).min();
        let open = open.chain(top.filter(|it| *it == start).cloned());
        let checkouts = self.checkouts(open.collect(), &set.places, &kept);
        entries.extend(set.entries());
        entries.extend(self.guards(checkouts, &set.places, &mut set.notes)?);
        for text in [STATE, DATA] {
            let own = real(&place(self.context, text)?.unwrap_or_default(), true, &node).0;
            let stays = |end: &Path| {
                !end.starts_with(&own) || end == own || self.folders.around(end).is_some()
            };
            new.retain(|(path, _)| stays(path));
            entries.retain(|entry| stays(&end(entry)));
        }
        self.notes.extend(set.notes);
        // SATISFIES jail:links-stay-links
        let behind = self.lists.behind.iter().filter(|(place, list, _)| {
            let is_in = |it: &PathBuf| place.starts_with(it);
            let writes = self.opens(place) || set.places.iter().any(is_in);
            match list {
                List::Write => !(writes && self.is_free(place, &kept)),
                List::Show => !self.shows(place) && !SYSTEM.iter().any(|it| place.starts_with(it)),
            }
        });
        let behind: Vec<String> = behind.map(|(.., note)| note.clone()).collect();
        self.notes.extend(behind);
        Ok(entries)
    }

    /// Tells whether one of the folders `kept` keeps a place read-only. A place of the
    /// program itself below such a folder is the exception, so the closest one decides.
    /// SATISFIES jail:read-only-inside-writable
    fn is_kept(&self, place: &Path, kept: &BTreeSet<PathBuf>) -> bool {
        let is_own = |it: &Path| self.folders.places.contains_key(it);
        let mut above = place.ancestors();
        let above = above.find(|it| kept.contains(*it) || is_own(it));
        above.is_some_and(|it| kept.contains(it))
    }

    /// Tells whether no line and no folder of `kept` closes a place.
    fn is_free(&self, place: &Path, kept: &BTreeSet<PathBuf>) -> bool {
        let decision = self.lists.decide(place);
        let is_hidden = matches!(decision.role, Some(Role::Masked { .. }));
        !(decision.is_closed || is_hidden || self.is_kept(place, kept))
    }

    /// Tells whether a line opens a real place for writing.
    pub(super) fn opens(&self, place: &Path) -> bool {
        self.lists.decide(place).role == Some(Role::Writable)
    }

    /// Tells whether a real place is strictly inside the projects.
    /// SATISFIES write-set:git-folders-stay-inside-the-projects
    fn is_in_projects(&self, place: &Path) -> bool {
        let projects = self.projects.iter().map(|it| end_of(self.context, it));
        let mut around = projects.filter(|it| place.starts_with(it)).peekable();
        around.peek().is_some() && around.all(|it| it != place)
    }

    /// Tells whether the projects or a line show a place.
    fn shows(&self, place: &Path) -> bool {
        let mut projects = self.projects.iter().map(|it| end_of(self.context, it));
        match self.lists.decide(place).role {
            Some(Role::Masked { .. }) => false,
            Some(Role::Shown | Role::ReadOnly | Role::Writable) => true,
            _ => projects.any(|it| place.starts_with(it)),
        }
    }

    /// Refuses a start in a folder that neither the projects nor a list shows.
    /// SATISFIES write-set:start-folder-is-inside-the-projects
    fn judge_start(&self, start: &Path) -> Result<(), AppError> {
        if self.shows(start) {
            return Ok(());
        }
        Err(AppError::Jail {
            message: format!(
                "a session does not see its start folder {}, because the folder is outside \
                 `jail.projects` or a `!` line hides it",
                shown(start)
            ),
            next: "start in a folder of the projects, or open this folder in the configuration \
                with `jail.show` or `jail.write`"
                .to_owned(),
        })
    }

    /// The places that this session writes because of its start folder. None of them is
    /// in a folder of `kept`.
    /// SATISFIES write-set:session-writes-its-repository
    /// SATISFIES write-set:session-writes-its-folder
    fn write_set(&self, start: &Path, kept: &BTreeSet<PathBuf>) -> WriteSet {
        let mut set = WriteSet::default();
        if !self.is_in_projects(start) {
            return set;
        }
        let is_free = |place: &Path| self.is_free(place, kept);
        // The start stopped already where the host has no git.
        let repository = self.context.git.repository(start, &self.projects);
        let repository = repository.unwrap_or_default().unwrap_or_default();
        set.places = repository.places;
        set.places.push(start.to_owned());
        set.places
            .retain(|place| self.is_in_projects(place) && is_free(place));
        set.notes.extend(repository.one_sided.map(|(link, place)| {
            format!(
                "{} leads to {}, which does not name it back, so the session can write there only \
                 where a line of `jail.write` opens it. \
                 If you moved a worktree, make sure that this is the right repository, and then \
                 run `git worktree repair` in the worktree",
                shown(&link),
                shown(&place)
            )
        }));

        // SATISFIES write-set:sibling-worktree-can-be-created
        let main = repository.main;
        let is_main = self.node(&main.join(".git")) != Node::Missing && self.is_in_projects(&main);
        let beside = main.parent().filter(|it| is_main && is_free(it));
        // Where the entries are not known, none of them can stay closed.
        let entries = beside.and_then(|it| Some((it, self.context.files.entries(it).ok()?)));
        if let Some((beside, entries)) = entries {
            let paths = joined(beside, entries).into_iter().map(|(path, _)| path);
            let is_closed = |path: &PathBuf| {
                let is_link = matches!(self.node(path), Node::Link(_));
                !(is_link || self.opens(path) || set.places.contains(path))
            };
            set.closed = paths.filter(is_closed).collect();
            set.beside = Some(beside.to_owned());
        }
        set
    }

    /// These places, and each first checkout or bare repository with a linked worktree
    /// below an open folder.
    /// The session cannot write in a closed folder, so the search skips it.
    /// SATISFIES write-set:git-hooks-stay-protected
    fn checkouts(
        &self,
        mut open: Vec<PathBuf>,
        places: &[PathBuf],
        kept: &BTreeSet<PathBuf>,
    ) -> BTreeSet<PathBuf> {
        // An open `.git` belongs to the checkout around it.
        let git = open.iter().filter(|it| it.ends_with(".git"));
        let git = git.filter_map(|it| it.parent()).map(Path::to_owned);
        let mut found: BTreeSet<PathBuf> = places.iter().cloned().chain(git).collect();
        let mut seen = BTreeSet::new();
        while let Some(folder) = open.pop() {
            if !seen.insert(folder.clone()) || !self.is_free(&folder, kept) {
                continue;
            }
            let mut entries = self.context.files.entries(&folder).unwrap_or_default();
            let holds = |it: &str| entries.iter().any(|(name, _)| name == it);
            if holds(".git") || holds("HEAD") && holds("worktrees") {
                found.insert(folder.clone());
                // The other projects are in a folder of the projects, also where it is a
                // repository itself.
                if self.is_in_projects(&folder) {
                    continue;
                }
            }
            entries.retain(|(name, is_folder)| *is_folder && !SKIPPED.iter().any(|it| name == it));
            open.extend(joined(&folder, entries).into_iter().map(|(path, _)| path));
        }
        found
    }

    /// The hooks, the configuration, and the listed files of these checkouts. `notes` gets
    /// each one that a link leads away, and one line on each repository with no protected
    /// `commondir`. It names the one of the start folder, which is in `places`, first.
    /// SATISFIES write-set:git-hooks-stay-protected
    /// SATISFIES write-set:protected-files-join-the-guard
    fn guards(
        &self,
        checkouts: BTreeSet<PathBuf>,
        places: &[PathBuf],
        notes: &mut Vec<String>,
    ) -> Result<Vec<Entry>, AppError> {
        let node = |path: &Path| self.node(path);
        let (mut paths, mut entries, mut open) = (BTreeSet::new(), Vec::new(), BTreeMap::new());
        for top in checkouts {
            let link = top.join(".git");
            let git = match node(&link) {
                Node::File => {
                    let text = self.context.files.line(&link);
                    let name = text.as_deref().and_then(|it| it.strip_prefix("gitdir:"));
                    let place = name.map(|it| top.join(it.trim_start()));
                    place.and_then(|it| real_place(&it, &self.projects, &node))
                }
                Node::Missing => {
                    let is_bare = ["HEAD", "worktrees"].map(|it| node(&top.join(it)));
                    (!is_bare.contains(&Node::Missing)).then(|| top.clone())
                }
                _ => Some(link.clone()),
            };
            let entry = git.as_deref().filter(|it| is_entry(it, &node));
            // Git could not remove a linked worktree with a closed file.
            if entry.is_none() && node(&link) != Node::Missing {
                let listed = self.guarded.iter();
                paths.extend(listed.map(|name| (top.join(name), false, None)));
            }
            let git = entry
                .and_then(|it| it.ancestors().nth(2))
                .or(git.as_deref());
            if let Some(git) = git.filter(|it| node(it) != Node::Missing) {
                paths.extend([
                    (git.join("hooks"), true, None),
                    (git.join("config"), false, None),
                    (git.join("config.worktree"), true, Some("")),
                ]);
                if real(git, false, &node) == (git.to_owned(), Node::Folder) {
                    let (config, common) = (git.join("config"), git.join("commondir"));
                    let content = |it: &Path| self.context.files.content(&self.folders.real(it));
                    let found = content(&config).map(|text| line_against(&text));
                    let config = shown(&config);
                    // No value of the line, because an address can hold a token.
                    let cause = |(_, number): (bool, usize)| {
                        format!(
                            "line {number} of {config} has a key `worktree`, a `bare` that is not \
                             plainly `false`, an include, a `]` in a name, a text behind a header, \
                             a last backslash, or no form of git"
                        )
                    };
                    let unread = || Some(format!("the program cannot read {config}"));
                    let why = found.map_or_else(unread, |found| found.map(cause));
                    let is_there = node(&common) != Node::Missing;
                    if is_there && (why.is_some() || !is_own(|| content(&common))) {
                        let message = format!("{} can mislead git", shown(&common));
                        let nothing = why.map(|why| format!("none: {why}. Change it on the host"));
                        let then = nothing.as_deref().unwrap_or("the right one");
                        let next = format!("delete it. The next start creates {then}");
                        return Err(AppError::Refused { message, next });
                    }
                    // The rule protects no git folder of a submodule.
                    let mut above = git.ancestors().filter(|it| it.ends_with("modules"));
                    let is_inner = above.any(|it| node(&it.with_file_name("HEAD")) == Node::File);
                    let is_silent = is_inner || found.flatten().is_some_and(|it| it.0);
                    let key = (!places.contains(&top), common.clone());
                    match why {
                        None => drop(paths.insert((common, true, Some(OWN)))),
                        Some(why) if !is_silent => drop(open.insert(key, why)),
                        Some(_) => {}
                    }
                    let (path, role) = (git.to_owned(), Role::GitFolder);
                    entries.push(Entry { path, role });
                }
            }
        }
        if let Some(((_, common), why)) = open.first_key_value() {
            let (common, others) = (shown(common), open.len() - 1);
            notes.push(format!(
                "a session can create {common} and mislead git on the host, because {why}. The \
                 number of other such repositories is {others}"
            ));
        }
        for (path, is_created, text) in paths {
            let (end, found) = real(&path, false, &node);
            if end != path || matches!(found, Node::Link(_)) {
                notes.push(format!(
                    "the path {} has a symbolic link in it, so the session can change what \
                     stands there",
                    shown(&path)
                ));
            } else if is_created || found != Node::Missing {
                let role = Role::Guarded(text);
                entries.push(Entry { path, role });
            }
        }
        Ok(entries)
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;

    use proptest::prelude::*;

    use super::*;
    use crate::adapters::files::fake::FakeFiles;
    use crate::adapters::files::{Files as _, HostFiles};
    use crate::adapters::git::fake::FakeGit;
    use crate::adapters::git::{HostGit, Repository};
    use crate::domain::layout::{Argument, Layout, Refusal};
    use crate::services::session::fake::{FOLDER, FOO, Home, laid_out, start_in, user};

    /// The option of the closest bind mount around a path.
    fn bound<'l>(layout: &'l Layout, path: &str) -> Option<&'l str> {
        let binds = layout.arguments.windows(3).filter_map(|it| match it {
            [
                Argument::Text(option),
                Argument::Open(_),
                Argument::Text(place),
            ] => Path::new(path)
                .starts_with(place)
                .then_some((place.len(), option.to_str()?)),
            _ => None,
        });
        Some(binds.max_by_key(|(depth, _)| *depth)?.1)
    }

    /// VERIFIES write-set:git-hooks-stay-protected
    #[test]
    fn each_main_checkout_keeps_its_hooks() {
        let opens = "[jail]\nwrite = [\"~/Projects/*.ws/\"]\n";
        // The start folder, the other places of its repository, and the git folder.
        for (config, start, places, git) in [
            ("", "target/foo", &[][..], "target/foo/.git"),
            ("", "a@fix", &["a", "a/.git"], "a/.git"),
            ("", "h", &["h/.bare", "h/main"], "h/.bare"),
            ("", "h/main", &["h/.bare"], "h/.bare"),
            (opens, "a", &["a/.git"], "b.ws/deep/er/b/.git"),
            (opens, "a", &["a/.git"], "b.ws/shared.git"),
        ] {
            let inside = |path: &str| format!("/h/Projects/{path}");
            let files = user(config)
                .with(&inside("target/foo/.git/config"), "")
                .with(&inside("a/.git/config"), "")
                .with(&inside("a/.git/worktrees/fix/gitdir"), "")
                .with(&inside("a@fix/.git"), "gitdir: ../a/.git/worktrees/fix")
                .with(&inside("h/.git"), "gitdir: ./.bare")
                .with(&inside("h/.bare/config"), "")
                .with(&inside("h/.bare/worktrees/main/gitdir"), "")
                .with(&inside("h/main/.git"), "gitdir: ../.bare/worktrees/main")
                .with(&inside("b.ws/deep/er/b/.git/config"), "")
                .with(&inside("b.ws/shared.git/HEAD"), "")
                .with(&inside("b.ws/shared.git/config"), "")
                .with(&inside("b.ws/shared.git/worktrees/x/gitdir"), "");
            let repository = Repository {
                main: inside(places.first().unwrap_or(&start)).into(),
                places: places.iter().map(|it| inside(it).into()).collect(),
                ..Repository::default()
            };
            let start = PathBuf::from(inside(start));
            let git_of = FakeGit(Some(repository));
            let (layout, notes) = laid_out(&files, &git_of, Path::new("/h"), &start);
            let layout = layout.expect("a layout");
            for (name, option) in [
                ("hooks/new", "--ro-bind-fd"),
                ("config", "--ro-bind-fd"),
                ("index", "--bind-fd"),
            ] {
                let path = inside(&format!("{git}/{name}"));
                assert_eq!(bound(&layout, &path), Some(option), "{start:?} {path}");
            }
            let hooks = PathBuf::from(inside(&format!("{git}/hooks")));
            let config = PathBuf::from(inside(&format!("{git}/config.worktree")));
            assert!(layout.git.contains(&(hooks, None)), "{start:?}");
            assert!(layout.git.contains(&(config, Some(""))), "{start:?}");
            let folder = Argument::Open(inside(git).into());
            assert!(layout.arguments.contains(&folder), "{start:?}");
            assert!(notes.is_empty(), "{notes:?}");
        }
    }

    /// VERIFIES write-set:git-hooks-stay-protected
    #[test]
    fn a_nested_repository_is_guarded_where_a_line_opens_it() {
        let (inner, below) = ("~/Projects/foo/in/", "~/Projects/foo/sub/");
        let git = "~/Projects/foo/in/.git/";
        // The line, the start, a repository, and whether its hooks are closed.
        for (line, start, repository, is_guarded) in [
            ("", "foo", "foo/in", false),
            ("", "foo/sub", "foo/sub/in", false),
            ("", "foo@fix", "foo/in", false),
            (inner, "foo", "foo/in", true),
            (inner, "foo/sub", "foo/in", true),
            (inner, "foo", "foo/sub/in", false),
            (inner, "foo@fix", "foo/in", true),
            (git, "foo", "foo/in", true),
            (below, "foo", "foo/sub/in", true),
            (below, "foo@fix", "foo/sub/in", true),
            // The start folder is in no repository itself.
            ("", "ws", "ws/deep/b", true),
        ] {
            let inside = |path: &str| format!("/h/Projects/{path}");
            let files = user(&format!("[jail]\nwrite = [\"{line}\"]\n").replace("\"\"", ""))
                .with(&inside("foo/.git/config"), "")
                .with(&inside("foo/.git/worktrees/fix/gitdir"), "")
                .with(&inside("foo@fix/.git"), "gitdir: ../foo/.git/worktrees/fix")
                .with(&inside("foo/in/.git/config"), "")
                .with(&inside("foo/sub/in/.git/config"), "")
                .with(&inside("ws/deep/b/.git/config"), "");
            let git = FakeGit(start.starts_with("foo").then(|| {
                Repository {
                    main: inside("foo").into(),
                    places: ["foo", "foo/.git", "foo@fix"]
                        .map(|it| inside(it).into())
                        .into(),
                    ..Repository::default()
                }
            }));
            let start = PathBuf::from(inside(start));
            let (layout, _) = laid_out(&files, &git, Path::new("/h"), &start);
            let layout = layout.expect("a layout");
            let closed = if is_guarded {
                "--ro-bind-fd"
            } else {
                "--bind-fd"
            };
            for (name, option) in [
                ("hooks/new", closed),
                ("config", closed),
                ("index", "--bind-fd"),
            ] {
                let path = inside(&format!("{repository}/.git/{name}"));
                assert_eq!(
                    bound(&layout, &path),
                    Some(option),
                    "{line} {start:?} {path}"
                );
            }
        }
    }

    /// VERIFIES write-set:session-writes-its-repository
    #[test]
    fn a_place_that_names_no_checkout_back_has_a_note() {
        for (write, option) in [("", "--ro-bind-fd"), ("\"~/Projects/bar/\"", "--bind-fd")] {
            let (link, place) = ("/h/Projects/foo/.git", "/h/Projects/bar/.git");
            let files = user(&format!("[jail]\nwrite = [{write}]\n"))
                .with(link, "gitdir: ../bar/.git")
                .with("/h/Projects/bar/.git/config", "");
            let git = FakeGit(Some(Repository {
                main: FOO.into(),
                one_sided: Some((link.into(), place.into())),
                ..Repository::default()
            }));
            let (layout, notes) = laid_out(&files, &git, Path::new("/h"), Path::new(FOO));
            let layout = layout.expect("a layout");
            assert_eq!(bound(&layout, &format!("{place}/index")), Some(option));
            let names = |it: &String| {
                [link, place, "only where a line of `jail.write` opens it"]
                    .iter()
                    .all(|text| it.contains(text))
            };
            assert!(notes.iter().any(names), "{write}: {notes:?}");
        }
    }

    /// VERIFIES write-set:patterns-open-more-folders
    /// VERIFIES write-set:projects-are-read-only
    /// VERIFIES write-set:git-hooks-stay-protected
    #[test]
    fn a_line_opens_the_projects_from_each_start() {
        const RO: &str = "--ro-bind-fd";
        const RW: &str = "--bind-fd";
        for (line, option) in [
            ("\"~/Projects/\"", RW),
            // A line that starts above the projects has no effect in them.
            ("\"~/Projects/\", \"~/\", \"~/**/bar/\"", RW),
            ("\"~/\"", RO),
            ("\"~/*/\"", RO),
            ("\"~/**/bar/\", \"~/Projects/g/\"", RO),
        ] {
            for (start, is_repository) in [
                ("/foo", true),
                ("/g/deep", true),
                ("/notes", false),
                ("", false),
            ] {
                let files = format!(
                    "[jail]\nprojects = [\"~/Projects\", \"~/Projects/sub\"]\n\
                     protected = [\"~/Projects/kept/\"]\n\
                     show = [\"~/Projects/*.md\", \"!~/Projects/hidden/\"]\n\
                     write = [{line}, \"!~/Projects/closed/\"]\n"
                );
                let mut files = user(&files);
                for path in [
                    "/h/.gitconfig",
                    "/h/.config/git/config",
                    // The projects folder can be a repository itself.
                    "/h/Projects/.git/config",
                    "/h/Projects/sub/tool/.git/config",
                    "/h/Projects/foo/.git/config",
                    "/h/Projects/g/deep/.git/config",
                    "/h/Projects/bar/.git/config",
                    "/h/Projects/notes/file",
                    "/h/Projects/kept/file",
                    "/h/Projects/closed/file",
                    "/h/Projects/hidden/file",
                    "/h/Projects/read.md",
                ] {
                    files = files.with(path, "");
                }
                let start = PathBuf::from(format!("/h/Projects{start}"));
                let git = FakeGit(is_repository.then(|| Repository {
                    main: start.clone(),
                    places: vec![start.clone()],
                    ..Repository::default()
                }));
                let (layout, _) = laid_out(&files, &git, Path::new("/h"), &start);
                let layout = layout.expect("a layout");
                for (path, option) in [
                    ("bar/file", option),
                    ("read.md", option),
                    ("bar/.git/index", option),
                    ("sub/tool/file", option),
                    ("sub/tool/.git/config", RO),
                    (".git/index", option),
                    (".git/hooks/new", RO),
                    (".git/config", RO),
                    ("bar/.git/hooks/new", RO),
                    ("bar/.git/config", RO),
                    ("kept/file", RO),
                    ("closed/file", RO),
                ] {
                    let path = format!("/h/Projects/{path}");
                    let found = bound(&layout, &path);
                    assert_eq!(found, Some(option), "{line} {start:?} {path}");
                }
                let hidden = Argument::Text("/h/Projects/hidden".into());
                assert!(layout.arguments.contains(&hidden), "{line} {start:?}");
            }
        }
    }

    /// VERIFIES write-set:git-hooks-stay-protected
    #[test]
    fn a_repository_with_no_protected_commondir_has_one_note() {
        const TOKEN: &str = "made-up-token";
        let other = format!("[core]\n\tbare = true\n[a]\n\tworktree = {TOKEN}\n");
        // The two configurations, and the parts of the note.
        for (a, b, parts) in [
            ("", "[core]\n\tbare = true\n", &[][..]),
            ("", &other, &["/b/.git/config", "line 4 ", "is 0"]),
            (&other, &other, &["/a/.git/config", "line 4 ", "is 1"]),
        ] {
            let files = user("[jail]\nwrite = [\"~/Projects/g/\"]\n")
                .with("/h/Projects/g/a/.git/config", a)
                .with("/h/Projects/g/b/.git/config", b);
            let lay = |files: &FakeFiles| {
                laid_out(files, &FakeGit(None), Path::new("/h"), Path::new(FOO))
            };
            let (layout, notes) = lay(&files);
            let made = layout.expect("a layout").git;
            let is_made = |top: &str| {
                let path = PathBuf::from(format!("/h/Projects/g/{top}/.git/commondir"));
                made.contains(&(path, Some(OWN)))
            };
            assert_eq!([is_made("a"), is_made("b")], [a.is_empty(), false]);
            assert_eq!(notes.len(), usize::from(!parts.is_empty()), "{notes:?}");
            let note = notes.concat();
            assert!(parts.iter().all(|part| note.contains(part)), "{note}");

            // One that is there stops the start, and names the line too.
            let files = files.with("/h/Projects/g/b/.git/commondir", OWN);
            let refused = start_in(&files, FOO, &[]).err().expect("no start");
            let text = format!("{refused} {}", refused.next());
            assert!(text.contains("/b/.git/commondir"), "{text}");
            assert!(text.contains("/b/.git/config"), "{text}");
            // The stop names the second cause of a bare repository too.
            let line = if b == other { "line 4 " } else { "line 2 " };
            assert!(text.contains(line), "{text}");
            assert!(text.contains("Change it on the host"), "{text}");
            assert!(!format!("{note}{text}").contains(TOKEN), "{note} {text}");
        }
    }

    /// VERIFIES write-set:git-hooks-stay-protected
    #[test]
    fn a_start_beside_a_too_large_configuration_keeps_each_protection() {
        const RO: &str = "--ro-bind-fd";
        let home = Home::new("", &[]);
        home.write("Projects/foo/.git/HEAD", "ref: refs/heads/a\n");
        home.write("Projects/foo/.git/objects/a", "");
        home.write("Projects/foo/.git/index", "");
        home.write(
            "Projects/foo/.git/worktrees/fix/gitdir",
            "../../../../foo@fix/.git\n",
        );
        home.write(
            "Projects/foo@fix/.git",
            "gitdir: ../foo/.git/worktrees/fix\n",
        );
        home.write("Projects/foo/inside/a", "");
        home.write("Projects/foo/.git/config", "");
        let path = |name: &str| home.path("Projects").join(name);
        let config = std::fs::File::options()
            .write(true)
            .open(path("foo/.git/config"));
        config.expect("a file").set_len(1 << 40).expect("a size");
        // Elsewhere than in the main checkout, no command can write in the git folder.
        for (start, index) in [("foo", "--bind-fd"), ("foo/inside", RO), ("foo@fix", RO)] {
            let host = home.path("");
            let (layout, notes) = laid_out(&HostFiles, &HostGit, &host, &path(start));
            let layout = layout.expect("a layout");
            for (name, option) in [
                ("hooks/new", RO),
                ("config", RO),
                ("config.worktree", RO),
                ("index", index),
            ] {
                let place = path("foo/.git").join(name);
                let found = bound(&layout, place.to_str().expect("a path"));
                assert_eq!(found, Some(option), "{start} {name}");
            }
            let is_held = layout.arguments.contains(&Argument::Open(path("foo/.git")));
            assert_eq!(is_held, start == "foo", "{start}");
            let is_told = notes.iter().any(|it| it.contains("cannot read"));
            assert_eq!(is_told, start != "foo/inside", "{start}: {notes:?}");
        }
    }

    /// VERIFIES write-set:git-hooks-stay-protected
    #[test]
    fn a_configuration_that_does_not_open_allows_no_commondir() {
        let files = user("[jail]\nwrite = [\"~/Projects/bar/\"]\n")
            .with("/h/Projects/bar/.git/commondir", OWN);
        let refused = start_in(&files, FOO, &[]).err().expect("no start");
        assert_eq!(refused.kind(), "invalid-config");
        let next = "cannot read /h/Projects/bar/.git/config. Change it on the host";
        assert!(refused.next().contains(next), "{}", refused.next());
    }

    /// VERIFIES write-set:git-hooks-stay-protected
    #[test]
    fn the_note_names_the_repository_of_the_start_folder_first() {
        const OTHER: &str = "[core]\n\tworktree = a\n";
        let inside = |path: &str| format!("/h/Projects/{path}");
        // The git folder of the start, and the parts of the note. The program protects
        // the one of a submodule with no promise, so no note names it.
        for (git, parts) in [
            ("z/.git", ["/z/.git/commondir", "is 1"]),
            ("top/.git/modules/z", ["/g/a/.git/commondir", "is 0"]),
        ] {
            let mut files = user("[jail]\nwrite = [\"~/Projects/g/\"]\n")
                .with(&inside("g/a/.git/config"), OTHER)
                .with(&inside("top/.git/HEAD"), "")
                .with(&inside(&format!("{git}/config")), OTHER)
                .with(&inside(&format!("{git}/worktrees/fix/gitdir")), "")
                .with(
                    &inside("z@fix/.git"),
                    format!("gitdir: ../{git}/worktrees/fix"),
                );
            if git != "z/.git" {
                files = files.with(&inside("z/.git"), format!("gitdir: ../{git}"));
            }
            let start = PathBuf::from(inside("z"));
            let git = FakeGit(Some(Repository {
                main: start.clone(),
                places: ["z", git, "z@fix"].map(|it| inside(it).into()).into(),
                ..Repository::default()
            }));
            let (_, notes) = laid_out(&files, &git, Path::new("/h"), &start);
            assert_eq!(notes.len(), 1, "{notes:?}");
            let is_named = parts.iter().all(|part| notes[0].contains(part));
            assert!(is_named, "{notes:?}");
        }
    }

    /// VERIFIES write-set:git-hooks-stay-protected
    /// VERIFIES write-set:protected-files-join-the-guard
    #[test]
    fn a_line_for_a_git_folder_keeps_its_hooks() {
        for top in ["/h/Projects", "/h/Projects/bar"] {
            let config = format!(
                "[jail]\nprotected_project_files = [\".git/own\"]\nwrite = [\"{top}/.git/\"]\n"
            );
            let files = user(&config)
                .with(&format!("{top}/.git/config"), "")
                .with(&format!("{top}/.git/own"), "");
            let start = Path::new(FOO);
            let (layout, _) = laid_out(&files, &FakeGit(None), Path::new("/h"), start);
            let layout = layout.expect("a layout");
            for (name, option) in [
                ("index", "--bind-fd"),
                ("hooks/new", "--ro-bind-fd"),
                ("config", "--ro-bind-fd"),
                ("own", "--ro-bind-fd"),
            ] {
                let path = format!("{top}/.git/{name}");
                assert_eq!(bound(&layout, &path), Some(option), "{path}");
            }
        }
    }

    /// VERIFIES write-set:git-hooks-stay-protected
    /// VERIFIES write-set:protected-files-join-the-guard
    /// VERIFIES write-set:patterns-open-more-folders
    #[test]
    fn a_catalog_file_opens_no_hooks_of_a_neighbor() {
        const RO: &str = "--ro-bind-fd";
        const RW: &str = "--bind-fd";
        for (line, bar, deep) in [
            ("~/Projects/bar/", RW, RO),
            ("~/Projects/g/", RO, RW),
            ("~/Projects/", RW, RW),
            // A line that starts above the projects has no effect in them.
            ("~/", RO, RO),
        ] {
            let config = "tools = [\"mine\"]\n[jail]\nprotected = [\"~/Projects/g/kept/\"]\n\
                          protected_project_files = [\"own\"]\nwrite = [\"!~/Projects/g/closed/\"]\n";
            let tool = format!(
                "version = 1\ndescription = \"A tool\"\nkind = \"tool\"\nwrite = [\"{line}\"]\n"
            );
            let mut files = user(config).with(&format!("{FOLDER}/tools/mine.toml"), tool);
            for path in [
                "/h/.gitconfig",
                "/h/.config/git/config",
                "/h/Projects/bar/.git/config",
                "/h/Projects/bar/own",
                "/h/Projects/g/deep/.git/config",
                "/h/Projects/g/deep/own",
                "/h/Projects/g/kept/file",
                "/h/Projects/g/closed/file",
            ] {
                files = files.with(path, "");
            }
            let (layout, _) = laid_out(&files, &FakeGit(None), Path::new("/h"), Path::new(FOO));
            let layout = layout.expect("a layout");
            for (path, option) in [
                ("bar/file", bar),
                ("bar/.git/index", bar),
                ("bar/.git/hooks/new", RO),
                ("bar/.git/config", RO),
                ("bar/own", RO),
                ("g/deep/file", deep),
                ("g/deep/.git/hooks/new", RO),
                ("g/deep/.git/config", RO),
                ("g/deep/own", RO),
                ("g/kept/file", RO),
                ("g/closed/file", RO),
            ] {
                let found = bound(&layout, &format!("/h/Projects/{path}"));
                assert_eq!(found, Some(option), "{line} {path}");
            }
        }
    }

    /// VERIFIES write-set:patterns-open-more-folders
    /// VERIFIES jail:missing-path-is-handled-by-its-kind
    /// VERIFIES jail:read-only-inside-writable
    #[test]
    fn a_catalog_file_opens_nothing_behind_a_link_of_a_neighbor() {
        let created = "/h/Projects/bar/new";
        for (line, opened) in [
            ("~/Projects/bar/link/", Some(None)),
            ("~/Projects/bar/link/new/", Some(None)),
            ("~/Projects/bar/broken/", Some(None)),
            ("~/Projects/bar/broken/new/", Some(None)),
            // The program still creates a missing path with no link on its way.
            ("~/Projects/bar/new/", Some(Some(created))),
            // A changeable link outside the projects still stops the start.
            ("~/w/link/", None),
        ] {
            for write in ["\"~/w/\"", "\"~/w/\", \"~/Projects/bar/\""] {
                let config = format!("tools = [\"mine\"]\n[jail]\nwrite = [{write}]\n");
                let tool = format!(
                    "version = 1\ndescription = \"A tool\"\nkind = \"tool\"\nwrite = [\"{line}\"]\n"
                );
                let files = user(&config)
                    .with(&format!("{FOLDER}/tools/mine.toml"), tool)
                    .with("/h/w/file", "")
                    .with("/h/target/file", "")
                    .with_link("/h/w/link", "/h/target")
                    .with_link("/h/Projects/bar/link", "/h/target")
                    .with_link("/h/Projects/bar/broken", "/h/none");
                let start = Path::new(FOO);
                let (layout, _) = laid_out(&files, &FakeGit(None), Path::new("/h"), start);
                let Some(opened) = opened else {
                    let refusal = layout.err();
                    let is_link = matches!(refusal, Some(Refusal::ChangeableLink { .. }));
                    assert!(is_link, "{line}: {refusal:?}");
                    continue;
                };
                let layout = layout.unwrap_or_else(|why| panic!("{line} {write}: {why:?}"));
                for path in ["/h/target/file", "/h/target/new/file", "/h/none/file"] {
                    assert_ne!(bound(&layout, path), Some("--bind-fd"), "{line} {path}");
                }
                let is_made = |top: &str| layout.create.iter().any(|(it, _)| it.starts_with(top));
                assert!(
                    !is_made("/h/target") && !is_made("/h/none"),
                    "{line} {write}"
                );
                assert!(opened.is_none_or(is_made), "{line} {write}");
            }
        }
    }

    /// VERIFIES jail:links-stay-links
    /// VERIFIES jail:read-only-inside-writable
    #[test]
    fn a_line_opens_nothing_behind_a_link_of_a_neighbor() {
        const RO: Option<&str> = Some("--ro-bind-fd");
        const RW: Option<&str> = Some("--bind-fd");
        const FILE: &str = "/h/target/config";
        let (neighbor, target) = (
            "write = [\"~/Projects/bar/\"]\n",
            "write = [\"~/target/\"]\n",
        );
        let config = "~/Projects/bar/link/config";
        // The other lines, the list and the line, a place, and its mount. No mount at all
        // is a stop. `~/.tool` leads to `bar`, and `P` stands for the projects.
        for (other, list, line, place, found) in [
            ("", "show", config, FILE, Some(None)),
            ("", "show", "~/Projects/bar/link/c*", FILE, Some(None)),
            ("", "show", "~/Projects/bar/link/", FILE, Some(None)),
            (neighbor, "show", config, "", None),
            // The line still keeps a file read-only.
            (target, "show", config, FILE, Some(RO)),
            (
                "show = [\"~/target/\"]\n",
                "show",
                "!~/Projects/bar/link/config",
                FILE,
                Some(None),
            ),
            // The place of the link counts, and not the start of the line.
            ("", "show", "~/.tool/link/config", FILE, Some(None)),
            (neighbor, "show", "~/.tool/link/config", "", None),
            (target, "show", "~/.tool/link/config", FILE, Some(RO)),
            ("", "write", "~/.tool/link/", FILE, Some(None)),
            (neighbor, "write", "~/.tool/link/", "", None),
            (target, "write", "~/.tool/link/", FILE, Some(RW)),
            ("", "write", "~/.tool/", "P/bar/file", Some(RW)),
            // Outside the projects, the line opens the place.
            ("", "show", "~/w/link/config", FILE, Some(RO)),
        ] {
            // The folder of the projects can be a link itself.
            for (projects, start) in [("/h/Projects", FOO), ("/data", "/data/foo")] {
                let config = format!("tools = [\"mine\"]\n[jail]\n{other}");
                let tool = format!(
                    "version = 1\ndescription = \"A tool\"\nkind = \"tool\"\n{list} = [\"{line}\"]\n"
                );
                let place = &*place.replace('P', projects);
                let mut files = FakeFiles::default()
                    .with(
                        &format!("{FOLDER}/config.toml"),
                        format!("version = 1\n{config}"),
                    )
                    .with(&format!("{FOLDER}/tools/mine.toml"), tool)
                    .with(&format!("{projects}/foo/file"), "")
                    .with(&format!("{projects}/bar/file"), "")
                    .with("/h/target/config", "")
                    .with_link(&format!("{projects}/bar/link"), "/h/target")
                    .with_link("/h/.tool", &format!("{projects}/bar"))
                    .with_link("/h/w/link", "/h/target");
                if projects != "/h/Projects" {
                    files = files.with_link("/h/Projects", projects);
                }
                let git = FakeGit(None);
                let (layout, _) = laid_out(&files, &git, Path::new("/h"), Path::new(start));
                let case = format!("{other} {list} {line} {projects}");
                let Some(found) = found else {
                    let refusal = layout.err();
                    let is_link = matches!(refusal, Some(Refusal::ChangeableLink { .. }));
                    assert!(is_link, "{case}: {refusal:?}");
                    continue;
                };
                let layout = layout.unwrap_or_else(|why| panic!("{case}: {why:?}"));
                let is_hidden = layout.arguments.contains(&Argument::Text(place.into()));
                if line.starts_with('!') {
                    assert!(is_hidden, "{case}");
                } else {
                    assert_eq!(bound(&layout, place), found, "{case}");
                }
            }
        }
    }

    /// VERIFIES jail:read-only-inside-writable
    #[test]
    fn a_projects_folder_behind_a_link_of_another_one_stops_the_start() {
        for (projects, is_wrong) in [
            ("\"~/Projects\", \"~/Projects/bar/ext/deep\"", true),
            ("\"~/Projects/bar/ext/deep\", \"~/Projects\"", true),
            ("\"~/Projects\", \"~/Projects/bar/ext\"", true),
            // Each one goes through the same link.
            (
                "\"~/Projects\", \"~/Projects/bar/ext\", \"~/Projects/bar/ext/deep\"",
                true,
            ),
            ("\"~/Projects\", \"~/Projects/bar\"", false),
            ("\"~/Projects\", \"~/private/deep\"", false),
            // No session can change a link above the first folder.
            ("\"~/link\", \"~/link/bar\"", false),
        ] {
            let home = Home::new(&format!("[jail]\nprojects = [{projects}]\n"), &[]);
            home.write("private/deep/file", "");
            home.write("Projects/bar/file", "");
            symlink(home.path("private"), home.path("Projects/bar/ext")).expect("a link");
            symlink(home.path("Projects"), home.path("link")).expect("a link");
            let why = home.start(&[], "true").err();
            assert_eq!(why.is_some(), is_wrong, "{projects}: {why:?}");
            if let Some(why) = why {
                assert_eq!(why.exit().code(), 78);
                let (link, end) = (home.text("Projects/bar/ext"), home.text("private"));
                assert!(
                    why.to_string()
                        .contains(&format!("the link {link} to {end},")),
                    "{why}"
                );
                assert!(why.next().contains("in jail.projects"), "{}", why.next());
                assert!(
                    why.next().contains(&format!("write `{end}")),
                    "{}",
                    why.next()
                );
            }
        }
    }

    /// VERIFIES write-set:git-hooks-stay-protected
    #[test]
    fn a_link_to_the_hooks_counts_only_where_the_session_writes() {
        let opens = "write = [\"~/Projects/x/\"]\n";
        for (config, start, is_named) in [
            ("", "/h/Projects/x/a", true),
            ("", "/h/Projects", false),
            ("show = [\"~/shown/\"]\n", "/h/shown", false),
            (
                "protected = [\"~/Projects/x/\"]\n",
                "/h/Projects/x/a",
                false,
            ),
            (opens, "/h/Projects/foo", true),
            (
                "write = [\"~/Projects/x/\", \"!~/Projects/x/a/\"]\n",
                "/h/Projects/foo",
                false,
            ),
            (
                "write = [\"~/Projects/x/\"]\nprotected = [\"~/Projects/x/a/\"]\n",
                "/h/Projects/foo",
                false,
            ),
        ] {
            let files = ["/h/Projects/x/a", "/h/shown/a"].iter().fold(
                user(&format!("[jail]\n{config}")),
                |files, top| {
                    let hooks = format!("{top}/.git/hooks");
                    files
                        .with(&format!("{top}/.git/config"), "")
                        .with(&format!("{top}/own/file"), "")
                        .with_link(&hooks, "../own")
                },
            );
            let start = Path::new(start);
            let (layout, notes) = laid_out(&files, &FakeGit(None), Path::new("/h"), start);
            layout.expect("a layout");
            let is_told = notes.iter().any(|note| note.contains("/x/a/.git/hooks"));
            assert_eq!(is_told, is_named, "{config} {start:?}: {notes:?}");
        }
    }

    /// Names of a git folder, a checkout, or an entry, right and wrong ones.
    fn git_name() -> impl Strategy<Value = &'static str> {
        prop::sample::select(vec![
            "ROOT/P/a/.git",
            "ROOT/P/a/.git/worktrees/x",
            "ROOT/P/b/.git/worktrees/x",
            "ROOT/O/a/.git",
            "ROOT/O/a/.git/worktrees/x",
            "ROOT/P/../O/a/.git/worktrees/x",
            "../../O/a/.git/worktrees/x",
            "../a/.git/worktrees/x",
            "ROOT/P/out/a/.git/worktrees/x",
            "ROOT/P/b/.git",
            "ROOT/O/b/.git",
            "../../../../../O/b/.git",
            "../../../../../../P/b/.git",
            "ROOT/P/out/b/.git",
            "ROOT/P",
            "ROOT/O/a",
            "ROOT/P/a",
            "../../../O/a",
        ])
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(200))]
        /// VERIFIES write-set:git-folders-stay-inside-the-projects
        #[test]
        fn no_git_folder_outside_the_projects_becomes_writable(
            links in prop::collection::vec(prop::option::of(git_name()), 4),
            backs in prop::collection::vec(git_name(), 3),
            trees in prop::collection::vec(prop::option::of(git_name()), 3),
            start in prop::sample::select(vec!["P/a", "P/b", "P/b/deep", "P/a/.git"]),
            opens in any::<bool>(),
        ) {
            let folder = tempfile::tempdir().expect("a folder");
            let root = folder.path().canonicalize().expect("a real folder");
            let write = |path: &str, text: &str| {
                let path = root.join(path);
                std::fs::create_dir_all(path.parent().expect("a folder")).expect("a folder");
                std::fs::write(path, text.replace("ROOT", &root.to_string_lossy())).expect("a file");
            };
            let line = if opens { "\"~/O/a/\"" } else { "" };
            write(
                ".config/agents-bunker/config.toml",
                &format!("version = 1\n[jail]\nprojects = [\"~/P\"]\nwrite = [{line}]\n"),
            );
            symlink("../O", { std::fs::create_dir_all(root.join("P")).expect("a folder"); root.join("P/out") })
                .expect("a link");
            // Each checkout has a git folder or a `.git` file.
            for (top, link) in ["P/a", "P/b", "O/a", "O/b"].iter().zip(&links) {
                write(&format!("{top}/deep/file"), "");
                if let Some(name) = link {
                    write(&format!("{top}/.git"), &format!("gitdir: {name}\n"));
                }
            }
            for (index, top) in ["P/a", "P/b", "O/a"].iter().enumerate() {
                if links[index].is_none() {
                    let tree = trees[index].map_or_else(String::new, |it| format!("\tworktree = {it}\n"));
                    write(&format!("{top}/.git/config"), &format!("[core]\n\tbare = false\n{tree}"));
                    write(&format!("{top}/.git/HEAD"), "ref: refs/heads/a\n");
                    write(&format!("{top}/.git/objects/x"), "");
                    write(&format!("{top}/.git/refs/x"), "");
                    write(&format!("{top}/.git/worktrees/x/gitdir"), &format!("{}\n", backs[index]));
                }
            }
            let start = root.join(start);
            prop_assume!(HostFiles.node(&start) == Node::Folder);
            let (layout, _) = laid_out(&HostFiles, &HostGit, &root, &start);
            // A refused start opens nothing.
            let Ok(layout) = layout else { return Ok(()) };
            for it in layout.arguments.windows(2) {
                let [Argument::Text(option), Argument::Open(place)] = it else { continue };
                let is_named = opens && place.starts_with(root.join("O/a"));
                prop_assert!(
                    option != "--bind-fd" || place.starts_with(root.join("P")) || is_named,
                    "{}", place.display()
                );
            }
        }
    }
}
