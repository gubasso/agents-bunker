//! The view of each place, and its mounts.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

use super::links::{Way, folder_of};
use super::{Argument, Host, Layout, Node, Refusal, Role};

/// How the jail shows a place. The last one is the strongest.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum View {
    Link(PathBuf),
    Private,
    Devices,
    Processes,
    Writable,
    ReadOnly,
    Masked,
    Sealed,
    Client(String),
    Hidden,
}

/// The view of each place. The order of the paths puts a folder before each
/// path in it, which is the order of the mounts.
#[derive(Default)]
pub(super) struct Views {
    at: BTreeMap<PathBuf, View>,
    /// Each place of a [`Role::Moved`], a [`Role::Closed`], and a [`Role::GitFolder`].
    marked: BTreeSet<PathBuf>,
    /// Each place of a missing [`Role::State`] that is a file.
    files: BTreeSet<PathBuf>,
    /// The text that each [`Role::Guarded`] gets where it is missing.
    texts: BTreeMap<PathBuf, Option<&'static str>>,
    /// Each place of a [`Role::Masked`], a [`Role::Guarded`], or a [`Role::GitFolder`].
    /// It can move with its folder where each of its lists names a folder around both.
    free: BTreeMap<PathBuf, Vec<Vec<PathBuf>>>,
    /// Each place that the program protects by itself.
    own: BTreeSet<PathBuf>,
}

impl Views {
    /// The one place that decides which of two views wins.
    pub(super) fn set(&mut self, place: &Path, view: View) {
        let known = self.at.entry(place.to_owned());
        let known = known.or_insert_with(|| view.clone());
        if *known < view {
            *known = view;
        }
    }

    pub(super) fn add(&mut self, way: &Way) {
        if way.role == Role::NameServers && !way.end.starts_with("/run") {
            return;
        }
        if !matches!(
            way.role,
            Role::Hidden
                | Role::Closed { in_use: false }
                | Role::Login
                | Role::Secret
                | Role::GitOf(_)
        ) {
            // SATISFIES jail:links-stay-links
            for (link, target) in &way.links {
                self.set(link, View::Link(target.clone()));
            }
        }
        let view = match (&way.role, &way.node) {
            (Role::Private, _) => View::Private,
            (Role::Devices, _) => View::Devices,
            (Role::Processes, _) => View::Processes,
            (Role::Protected | Role::Guarded(_), Node::Missing) => View::ReadOnly,
            (Role::State(_), Node::Missing) => View::Writable,
            (
                Role::Masked {
                    is_created: true, ..
                },
                Node::Missing,
            )
            | (Role::Closed { in_use: true }, _)
            | (Role::Masked { .. }, Node::Folder) => View::Masked,
            (Role::Closed { .. }, _) => View::Hidden,
            (Role::Client(text), _) => View::Client(text.clone()),
            (
                Role::Unopened | Role::Login | Role::Secret | Role::GitOf(_) | Role::Covered(_),
                _,
            )
            | (_, Node::Missing) => return,
            (Role::Sealed, _) if !way.links.is_empty() && self.shows(&way.end) => View::ReadOnly,
            (Role::Sealed, _) => View::Sealed,
            (_, Node::Link(target)) => View::Link(target.clone()),
            (Role::Hidden | Role::Masked { .. }, _) => View::Hidden,
            (Role::Writable | Role::Moved | Role::State(_) | Role::GitFolder, _) => View::Writable,
            (
                Role::ReadOnly
                | Role::Followed
                | Role::Shown
                | Role::Unwritable
                | Role::Guarded(_)
                | Role::Protected
                | Role::Projects
                | Role::Configuration
                | Role::ConfigurationFolder
                | Role::Git
                | Role::NameServers,
                _,
            ) => View::ReadOnly,
        };
        self.set(&way.end, view);
        match &way.role {
            Role::Masked { .. } => {
                self.free.entry(way.end.clone()).or_default();
            }
            // SATISFIES write-set:git-hooks-stay-protected
            Role::Guarded(text) => {
                self.free.entry(way.end.clone()).or_default();
                self.texts.insert(way.end.clone(), *text);
                self.own.insert(way.end.clone());
            }
            Role::GitFolder => {
                self.free.entry(way.end.clone()).or_default();
                self.marked.insert(way.end.clone());
                self.own.insert(way.end.clone());
            }
            Role::Protected | Role::Configuration | Role::ConfigurationFolder | Role::Git => {
                self.own.insert(way.end.clone());
            }
            Role::State(Node::File) => {
                self.files.insert(way.end.clone());
            }
            _ => {}
        }
        if matches!(way.role, Role::Moved | Role::Closed { .. }) {
            self.marked.insert(way.end.clone());
        }
    }

    /// Lets each place that can move go no further than a closed path in it can. A path
    /// that must stay where it is keeps every such place above it too.
    /// SATISFIES jail:read-only-inside-writable
    /// SATISFIES program:state-folder-is-closed
    pub(super) fn keep(&mut self, way: &Way) {
        let limit = match &way.role {
            Role::Masked { free, .. } => free.clone(),
            // The next session finds these at their new place, or they close nothing.
            Role::Guarded(_)
            | Role::GitFolder
            | Role::Writable
            | Role::State(_)
            | Role::Shown
            | Role::Unopened
            | Role::Covered(_)
            | Role::GitOf(_) => return,
            _ => Vec::new(),
        };
        for place in way.end.ancestors() {
            if let Some(limits) = self.free.get_mut(place) {
                limits.push(limit.clone());
            }
        }
    }

    /// Shows a path as the closest visible place above it. A hidden folder between them
    /// changes nothing for writing.
    /// SATISFIES jail:user-extends-the-layout
    pub(super) fn show(&mut self, way: &Way) {
        let above = way.end.ancestors().filter_map(|place| self.at.get(place));
        let mut above = above.filter(|view| !matches!(view, View::Masked | View::Hidden));
        if above.next() == Some(&View::Writable) && !matches!(way.node, Node::Link(_)) {
            self.set(&way.end, View::Writable);
        } else {
            self.add(way);
        }
    }

    /// The view of the closest place above a path.
    fn around(&self, path: &Path) -> Option<&View> {
        path.ancestors()
            .skip(1)
            .find_map(|folder| self.at.get(folder))
    }

    /// The view that decides at a path.
    fn at(&self, path: &Path) -> Option<&View> {
        self.at.get(path).or_else(|| self.around(path))
    }

    /// Tells whether a command can write at a path.
    pub(super) fn is_writable(&self, path: &Path) -> bool {
        self.at(path) == Some(&View::Writable)
    }

    /// Refuses a session that no private folder can keep away from a file with a
    /// secret, or from the file of the host at the place of a client file.
    /// SATISFIES tokens:secret-file-is-hidden-in-the-jail
    pub(super) fn judge(&self, way: &Way, host: &Host<'_>) -> Result<(), Refusal> {
        let (path, folder) = (way.path.clone(), folder_of(&way.end));
        if matches!(way.role, Role::Client(_)) {
            return match self.at(folder) {
                Some(View::Writable) => Err(Refusal::Client {
                    path,
                    folder: folder.to_owned(),
                }),
                Some(View::ReadOnly) if host(folder) != Node::Folder => {
                    Err(Refusal::NoFolder(folder.to_owned()))
                }
                _ => Ok(()),
            };
        }
        // A session could record the absent file as deleted.
        if let (Role::GitOf(secret), true) = (&way.role, self.is_writable(&way.end)) {
            return Err(Refusal::Secret {
                path: secret.clone(),
                place: way.end.clone(),
                what: "repository",
            });
        }
        if way.role != Role::Secret {
            return Ok(());
        }
        let mut above = folder.ancestors();
        let repository = above.find(|folder| host(&folder.join(".git")) != Node::Missing);
        let is_open = |folder: &Path| self.is_writable(folder);
        // A worktree with a `.git` file has its git folder at another place.
        let holds_git = |top: &Path| host(&top.join(".git")) != Node::File;
        let is_open_git = |top: &Path| is_open(top) || is_open(&top.join(".git"));
        let (place, what) = match repository {
            Some(top) if is_open(folder) || holds_git(top) && is_open_git(top) => {
                (top, "repository")
            }
            None if is_open(folder) => (folder, "folder"),
            _ => match self.at.get(&way.end) {
                Some(View::ReadOnly | View::Writable) => return Err(Refusal::ListedSecret(path)),
                _ => return Ok(()),
            },
        };
        Err(Refusal::Secret {
            path,
            place: place.to_owned(),
            what,
        })
    }

    /// Puts a private folder with only the visible entries in the place of a
    /// folder that the session reads. Nothing that the host does to an entry
    /// reaches a private folder.
    /// SATISFIES tokens:secret-file-is-hidden-in-the-jail
    pub(super) fn cover(&mut self, way: &Way, ways: &[Way], host: &Host<'_>) {
        let Role::Covered(names) = &way.role else {
            return;
        };
        if way.node != Node::Folder || self.at(&way.end) != Some(&View::ReadOnly) {
            return;
        }
        self.set(&way.end, View::Sealed);
        for place in names.iter().map(|name| way.end.join(name)) {
            let is_secret = |way: &Way| way.role == Role::Secret && way.end == place;
            if self.at.contains_key(&place) || ways.iter().any(is_secret) {
                continue;
            }
            match host(&place) {
                Node::Missing => {}
                Node::Link(target) => self.set(&place, View::Link(target)),
                Node::File | Node::Folder => self.set(&place, View::ReadOnly),
            }
        }
    }

    /// Tells whether the session sees a path, or the folder that holds it. The
    /// private folder over a folder of the host does not count.
    pub(super) fn shows(&self, path: &Path) -> bool {
        let view = |place| self.at.get(place).filter(|view| **view != View::Sealed);
        let above = path.ancestors().skip(1).find_map(view);
        let mut views = [view(path), above].into_iter().flatten();
        views.any(|view| matches!(view, View::ReadOnly | View::Writable))
    }

    /// Removes each view below a hidden place.
    /// SATISFIES jail:user-extends-the-layout
    pub(super) fn close_hidden(&mut self) {
        let is_hidden =
            |(place, view): (&PathBuf, &View)| (*view == View::Hidden).then(|| place.clone());
        let hidden: BTreeSet<PathBuf> = self.at.iter().filter_map(is_hidden).collect();
        self.at
            .retain(|place, _| !place.ancestors().skip(1).any(|top| hidden.contains(top)));
    }

    /// A link on the way that stands in a writable folder of the host. A masked folder
    /// around the link protects it in this session only, so it does not count. No line
    /// stops for a link that only its wildcard matches, and no client file for one on its
    /// way, because it has only the text of the program at each place.
    /// SATISFIES jail:read-only-inside-writable
    pub(super) fn changeable_link<'a>(&self, way: &'a Way) -> Option<&'a Path> {
        let is_link = matches!(way.node, Node::Link(_)) && way.role != Role::Shown;
        let links = way.links.iter().map(|(link, _)| link.as_path());
        let links = links.chain(is_link.then_some(way.end.as_path()));
        let mut links = links.filter(|_| !matches!(way.role, Role::Client(_)));
        let is_open = |folder: &Path| {
            let view = self.at.get(folder).filter(|view| **view != View::Masked)?;
            Some(*view == View::Writable)
        };
        links.find(|link| link.ancestors().skip(1).find_map(is_open) == Some(true))
    }
}

impl Layout {
    pub(super) fn add<T: Into<OsString>>(&mut self, texts: impl IntoIterator<Item = T>) {
        let texts = texts.into_iter().map(|text| Argument::Text(text.into()));
        self.arguments.extend(texts);
    }

    /// Shows a path of the host at its own place.
    fn bind(&mut self, option: &str, path: &Path) {
        self.add([option]);
        self.arguments.push(Argument::Open(path.to_owned()));
        self.add([path]);
    }

    /// Mounts each view that differs from what stands around it.
    ///
    /// The map gives the one order of all mounts: a folder comes before each path in
    /// it, so no mount covers an earlier one.
    pub(super) fn mount(&mut self, views: Views, host: &Host<'_>) {
        let mut mounted = Views::default();
        let mut mounts = BTreeMap::new();
        let mut sealed = Vec::new();
        for (place, view) in views.at {
            let is_missing = host(&place) == Node::Missing;
            let around = mounted.around(&place);
            let shows_host = matches!(around, Some(View::ReadOnly | View::Writable));
            let is_marked = views.marked.contains(&place);
            let needs_mount = match view {
                View::ReadOnly | View::Writable => around != Some(&view) || is_marked,
                View::Link(_) => !shows_host,
                View::Hidden => shows_host,
                // A folder that the host creates later must stay closed too.
                View::Masked if is_marked => shows_host,
                View::Masked if is_missing => shows_host,
                _ => true,
            };
            let is_created = match view {
                View::Writable => is_missing,
                View::ReadOnly | View::Masked => is_missing && needs_mount,
                _ => false,
            };
            if let Some(text) = views.texts.get(&place).filter(|_| is_created) {
                self.git.push((place.clone(), *text));
            } else if is_created || needs_mount && shows_host && is_marked {
                let is_file = views.files.contains(&place);
                let kind = if is_file { Node::File } else { Node::Folder };
                self.create.push((place.clone(), kind));
            }
            if !needs_mount {
                continue;
            }
            let can_move = matches!(view, View::ReadOnly | View::Masked | View::Hidden)
                || views.free.contains_key(&place);
            if can_move && shows_host {
                // SATISFIES jail:user-extends-the-layout
                let folder = (!views.own.contains(&place)).then(|| folder_of(&place).to_owned());
                *self.closed.entry(folder).or_default() += 1;
            }
            let top = place
                .ancestors()
                .skip(1)
                .find(|it| mounted.at.contains_key(*it));
            let is_around = |it: &PathBuf| top.is_some_and(|top| top.starts_with(it));
            let limits = views.free.get(&place);
            let is_free = limits.is_some_and(|it| it.iter().all(|it| it.iter().any(is_around)));
            if around == Some(&View::Writable) && !is_free {
                self.hold(&mounted, &place, &mut mounts);
            }
            if view == View::Sealed {
                sealed.push(place.clone());
            }
            let first = self.arguments.len();
            self.show(&place, &view, host);
            mounts.insert(place.clone(), self.arguments.split_off(first));
            mounted.at.insert(place, view);
        }
        self.arguments.extend(mounts.into_values().flatten());
        // The mount of a part needs a new entry, so this comes last.
        for place in sealed {
            self.add([OsStr::new("--remount-ro"), place.as_os_str()]);
        }
    }

    /// Mounts each folder between a closed place and the writable folder around
    /// it onto itself, because Linux refuses to rename a mount point.
    /// SATISFIES jail:read-only-inside-writable
    fn hold(
        &mut self,
        mounted: &Views,
        place: &Path,
        mounts: &mut BTreeMap<PathBuf, Vec<Argument>>,
    ) {
        let above = place.ancestors().skip(1);
        for folder in above.take_while(|folder| !mounted.at.contains_key(*folder)) {
            let first = self.arguments.len();
            self.bind("--bind-fd", folder);
            mounts.insert(folder.to_owned(), self.arguments.split_off(first));
        }
    }

    fn show(&mut self, place: &Path, view: &View, host: &Host<'_>) {
        match view {
            View::Link(target) => {
                self.add(["--symlink"]);
                self.add([target.as_path(), place]);
            }
            View::Private | View::Masked | View::Sealed => self.private(place),
            View::Devices => {
                self.add(["--dev"]);
                self.add([place]);
            }
            View::Processes => {
                self.add(["--bind"]);
                self.add([place, place]);
            }
            View::Client(text) => {
                self.add(["--perms", "0600", "--file"]);
                self.arguments.push(Argument::Data(text.clone()));
                self.add([place]);
            }
            View::Writable => self.bind("--bind-fd", place),
            View::ReadOnly => self.bind("--ro-bind-fd", place),
            View::Hidden if host(place) != Node::File => {
                self.private(place);
                self.add(["--remount-ro"]);
                self.add([place]);
            }
            // SATISFIES jail:user-extends-the-layout
            View::Hidden => {
                self.add(["--ro-bind"]);
                self.arguments.push(Argument::Empty);
                self.add([place]);
            }
        }
    }

    fn private(&mut self, place: &Path) {
        self.add(["--perms", "0700", "--tmpfs"]);
        self.add([place]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::layout::Role::{Hidden, Private, Projects, Protected, ReadOnly, Writable};
    use crate::domain::layout::fake::{FakeHost, MASKED, STATE, check, entries, mounts};

    /// VERIFIES write-set:session-writes-its-repository
    #[test]
    fn a_read_only_path_stays_so_in_the_start_folder() {
        check(
            &["/h/P/foo/sub/deep/", "/h/P/foo/deploy.sh"],
            &[
                ("/h/P", Projects),
                ("/h/P/foo", Writable),
                ("/h/P/foo/deploy.sh", ReadOnly),
                ("/h/P/foo/sub/deep", ReadOnly),
            ],
            "/h/P/foo",
            &[
                "ro /h/P",
                "rw /h/P/foo",
                "ro /h/P/foo/deploy.sh",
                "rw /h/P/foo/sub",
                "ro /h/P/foo/sub/deep",
            ],
        );
    }

    /// VERIFIES program:state-folder-is-closed
    /// VERIFIES config:configuration-is-read-only-in-the-jail
    /// VERIFIES jail:read-only-inside-writable
    #[test]
    fn a_place_moves_only_where_a_line_alone_closes_it() {
        let line = Role::Masked {
            free: vec!["/h/w".into()],
            is_created: true,
        };
        let place = "/h/w/x/own";
        let expected = ["rw /h/w", "rw /h/w/x", "private /h/w/x/own"];
        for other in [Protected, MASKED, Role::ConfigurationFolder] {
            let [first, last] = [(place, other), (place, line.clone())];
            for [one, two] in [[&first, &last], [&last, &first]] {
                let roles = [("/h/w", Writable), one.clone(), two.clone()];
                check(&["/h/w/x/own/"], &roles, "/h/w", &expected);
            }
        }
        // The line alone leaves the folder around it free.
        let roles = [("/h/w", Writable), (place, line)];
        let expected = ["rw /h/w", "private /h/w/x/own"];
        check(&["/h/w/x/own/"], &roles, "/h/w", &expected);
    }

    /// VERIFIES write-set:git-hooks-stay-protected
    #[test]
    fn a_later_closed_path_opens_no_git_file() {
        let git = [
            ("/h/w", Writable),
            ("/h/w/r/.git", Role::GitFolder),
            ("/h/w/r/.git/config", Role::Guarded(None)),
        ];
        for (later, held) in [
            ("/h/w/r/z", &[][..]),
            ("/h/w/r/y/deep/z", &["rw /h/w/r/y", "rw /h/w/r/y/deep"]),
        ] {
            let roles = [&git[..], &[(later, Protected)]].concat();
            let first = [
                "rw /h/w",
                "rw /h/w/r",
                "rw /h/w/r/.git",
                "ro /h/w/r/.git/config",
            ];
            let last = format!("ro {later}");
            let expected = [&first[..], held, &[&*last]].concat();
            check(&["/h/w/r/.git/config", later], &roles, "/h/w", &expected);
        }
        // With no other closed path, the session can still move the repository.
        let expected = ["rw /h/w", "rw /h/w/r/.git", "ro /h/w/r/.git/config"];
        check(&["/h/w/r/.git/config"], &git, "/h/w", &expected);
    }

    /// VERIFIES jail:user-extends-the-layout
    #[test]
    fn the_strongest_view_of_a_place_wins() {
        let paths = ["/h/t/a/b/f", "/h/t/k"];
        for (list, expected) in [
            // Hidden wins over open.
            (
                &[("/h/t/a", ReadOnly), ("/h/t/a", Hidden), ("/h/t", Writable)][..],
                &["rw /h/t", "private /h/t/a", "closed /h/t/a"][..],
            ),
            (
                &[
                    ("/h/t/a/b", Writable),
                    ("/h/t/a", Hidden),
                    ("/h/t", ReadOnly),
                ],
                &["ro /h/t", "private /h/t/a", "closed /h/t/a"],
            ),
            (
                &[("/h/t/k", Hidden), ("/h/t", ReadOnly)],
                &["ro /h/t", "empty /h/t/k"],
            ),
            // A hidden path that no other list shows needs no mount.
            (&[("/h/t/k", Hidden)], &[]),
            // Protected and read-only win over writable.
            (&[("/h/t", Protected), ("/h/t", Writable)], &["ro /h/t"]),
            (&[("/h/t", Writable), ("/h/t", ReadOnly)], &["ro /h/t"]),
            // The closest place decides.
            (
                &[("/h/t/a", Writable), ("/h/t", ReadOnly)],
                &["ro /h/t", "rw /h/t/a"],
            ),
            (&[("/h/t/a", ReadOnly), ("/h/t", ReadOnly)], &["ro /h/t"]),
            // A protected path opens nothing by itself.
            (&[("/h/t/a", Protected)], &[]),
        ] {
            check(&paths, list, "/", expected);
        }
    }

    /// VERIFIES jail:read-only-inside-writable
    #[test]
    fn each_folder_that_leads_to_a_closed_path_is_a_mount_point() {
        let paths = ["/h/t/a/b/run/", "/h/t/a/c/", "/h/t/a/key"];
        for (list, expected) in [
            (
                &[("/h/t", Writable), ("/h/t/a/b/run", ReadOnly)][..],
                &["rw /h/t", "rw /h/t/a", "rw /h/t/a/b", "ro /h/t/a/b/run"][..],
            ),
            // One mount serves two closed paths.
            (
                &[
                    ("/h/t", Writable),
                    ("/h/t/a/b/run", Protected),
                    ("/h/t/a/c", MASKED),
                    ("/h/t/a/key", Hidden),
                ],
                &[
                    "rw /h/t",
                    "rw /h/t/a",
                    "rw /h/t/a/b",
                    "ro /h/t/a/b/run",
                    "private /h/t/a/c",
                    "empty /h/t/a/key",
                ],
            ),
            // A writable folder that is named inside another one leads there too.
            (
                &[
                    ("/h/t", Writable),
                    ("/h/t/a/b", Writable),
                    ("/h/t/a/b/run", Hidden),
                ],
                &[
                    "rw /h/t",
                    "rw /h/t/a",
                    "rw /h/t/a/b",
                    "private /h/t/a/b/run",
                    "closed /h/t/a/b/run",
                ],
            ),
        ] {
            check(&paths, list, "/", expected);
        }
    }

    /// VERIFIES jail:read-only-inside-writable
    #[test]
    fn a_missing_path_is_handled_by_its_role() {
        let host = FakeHost::new(&["/h/t/a/"]);
        for (path, role, expected) in [
            ("/h/t/run", Protected, &["/h/t/run"][..]),
            ("/h/t/b/run", Protected, &["/h/t/b/run"]),
            ("/h/run", Protected, &[]),
            ("/h/run", STATE, &["/h/run"]),
            ("/h/t/run", MASKED, &["/h/t/run"]),
            ("/h/run", MASKED, &[]),
            (
                "/h/t/run",
                Role::Masked {
                    free: Vec::new(),
                    is_created: false,
                },
                &[],
            ),
            ("/h/t/run", ReadOnly, &[]),
            ("/h/t/run", Hidden, &[]),
        ] {
            let list = entries(&[("/h", Private), ("/h/t", Writable), (path, role)]);
            let layout = host.layout(&list, "/").expect("a layout");
            let created: Vec<&str> = layout
                .create
                .iter()
                .filter_map(|(it, _)| it.to_str())
                .collect();
            assert_eq!(created, expected, "{path}");
            // Each new folder is mounted, and a missing path that is not created
            // gets no mount.
            let mounts = mounts(&layout);
            assert_eq!(mounts.len() > 2, !expected.is_empty(), "{path}: {mounts:?}");
            let is_mounted = |it: &&str| mounts.iter().any(|mount| mount.ends_with(*it));
            assert!(expected.iter().all(is_mounted), "{mounts:?}");
        }
        assert_eq!(
            host.layout(&entries(&[("/h/none", Writable)]), "/"),
            Err(Refusal::Missing("/h/none".into()))
        );
        // Behind a link above it, a missing state has its real place. A link to nothing
        // leads to no new one.
        let host = FakeHost::new(&[
            "/h/dots/",
            "/h/tool -> dots",
            "/h/dots/gone -> ../none",
            "/h/.claude -> dots/claude",
        ]);
        let start = |path| host.layout(&entries(&[("/h", Private), (path, STATE)]), "/");
        for (path, place) in [
            ("/h/tool/tasks", "/h/dots/tasks"),
            ("/h/tool/a/b", "/h/dots/a/b"),
        ] {
            let layout = start(path).expect("a layout");
            assert_eq!(layout.create, [(place.into(), Node::Folder)], "{path}");
        }
        for (path, link, place) in [
            ("/h/tool/gone", "/h/dots/gone", "/h/none"),
            ("/h/.claude/tasks", "/h/.claude", "/h/dots/claude"),
        ] {
            let refusal = Refusal::BrokenLink {
                path: path.into(),
                link: link.into(),
                place: place.into(),
            };
            assert_eq!(start(path), Err(refusal), "{path}");
        }
    }

    /// VERIFIES jail:missing-path-is-handled-by-its-kind
    #[test]
    fn a_masked_folder_holds_its_parts() {
        check(
            &["/h/m/login", "/h/m/old/", "/h/m/set", "/h/m/skills -> /s"],
            &[
                ("/h", Private),
                ("/h/m", MASKED),
                ("/h/m/old", STATE),
                ("/h/m/none", STATE),
                ("/h/m/set", ReadOnly),
                ("/h/m/skills", ReadOnly),
            ],
            "/",
            &[
                "private /h",
                "private /h/m",
                "rw /h/m/none",
                "rw /h/m/old",
                "ro /h/m/set",
                "/h/m/skills -> /s",
            ],
        );
    }

    /// VERIFIES jail:user-extends-the-layout
    #[test]
    fn a_line_shows_or_closes_a_part_of_what_is_around_it() {
        use Role::{Shown, Unwritable};
        let paths = ["/h/t/a/k", "/h/t/link -> a"];
        let free = |folder: &str| Role::Masked {
            free: vec![folder.into()],
            is_created: false,
        };
        for (around, more, expected) in [
            (Writable, &[("/h/t/a", Shown)][..], &["rw /h/t"][..]),
            (ReadOnly, &[("/h/t/a", Shown)], &["ro /h/t"]),
            (
                Private,
                &[("/h/t/a", Shown)],
                &["private /h/t", "ro /h/t/a"],
            ),
            (Writable, &[("/h/t/link", Shown)], &["rw /h/t"]),
            (
                Writable,
                &[("/h/t/a", MASKED), ("/h/t/a/k", Shown)],
                &["rw /h/t", "private /h/t/a", "rw /h/t/a/k"],
            ),
            (
                Writable,
                &[("/h/t/a", Unwritable)],
                &["rw /h/t", "ro /h/t/a"],
            ),
            (Private, &[("/h/t/a", Unwritable)], &["private /h/t"]),
            // The folder of a file that can move is no mount point.
            (
                Writable,
                &[("/h/t/a/k", free("/h/t"))],
                &["rw /h/t", "empty /h/t/a/k"],
            ),
            (
                Writable,
                &[("/h/t/a/k", free("/h/other"))],
                &["rw /h/t", "rw /h/t/a", "empty /h/t/a/k"],
            ),
        ] {
            let list = [&[("/h/t", around)], more].concat();
            check(&paths, &list, "/", expected);
        }
    }

    /// VERIFIES jail:layout-has-safe-defaults
    #[test]
    fn a_sealed_folder_closes_after_its_parts() {
        let list = [
            ("/h", Private),
            ("/h/git", Role::Sealed),
            ("/h/git/config", ReadOnly),
            ("/h/z", ReadOnly),
        ];
        check(
            &["/h/git/config", "/h/git/credentials", "/h/z"],
            &list,
            "/",
            &[
                "private /h",
                "private /h/git",
                "ro /h/git/config",
                "ro /h/z",
                "closed /h/git",
            ],
        );
    }

    /// The entries that hide a file with a secret, or that show a client file.
    fn covered(path: &str, role: Role, names: &[&str]) -> Vec<(String, Role)> {
        let folder = Path::new(path).parent().and_then(Path::to_str);
        let names = names.iter().map(PathBuf::from).collect();
        let folder = folder.expect("a folder").to_owned();
        vec![(folder, Role::Covered(names)), (path.to_owned(), role)]
    }

    /// VERIFIES tokens:secret-file-is-hidden-in-the-jail
    /// VERIFIES agents:login-is-hidden-where-possible
    #[test]
    fn a_private_folder_hides_a_secret() {
        let host = FakeHost::new(&[
            "/h/s/key",
            "/h/s/other",
            "/h/s/deep/f",
            "/h/s/link -> other",
            "/h/s/open/",
            "/h/s/closed/",
            "/h/P/foo/",
        ]);
        let names = ["key", "other", "deep", "link", "open", "closed", "gone"];
        for (lists, file, expected) in [
            (
                &[
                    ("/h", Private),
                    ("/h/s", ReadOnly),
                    ("/h/s/open", Writable),
                    ("/h/s/closed", Hidden),
                ][..],
                "/h/s/key",
                &[
                    "private /h",
                    "private /h/s",
                    "ro /h/s/deep",
                    "/h/s/link -> other",
                    "rw /h/s/open",
                    "ro /h/s/other",
                    "closed /h/s",
                ][..],
            ),
            // The host can create the file later.
            (
                &[("/h/s", ReadOnly)],
                "/h/s/later",
                &[
                    "private /h/s",
                    "ro /h/s/closed",
                    "ro /h/s/deep",
                    "ro /h/s/key",
                    "/h/s/link -> other",
                    "ro /h/s/open",
                    "ro /h/s/other",
                    "closed /h/s",
                ],
            ),
            // A closed folder in a writable one keeps its place.
            (
                &[("/h", Writable), ("/h/s", Protected), ("/h/s/deep", Hidden)],
                "/h/s/key",
                &[
                    "rw /h",
                    "private /h/s",
                    "ro /h/s/closed",
                    "/h/s/link -> other",
                    "ro /h/s/open",
                    "ro /h/s/other",
                    "closed /h/s",
                ],
            ),
            // The folder is private or absent already.
            (&[("/h", Private)], "/h/s/key", &["private /h"]),
            (
                &[("/h", ReadOnly), ("/h/s", MASKED)],
                "/h/s/key",
                &["ro /h", "private /h/s"],
            ),
            (
                &[("/h", ReadOnly), ("/h/s", Hidden)],
                "/h/s/key",
                &["ro /h", "private /h/s", "closed /h/s"],
            ),
        ] {
            let mut list = entries(lists);
            for (path, role) in covered(file, Role::Secret, &names) {
                list.extend(entries(&[(path.as_str(), role)]));
            }
            let layout = host.layout(&list, "/").expect("a layout");
            assert_eq!(mounts(&layout), expected, "{file}: {lists:?}");
        }
    }

    /// VERIFIES tokens:secret-file-is-hidden-in-the-jail
    #[test]
    fn a_secret_in_a_writable_folder_stops_the_start() {
        let host = FakeHost::new(&["/h/w/", "/h/r/.git/", "/h/r/sub/", "/h/r/closed/key"]);
        for (lists, file, expected) in [
            // The file does not need to exist.
            (
                &[("/h/w", Writable)][..],
                "/h/w/key",
                Some(Refusal::Secret {
                    path: "/h/w/key".into(),
                    place: "/h/w".into(),
                    what: "folder",
                }),
            ),
            (
                &[("/h/r", Writable), ("/h/r/closed", ReadOnly)],
                "/h/r/closed/key",
                Some(Refusal::Secret {
                    path: "/h/r/closed/key".into(),
                    place: "/h/r".into(),
                    what: "repository",
                }),
            ),
            (
                &[("/h/r/sub", Writable)],
                "/h/r/sub/key",
                Some(Refusal::Secret {
                    path: "/h/r/sub/key".into(),
                    place: "/h/r".into(),
                    what: "repository",
                }),
            ),
            // Only the root, or only the git folder, is open.
            (
                &[
                    ("/h/r", Writable),
                    ("/h/r/.git", ReadOnly),
                    ("/h/r/closed", ReadOnly),
                ],
                "/h/r/closed/key",
                Some(Refusal::Secret {
                    path: "/h/r/closed/key".into(),
                    place: "/h/r".into(),
                    what: "repository",
                }),
            ),
            (
                &[("/h/r", ReadOnly), ("/h/r/.git", Writable)],
                "/h/r/closed/key",
                Some(Refusal::Secret {
                    path: "/h/r/closed/key".into(),
                    place: "/h/r".into(),
                    what: "repository",
                }),
            ),
            // The session cannot write the repository.
            (
                &[("/h/r", ReadOnly), ("/h/r/sub", Writable)],
                "/h/r/closed/key",
                None,
            ),
            (
                &[("/h/r/closed/key", ReadOnly)],
                "/h/r/closed/key",
                Some(Refusal::ListedSecret("/h/r/closed/key".into())),
            ),
            // The file is an entry beside a main checkout.
            (
                &[("/h/w", Writable), ("/h/w/key", ReadOnly)],
                "/h/w/key",
                Some(Refusal::Secret {
                    path: "/h/w/key".into(),
                    place: "/h/w".into(),
                    what: "folder",
                }),
            ),
        ] {
            let mut list = entries(lists);
            for (path, role) in covered(file, Role::Secret, &[]) {
                list.extend(entries(&[(path.as_str(), role)]));
            }
            assert_eq!(host.layout(&list, "/").err(), expected, "{file}");
        }
    }

    #[test]
    fn a_client_file_takes_the_place_of_the_file_of_the_host() {
        let host = FakeHost::new(&["/h/c/set", "/h/c/other"]);
        for (view, file, expected) in [
            (
                Private,
                "/h/c/set",
                Ok(&["private /h", "file /h/c/set text"][..]),
            ),
            (
                ReadOnly,
                "/h/c/set",
                Ok(&[
                    "ro /h",
                    "private /h/c",
                    "ro /h/c/other",
                    "file /h/c/set text",
                    "closed /h/c",
                ]),
            ),
            (
                Writable,
                "/h/c/set",
                Err(Refusal::Client {
                    path: "/h/c/set".into(),
                    folder: "/h/c".into(),
                }),
            ),
            (
                ReadOnly,
                "/h/none/set",
                Err(Refusal::NoFolder("/h/none".into())),
            ),
        ] {
            let mut list = entries(&[("/h", view)]);
            for (path, role) in covered(file, Role::Client("text".to_owned()), &["other"]) {
                list.extend(entries(&[(path.as_str(), role)]));
            }
            let found = host.layout(&list, "/").map(|layout| mounts(&layout));
            let expected = expected.map(|it| it.iter().map(|&it| it.to_owned()).collect());
            assert_eq!(found, expected, "{file}");
        }
    }

    /// VERIFIES jail:read-only-inside-writable
    #[test]
    fn a_protected_link_closes_the_place_behind_it() {
        check(
            &["/h/run -> state/run", "/h/state/run/"],
            &[
                ("/h", Private),
                ("/h/state", Writable),
                ("/h/run", Protected),
            ],
            "/",
            &[
                "private /h",
                "/h/run -> state/run",
                "rw /h/state",
                "ro /h/state/run",
            ],
        );
    }

    /// VERIFIES jail:links-stay-links
    #[test]
    fn the_name_servers_show_behind_their_link() {
        let paths = [
            "/etc/resolv.conf -> ../run/names/stub",
            "/run/names/stub -> real",
            "/run/names/real",
        ];
        let list = |path| {
            [
                ("/etc", ReadOnly),
                ("/run", Private),
                (path, Role::NameServers),
            ]
        };
        check(
            &paths,
            &list("/etc/resolv.conf"),
            "/",
            &[
                "ro /etc",
                "private /run",
                "ro /run/names/real",
                "/run/names/stub -> real",
            ],
        );
        let paths = ["/etc/resolv.conf -> /srv/names", "/srv/names", "/run/"];
        check(
            &paths,
            &list("/etc/resolv.conf"),
            "/",
            &["ro /etc", "private /run"],
        );
    }

    /// VERIFIES config:configuration-is-read-only-in-the-jail
    #[test]
    fn a_configuration_file_behind_a_link_keeps_its_folder() {
        check(
            &[
                "/h/.config/ab/config.toml -> /h/P/dots/conf/config.toml",
                "/h/P/dots/conf/config.toml",
            ],
            &[
                ("/h", Private),
                ("/h/P", Projects),
                ("/h/P/dots", Writable),
                ("/h/.config/ab", Role::Configuration),
                ("/h/.config/ab/config.toml", Role::Configuration),
            ],
            "/h/P/dots",
            &[
                "private /h",
                "ro /h/.config/ab",
                "ro /h/P",
                "rw /h/P/dots",
                "rw /h/P/dots/conf",
                "ro /h/P/dots/conf/config.toml",
            ],
        );
    }

    /// VERIFIES jail:read-only-inside-writable
    #[test]
    fn a_hidden_or_masked_link_hides_its_end() {
        let paths = [
            "/h/.foo/login -> /h/P/dots/login",
            "/h/.foo/state -> /h/P/dots/state",
            "/h/P/dots/login",
            "/h/P/dots/state/login",
        ];
        for (entry, expected) in [
            (
                ("/h/.foo/login", Hidden),
                &["private /h", "ro /h/P", "empty /h/P/dots/login"][..],
            ),
            (
                ("/h/.foo/state", MASKED),
                &[
                    "private /h",
                    "/h/.foo/state -> /h/P/dots/state",
                    "ro /h/P",
                    "private /h/P/dots/state",
                ],
            ),
        ] {
            let list = [("/h", Private), ("/h/P", Projects), entry];
            check(&paths, &list, "/", expected);
        }
    }
}
