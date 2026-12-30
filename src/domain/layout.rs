//! The layout of the jail: what a command sees of the host.
//!
//! Each list that names a path gives an [`Entry`]. The links on the way of a
//! path stay links, and each view stands at the real place of the path. So one
//! place has one view, whatever name a list has for it:
//!
//! - At one place, the strongest [`View`] wins.
//! - Below a hidden place, nothing else counts.
//! - Elsewhere, the closest place above a path decides.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::ffi::{OsStr, OsString};
use std::path::{Component, Path, PathBuf};

use super::lines::Line;

/// What stands at a path of the host, with no link followed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Node {
    Missing,
    Folder,
    /// A file, a socket, or a device.
    File,
    Link(PathBuf),
}

/// Tells what stands at a path of the host.
pub type Host<'a> = dyn Fn(&Path) -> Node + 'a;

/// Why a list names a path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Role {
    /// An empty folder that ends with the session.
    Private,
    /// The devices of the jail.
    Devices,
    /// The process table of the host.
    Processes,
    ReadOnly,
    /// A read-only path. The place behind a link counts.
    Followed,
    /// A path that a list shows. It is writable only where the place around it is.
    Shown,
    /// Read-only inside a writable folder, and nothing elsewhere.
    Unwritable,
    /// A path that opens nothing. Only the links on its way count.
    Unopened,
    /// The same for a file or a folder of a project, which is created when it is
    /// missing: a file with this text, or a folder. A command can rename a folder
    /// above it.
    Guarded(Option<&'static str>),
    /// A git folder that stays in its place, where the session writes it.
    GitFolder,
    Writable,
    /// A writable path that the program creates where it is missing.
    State(Node),
    /// A writable place that shows another folder of the host.
    Moved,
    /// Read-only inside a writable folder, and created when it is missing.
    Protected,
    /// A folder of `jail.projects`.
    Projects,
    /// A configuration or catalog file. The file behind a link counts too.
    Configuration,
    /// A folder of configuration or catalog files.
    ConfigurationFolder,
    /// A file of the settings of git. The file behind a link counts too.
    Git,
    /// A login file of git. The jail never shows it.
    Login,
    /// Another file with a secret. The jail never shows it, and no session starts
    /// that can write in its folder.
    Secret,
    /// The git folder of the worktree that holds this file with a secret.
    GitOf(PathBuf),
    /// A file that only the jail has, with its text. No file of the host can take
    /// its place.
    Client(String),
    /// The real folder of a [`Role::Secret`] or a [`Role::Client`], with the names
    /// of its other entries. Where the session reads the folder, a private one
    /// with only these entries stands in its place.
    Covered(Vec<PathBuf>),
    /// The file of the name servers, whose link can lead into `/run`.
    NameServers,
    /// A path that a list hides: an empty private folder, or an empty file.
    Masked {
        /// The folders in which a command can move the path with its folder.
        free: Vec<PathBuf>,
        /// The program creates a missing folder where the session sees its place.
        is_created: bool,
    },
    /// A masked folder that takes no new entry. Where a link
    /// leads to it and the session sees its place, it is only read-only.
    Sealed,
    /// A folder that each session hides, also where it is missing. It is empty where
    /// an agent in use has it, and closed elsewhere.
    Closed {
        in_use: bool,
    },
    Hidden,
}

impl Role {
    /// Tells whether the place behind a link counts, where the path itself is
    /// one. Otherwise the link stays, and the jail opens nothing through it.
    const fn follows(&self) -> bool {
        !matches!(
            self,
            Self::ReadOnly
                | Self::Shown
                | Self::Guarded(_)
                | Self::Secret
                | Self::Client(_)
                | Self::Covered(_)
        )
    }
}

/// A path that a list names.
#[derive(Clone, Debug)]
pub struct Entry {
    pub path: PathBuf,
    pub role: Role,
}

/// How the jail shows a place. The last one is the strongest.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum View {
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

/// Why a session cannot start.
#[derive(Debug, PartialEq, Eq)]
pub enum Refusal {
    /// A command can point a link on the way of the path to another place.
    ChangeableLink { path: PathBuf, link: PathBuf },
    /// A login file is in a folder that the session sees.
    Login { path: PathBuf, folder: PathBuf },
    /// A list opens a file with a secret itself.
    ListedSecret(PathBuf),
    /// A file with a secret is in a place that the session can write. The place is
    /// a folder or a repository.
    Secret {
        path: PathBuf,
        place: PathBuf,
        what: &'static str,
    },
    /// A file that only the jail has is in a folder that the session can write.
    Client { path: PathBuf, folder: PathBuf },
    /// The folder for a file that only the jail has does not exist.
    NoFolder(PathBuf),
    /// A writable path does not exist.
    Missing(PathBuf),
    /// A link on the way to a missing state leads to nothing.
    BrokenLink {
        path: PathBuf,
        link: PathBuf,
        place: PathBuf,
    },
    /// This number of closed files and folders and this number of variables are
    /// together more than `bwrap` can take. The folder directly holds the most of the
    /// closed ones, which are this many.
    TooMany(usize, usize, Option<(PathBuf, usize)>),
    /// The next session trusts a path where nothing stands, and a command can
    /// create it.
    Creatable(&'static str, PathBuf),
}

/// One argument of `bwrap`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Argument {
    Text(OsString),
    /// The number of a descriptor. It is open on this path, with no link
    /// followed, so no link can take the place of the path during the start.
    Open(PathBuf),
    /// The number of a descriptor that gives this text.
    Data(String),
    /// The empty file of the program, by its path. No session can change that path,
    /// and an open file for each hidden one reaches the limit of a process.
    Empty,
}

/// The start of a jail.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Layout {
    /// The folders and the files to create on the host first.
    pub create: Vec<(PathBuf, Node)>,
    /// The missing parts of each git folder: a file with its text, or a folder.
    pub git: Vec<(PathBuf, Option<&'static str>)>,
    /// The arguments of `bwrap`, up to the command.
    pub arguments: Vec<Argument>,
    /// How many files and folders the session hides or protects, by the folder that
    /// directly holds them. Those that the program protects by itself have no folder.
    closed: BTreeMap<Option<PathBuf>, usize>,
}

/// The folder that proves the jail, beside its variable.
pub const MARK: &str = "/run/agents-bunker";

/// Gives the whole layout of a session that starts in the real folder `start`, and
/// that gets this number of `variables`.
///
/// SATISFIES jail:unlisted-path-is-absent
/// SATISFIES jail:network-and-processes-are-shared
pub fn layout(
    entries: &[Entry],
    start: &Path,
    new_terminal_session: bool,
    variables: usize,
    host: &Host<'_>,
) -> Result<Layout, Refusal> {
    let (ways, mut views) = views(entries, host);
    judge(&ways, &mut views, host)?;
    let mut layout = Layout::default();
    // The user namespace also closes the files of each host process in `/proc`.
    layout.add(["--unshare-user", "--unshare-ipc", "--die-with-parent"]);
    if new_terminal_session {
        layout.add(["--new-session"]);
    }
    layout.mount(views, host);
    layout.add(["--dir", MARK, "--chdir"]);
    layout.add([start, Path::new("--")]);
    // Each variable takes three: `--setenv`, its name, and its value.
    if layout.arguments.len() + 3 * variables > MOST_ARGUMENTS {
        let closed = layout.closed.values().sum();
        let folders = layout.closed.into_iter();
        let folders = folders.filter_map(|(folder, count)| Some((folder?, count)));
        let most = folders.max_by_key(|(_, count)| *count);
        return Err(Refusal::TooMany(closed, variables, most));
    }
    Ok(layout)
}

/// The arguments of `bwrap` for a layout and the variables. It takes 9000, and the
/// rest is for the command and for the files that each start opens.
const MOST_ARGUMENTS: usize = 8900;

/// Decides the view of each place.
fn views(entries: &[Entry], host: &Host<'_>) -> (Vec<Way>, Views) {
    let ways = entries
        .iter()
        .map(|entry| follow(&entry.path, entry.role.clone(), host));
    let ways: Vec<Way> = ways.collect();
    let depends = |way: &&Way| {
        matches!(
            way.role,
            Role::Protected
                | Role::Sealed
                | Role::Shown
                | Role::Unwritable
                | Role::Guarded(_)
                | Role::GitFolder
        )
    };

    let mut views = Views::default();
    for way in ways.iter().filter(|way| !depends(way)) {
        views.add(way);
    }
    // A folder comes before each path in it.
    let mut others: Vec<&Way> = ways.iter().filter(depends).collect();
    others.sort_by_key(|way| &way.end);
    for way in others {
        match way.role {
            Role::Shown => views.show(way),
            Role::Protected | Role::Unwritable | Role::Guarded(_) | Role::GitFolder
                if !views.is_writable(&way.end) => {}
            _ => views.add(way),
        }
    }
    views.close_hidden();
    (ways, views)
}

/// Refuses a layout that lets a session reach or change more than its lists say.
fn judge(ways: &[Way], views: &mut Views, host: &Host<'_>) -> Result<(), Refusal> {
    // A mask over the file alone can end when the host replaces the file.
    // SATISFIES jail:layout-has-safe-defaults
    let is_seen = |way: &&Way| {
        way.role == Role::Login && host(&way.path) != Node::Missing && views.shows(&way.end)
    };
    if let Some(way) = ways.iter().find(is_seen) {
        return Err(Refusal::Login {
            path: way.path.clone(),
            folder: way.end.parent().unwrap_or(&way.end).to_owned(),
        });
    }

    let mut judged = ways.iter();
    if let Some((way, link)) = judged.find_map(|way| Some((way, views.changeable_link(way)?))) {
        return Err(Refusal::ChangeableLink {
            path: way.path.clone(),
            link: link.to_owned(),
        });
    }
    // SATISFIES config:configuration-is-read-only-in-the-jail
    // SATISFIES jail:read-only-inside-writable
    let is_trusted = |way: &&Way| {
        matches!(
            way.role,
            Role::ConfigurationFolder | Role::Git | Role::Sealed
        )
    };
    let mut missing = ways.iter().filter(|way| way.node == Node::Missing);
    if let Some(way) = missing.find(|way| is_trusted(way) && views.is_writable(&way.end)) {
        let is_file = way.role == Role::Git && !way.path.ends_with("hooks");
        let kind = if is_file { "file" } else { "folder" };
        return Err(Refusal::Creatable(kind, way.path.clone()));
    }
    // SATISFIES jail:missing-path-is-handled-by-its-kind
    for way in ways.iter().filter(|way| way.node == Node::Missing) {
        let path = way.path.clone();
        match way.role {
            Role::Writable => return Err(Refusal::Missing(path)),
            Role::State(_) => {
                if let Some((link, place)) = broken_link(&path, host) {
                    return Err(Refusal::BrokenLink { path, link, place });
                }
            }
            _ => {}
        }
    }
    for way in ways {
        views.judge(way, host)?;
    }
    for way in ways {
        views.cover(way, ways, host);
    }
    Ok(())
}

/// The places in which some session can write.
pub struct Open(Views, Vec<Line>);

impl Open {
    pub fn new(places: &[PathBuf], names: Vec<Line>, host: &Host<'_>) -> Self {
        let mut views = Views::default();
        for place in places {
            views.set(&follow(place, Role::Writable, host).end, View::Writable);
        }
        Self(views, names)
    }

    /// The real place of a path, what stands there, and the link on its way that a
    /// session can change.
    /// SATISFIES jail:links-stay-links
    pub fn real(&self, path: &Path, host: &Host<'_>) -> (PathBuf, Node, Option<PathBuf>) {
        let way = follow(path, Role::Writable, host);
        // The folder of the link, or one above it, can have a name that a line opens.
        let is_named = |link: &&Path| {
            let mut above = link.ancestors().skip(1);
            above.any(|folder| self.1.iter().any(|line| line.names(folder)))
        };
        let mut links = way.links.iter().map(|(link, _)| link.as_path());
        let link = self.0.changeable_link(&way);
        let link = link.or_else(|| links.find(is_named)).map(Path::to_owned);
        (way.end, way.node, link)
    }
}

/// The way from a listed path to its real place.
struct Way {
    path: PathBuf,
    role: Role,
    /// Each link on the way, with its target.
    links: Vec<(PathBuf, PathBuf)>,
    end: PathBuf,
    node: Node,
}

/// The most links on one way, as in Linux.
const MOST_LINKS: usize = 40;

fn follow(path: &Path, role: Role, host: &Host<'_>) -> Way {
    let mut links = Vec::new();
    let mut end = PathBuf::from("/");
    let mut rest = parts(path);
    while let Some(part) = rest.pop_front() {
        if part == OsStr::new("..") {
            end.pop();
            continue;
        }
        let next = end.join(part);
        match host(&next) {
            Node::Link(target)
                if (role.follows() || !rest.is_empty()) && links.len() < MOST_LINKS =>
            {
                if target.is_absolute() {
                    end = PathBuf::from("/");
                }
                let mut parts = parts(&target);
                parts.append(&mut rest);
                rest = parts;
                links.push((next, target));
            }
            _ => end = next,
        }
    }
    let node = host(&end);
    Way {
        path: path.to_owned(),
        role,
        links,
        end,
        node,
    }
}

/// The real place of a path, and what stands there. Where `follows` is not set, a link
/// at the path itself stays.
/// SATISFIES jail:links-stay-links
pub fn real(path: &Path, follows: bool, host: &Host<'_>) -> (PathBuf, Node) {
    let role = if follows { Role::Writable } else { Role::Shown };
    let way = follow(path, role, host);
    (way.end, way.node)
}

/// What stands at the end of each link of a path.
pub fn behind_links(path: &Path, host: &Host<'_>) -> Node {
    real(path, true, host).1
}

/// The first link on the way of a path that leads to nothing, with the missing place. The
/// program creates no such place.
pub fn broken_link(path: &Path, host: &Host<'_>) -> Option<(PathBuf, PathBuf)> {
    let links = follow(path, Role::Writable, host).links.into_iter();
    let ends = links.map(|(link, _)| (real(&link, true, host), link));
    let mut broken = ends.filter(|((_, node), _)| *node == Node::Missing);
    broken.next().map(|((place, _), link)| (link, place))
}

/// Each place of a file: its own one, and the one behind each link that stands
/// for it. No folder on the way to a place is a link.
pub fn places(path: &Path, host: &Host<'_>) -> Vec<PathBuf> {
    let mut places = Vec::new();
    let mut next = path.to_owned();
    while places.len() <= MOST_LINKS {
        let way = follow(&next, Role::Secret, host);
        places.push(way.end.clone());
        let Node::Link(target) = way.node else {
            break;
        };
        next = folder_of(&way.end).join(target);
    }
    places
}

fn folder_of(path: &Path) -> &Path {
    path.parent().unwrap_or(path)
}

/// The real place of a path. Only the links on the way to a folder of the projects
/// count, because a session can possibly change another one. So a path with another
/// link has no place.
/// SATISFIES jail:links-stay-links
/// SATISFIES write-set:session-writes-its-repository
pub fn real_place(path: &Path, projects: &[PathBuf], host: &Host<'_>) -> Option<PathBuf> {
    let way = follow(path, Role::Hidden, host);
    let projects = projects.iter();
    let known = projects.flat_map(|folder| follow(folder, Role::Hidden, host).links);
    let known: Vec<_> = known.collect();
    let is_known = way.links.iter().all(|link| known.contains(link));
    is_known.then_some(way.end)
}

/// The first link on the way of a path that stands in one of these folders. A session can
/// make such a link, so no path opens the place behind it.
/// SATISFIES jail:links-stay-links
pub fn link_below(path: &Path, projects: &[PathBuf], host: &Host<'_>) -> Option<PathBuf> {
    let is_below = |link: &PathBuf| {
        let mut projects = projects.iter();
        projects.any(|it| link.starts_with(real(it, true, host).0))
    };
    let links = follow(path, Role::Hidden, host).links.into_iter();
    links.map(|(link, _)| link).find(is_below)
}

/// The names and the `..` parts of a path.
fn parts(path: &Path) -> VecDeque<OsString> {
    path.components()
        .filter(|part| matches!(part, Component::Normal(_) | Component::ParentDir))
        .map(|part| part.as_os_str().to_owned())
        .collect()
}

/// The view of each place. The order of the paths puts a folder before each
/// path in it, which is the order of the mounts.
#[derive(Default)]
struct Views {
    at: BTreeMap<PathBuf, View>,
    /// Each place of a [`Role::Moved`], a [`Role::Closed`], and a [`Role::GitFolder`].
    marked: BTreeSet<PathBuf>,
    /// Each place of a missing [`Role::State`] that is a file.
    files: BTreeSet<PathBuf>,
    /// The text that each [`Role::Guarded`] gets where it is missing.
    texts: BTreeMap<PathBuf, Option<&'static str>>,
    /// The folders in which a [`Role::Masked`], a [`Role::Guarded`], or a
    /// [`Role::GitFolder`] can move.
    free: BTreeMap<PathBuf, Vec<PathBuf>>,
    /// Each place that the program protects by itself.
    own: BTreeSet<PathBuf>,
}

impl Views {
    /// The one place that decides which of two views wins.
    fn set(&mut self, place: &Path, view: View) {
        let known = self.at.entry(place.to_owned());
        let known = known.or_insert_with(|| view.clone());
        if *known < view {
            *known = view;
        }
    }

    fn add(&mut self, way: &Way) {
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
            Role::Masked { free, .. } => {
                self.free.insert(way.end.clone(), free.clone());
            }
            // SATISFIES write-set:git-hooks-stay-protected
            Role::Guarded(text) => {
                self.free.insert(way.end.clone(), vec!["/".into()]);
                self.texts.insert(way.end.clone(), *text);
                self.own.insert(way.end.clone());
            }
            Role::GitFolder => {
                self.free.insert(way.end.clone(), vec!["/".into()]);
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

    /// Shows a path as the closest visible place above it. A hidden folder between them
    /// changes nothing for writing.
    /// SATISFIES jail:user-extends-the-layout
    fn show(&mut self, way: &Way) {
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
    fn is_writable(&self, path: &Path) -> bool {
        self.at(path) == Some(&View::Writable)
    }

    /// Refuses a session that no private folder can keep away from a file with a
    /// secret, or from the file of the host at the place of a client file.
    /// SATISFIES tokens:secret-file-is-hidden-in-the-jail
    fn judge(&self, way: &Way, host: &Host<'_>) -> Result<(), Refusal> {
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
    fn cover(&mut self, way: &Way, ways: &[Way], host: &Host<'_>) {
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
    fn shows(&self, path: &Path) -> bool {
        let view = |place| self.at.get(place).filter(|view| **view != View::Sealed);
        let above = path.ancestors().skip(1).find_map(view);
        let mut views = [view(path), above].into_iter().flatten();
        views.any(|view| matches!(view, View::ReadOnly | View::Writable))
    }

    /// Removes each view below a hidden place.
    /// SATISFIES jail:user-extends-the-layout
    fn close_hidden(&mut self) {
        let is_hidden =
            |(place, view): (&PathBuf, &View)| (*view == View::Hidden).then(|| place.clone());
        let hidden: BTreeSet<PathBuf> = self.at.iter().filter_map(is_hidden).collect();
        self.at
            .retain(|place, _| !place.ancestors().skip(1).any(|top| hidden.contains(top)));
    }

    /// A link on the way that stands in a writable folder of the host. A masked folder
    /// around the link protects it in this session only, so it does not count. No line
    /// stops for a link that only its wildcard matches.
    /// SATISFIES jail:read-only-inside-writable
    fn changeable_link<'a>(&self, way: &'a Way) -> Option<&'a Path> {
        let is_link = matches!(way.node, Node::Link(_)) && way.role != Role::Shown;
        let links = way.links.iter().map(|(link, _)| link.as_path());
        let mut links = links.chain(is_link.then_some(way.end.as_path()));
        let is_open = |folder: &Path| {
            let view = self.at.get(folder).filter(|view| **view != View::Masked)?;
            Some(*view == View::Writable)
        };
        links.find(|link| link.ancestors().skip(1).find_map(is_open) == Some(true))
    }
}

impl Layout {
    fn add<T: Into<OsString>>(&mut self, texts: impl IntoIterator<Item = T>) {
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
    fn mount(&mut self, views: Views, host: &Host<'_>) {
        let mut mounted = Views::default();
        let mut held = BTreeSet::new();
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
            let free = views.free.get(&place).into_iter().flatten();
            let can_move = matches!(view, View::ReadOnly | View::Masked | View::Hidden)
                || views.free.contains_key(&place);
            if can_move && shows_host {
                // SATISFIES jail:user-extends-the-layout
                let folder = (!views.own.contains(&place)).then(|| folder_of(&place).to_owned());
                *self.closed.entry(folder).or_default() += 1;
            }
            let mut free = free.filter(|_| can_move);
            let top = place
                .ancestors()
                .skip(1)
                .find(|it| mounted.at.contains_key(*it));
            let is_free = free.any(|folder| top.is_some_and(|top| top.starts_with(folder)));
            if around == Some(&View::Writable) && !is_free {
                self.hold(&mounted, &place, &mut held);
            }
            if view == View::Sealed {
                sealed.push(place.clone());
            }
            self.show(&place, &view, host);
            mounted.at.insert(place, view);
        }
        // The mount of a part needs a new entry, so this comes last.
        for place in sealed {
            self.add([OsStr::new("--remount-ro"), place.as_os_str()]);
        }
    }

    /// Mounts each folder between a closed place and the writable folder around
    /// it onto itself, because Linux refuses to rename a mount point.
    /// SATISFIES jail:read-only-inside-writable
    fn hold(&mut self, mounted: &Views, place: &Path, held: &mut BTreeSet<PathBuf>) {
        let above = place.ancestors().skip(1);
        let mut between: Vec<&Path> = above
            .take_while(|folder| !mounted.at.contains_key(*folder))
            .collect();
        between.reverse();
        for folder in between {
            if held.insert(folder.to_owned()) {
                self.bind("--bind-fd", folder);
            }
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
    use proptest::prelude::*;

    use super::Role::{Hidden, Private, Projects, Protected, ReadOnly, Writable};
    use super::*;

    /// A host with these paths. A path that ends in `/` is a folder, `a -> b` is
    /// a link, and each folder above a path exists.
    struct FakeHost(BTreeMap<PathBuf, Node>);

    impl FakeHost {
        fn new(paths: &[&str]) -> Self {
            let mut nodes = BTreeMap::from([(PathBuf::from("/"), Node::Folder)]);
            for text in paths {
                let (path, node) = match text.split_once(" -> ") {
                    Some((path, target)) => (path, Node::Link(target.into())),
                    None if text.ends_with('/') => (*text, Node::Folder),
                    None => (*text, Node::File),
                };
                let path: PathBuf = Path::new(path).components().collect();
                for folder in path.ancestors().skip(1) {
                    nodes.insert(folder.to_owned(), Node::Folder);
                }
                nodes.insert(path, node);
            }
            Self(nodes)
        }

        fn node(&self, path: &Path) -> Node {
            self.0.get(path).cloned().unwrap_or(Node::Missing)
        }

        fn layout(&self, entries: &[Entry], start: &str) -> Result<Layout, Refusal> {
            self.layout_with(entries, start, 0)
        }

        fn layout_with(
            &self,
            entries: &[Entry],
            start: &str,
            variables: usize,
        ) -> Result<Layout, Refusal> {
            let node = |path: &Path| self.node(path);
            layout(entries, Path::new(start), false, variables, &node)
        }
    }

    fn entries(list: &[(&str, Role)]) -> Vec<Entry> {
        let entry = |(path, role): &(&str, Role)| Entry {
            path: path.into(),
            role: role.clone(),
        };
        list.iter().map(entry).collect()
    }

    /// Each mount as `<kind> <place>`, in the order of `bwrap`.
    fn mounts(layout: &Layout) -> Vec<String> {
        let mut texts = layout.arguments.iter().map(|argument| match argument {
            Argument::Text(text) => text.to_string_lossy().into_owned(),
            Argument::Open(path) => format!("fd:{}", path.display()),
            Argument::Data(text) => text.clone(),
            Argument::Empty => "empty".to_owned(),
        });
        let mut mounts = Vec::new();
        while let Some(option) = texts.next() {
            let mut value = || texts.next().unwrap_or_default();
            mounts.push(match &*option {
                "--bind-fd" | "--ro-bind-fd" => {
                    let (source, place) = (value(), value());
                    assert_eq!(source, format!("fd:{place}"));
                    let kind = if option == "--bind-fd" { "rw" } else { "ro" };
                    format!("{kind} {place}")
                }
                "--ro-bind" => format!("{} {}", value(), value()),
                "--symlink" => {
                    let target = value();
                    format!("{} -> {target}", value())
                }
                "--file" => {
                    let text = value();
                    format!("file {} {text}", value())
                }
                "--tmpfs" => format!("private {}", value()),
                "--remount-ro" => format!("closed {}", value()),
                "--perms" => {
                    value();
                    continue;
                }
                "--dir" => break,
                _ => continue,
            });
        }
        mounts
    }

    #[track_caller]
    fn check(paths: &[&str], list: &[(&str, Role)], start: &str, expected: &[&str]) {
        let layout = FakeHost::new(paths).layout(&entries(list), start);
        assert_eq!(mounts(&layout.expect("a layout")), expected);
    }

    const MASKED: Role = Role::Masked {
        free: Vec::new(),
        is_created: true,
    };
    const STATE: Role = Role::State(Node::Folder);

    /// VERIFIES jail:network-and-processes-are-shared
    /// VERIFIES program:terminal-takes-no-input-from-the-jail
    #[test]
    fn the_options_share_the_network_and_the_processes() {
        let list = entries(&[("/dev", Role::Devices), ("/proc", Role::Processes)]);
        let host = FakeHost::new(&["/dev/", "/proc/"]);
        for new_session in [false, true] {
            let layout = layout(&list, Path::new("/p"), new_session, 0, &|path| {
                host.node(path)
            });
            let texts = layout.expect("a layout").arguments;
            let texts = texts.into_iter().map(|argument| match argument {
                Argument::Text(text) => text.into_string().expect("a text"),
                other => panic!("{other:?} is open"),
            });
            let expected = "--unshare-user --unshare-ipc --die-with-parent --new-session \
                --dev /dev --bind /proc /proc --dir /run/agents-bunker --chdir /p --";
            let expected = expected.split(' ');
            let expected = expected.filter(|text| new_session || *text != "--new-session");
            assert_eq!(texts.collect::<Vec<_>>(), expected.collect::<Vec<_>>());
        }
    }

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

    /// VERIFIES jail:user-extends-the-layout
    #[test]
    fn more_hidden_files_than_fit_stop_the_start() {
        for (count, variables, starts) in [
            (2900, 0, true),
            (3000, 0, false),
            (2900, 165, false),
            (2750, 165, true),
            (1, 3000, false),
        ] {
            let names: Vec<String> = (0..count).map(|it| format!("/h/{it}")).collect();
            let names: Vec<&str> = names.iter().map(String::as_str).collect();
            let hidden = names.iter().map(|name| (*name, MASKED));
            let list: Vec<_> = std::iter::once(("/h", ReadOnly)).chain(hidden).collect();
            let result = FakeHost::new(&names).layout_with(&entries(&list), "/", variables);
            assert_eq!(result.is_ok(), starts, "{count} {variables}");
            let most = Some(("/h".into(), count));
            assert!(starts || result == Err(Refusal::TooMany(count, variables, most)));
        }

        // What the program protects by itself counts in no folder.
        let host = FakeHost::new(&["/h/r/.git/config", "/h/closed/", "/h/c/file", "/h/c/one"]);
        let own = [
            ("/h", Writable),
            ("/h/r/.git", Role::GitFolder),
            ("/h/r/.git/config", Role::Guarded(None)),
            ("/h/closed", Protected),
            ("/h/c/file", Role::Configuration),
        ];
        let result = host.layout_with(&entries(&own), "/", 3000);
        assert_eq!(result, Err(Refusal::TooMany(4, 3000, None)));
        let list = [&own[..], &[("/h/c/one", MASKED)]].concat();
        let result = host.layout_with(&entries(&list), "/", 3000);
        let most = Some(("/h/c".into(), 1));
        assert_eq!(result, Err(Refusal::TooMany(5, 3000, most)));
    }

    /// VERIFIES jail:read-only-inside-writable
    #[test]
    fn a_link_beside_the_main_checkout_stops_the_start() {
        let host = FakeHost::new(&["/P/foo/", "/P/link -> /h/private", "/h/private/"]);
        for (beside, stops) in [(Projects, false), (Writable, true)] {
            let list = entries(&[("/P", beside.clone()), ("/P/link", Writable)]);
            let result = host.layout(&list, "/P/foo");
            let (path, link) = ("/P/link".into(), "/P/link".into());
            let refusal = Refusal::ChangeableLink { path, link };
            assert_eq!(result.err(), stops.then_some(refusal), "{beside:?}");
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

    /// VERIFIES tokens:secret-file-is-hidden-in-the-jail
    #[test]
    fn a_file_has_a_place_behind_each_link() {
        let host = FakeHost::new(&[
            "/h/.t -> dots/t",
            "/h/dots/t/key -> ../../P/key",
            "/h/P/key -> /store/key",
            "/round -> round",
        ]);
        for (path, expected) in [
            (
                "/h/.t/key",
                &["/h/dots/t/key", "/h/P/key", "/store/key"][..],
            ),
            ("/h/none", &["/h/none"]),
        ] {
            let expected: Vec<PathBuf> = expected.iter().map(PathBuf::from).collect();
            assert_eq!(places(Path::new(path), &|it| host.node(it)), expected);
        }
        assert!(places(Path::new("/round"), &|it| host.node(it)).len() > 1);
    }

    /// VERIFIES jail:links-stay-links
    #[test]
    fn a_link_stays_a_link_and_opens_nothing() {
        let paths = [
            "/h/.gitconfig -> ../store/git",
            "/store/git",
            "/h/.config -> dots/config",
            "/h/dots/config/tool/secret/",
            "/bin -> usr/bin",
            "/usr/bin/",
        ];
        for (list, expected) in [
            (
                &[
                    ("/h", Private),
                    ("/h/.gitconfig", ReadOnly),
                    ("/bin", ReadOnly),
                    ("/usr", ReadOnly),
                ][..],
                &[
                    "/bin -> usr/bin",
                    "private /h",
                    "/h/.gitconfig -> ../store/git",
                    "ro /usr",
                ][..],
            ),
            // A path behind a link shows at its real place, where another list
            // can hide a part of it.
            (
                &[
                    ("/h", Private),
                    ("/h/.config/tool", ReadOnly),
                    ("/h/dots/config/tool/secret", Hidden),
                ],
                &[
                    "private /h",
                    "/h/.config -> dots/config",
                    "ro /h/dots/config/tool",
                    "private /h/dots/config/tool/secret",
                    "closed /h/dots/config/tool/secret",
                ],
            ),
            // The host already shows the link.
            (&[("/h", ReadOnly), ("/h/.gitconfig", ReadOnly)], &["ro /h"]),
        ] {
            check(&paths, list, "/", expected);
        }
    }

    /// VERIFIES jail:links-stay-links
    /// VERIFIES jail:missing-path-is-handled-by-its-kind
    #[test]
    fn a_writable_link_opens_the_place_behind_it() {
        let paths = [
            "/h/.cache/foo -> ../there",
            "/h/there/",
            "/h/disk -> /disk",
            "/disk/",
            "/h/two -> disk",
            "/h/gone -> none",
            // The first link is safe, and a command can change the second one.
            "/h/far -> open/link",
            "/h/open/link -> /disk",
        ];
        let list = |path| [("/h", Private), ("/h/open", Writable), (path, Writable)];
        for (path, expected) in [
            (
                "/h/.cache/foo",
                &["/h/.cache/foo -> ../there", "rw /h/open", "rw /h/there"][..],
            ),
            ("/h/disk", &["/h/disk -> /disk", "rw /h/open"]),
            (
                "/h/two",
                &["/h/disk -> /disk", "rw /h/open", "/h/two -> disk"],
            ),
        ] {
            let layout = FakeHost::new(&paths).layout(&entries(&list(path)), "/");
            let mut mounts = mounts(&layout.expect("a layout"));
            let outside = mounts.iter().position(|mount| mount == "rw /disk");
            assert_eq!(outside.is_some(), path != "/h/.cache/foo", "{mounts:?}");
            mounts.retain(|mount| !["rw /disk", "private /h"].contains(&&**mount));
            assert_eq!(mounts, expected);
        }
        let refusal = |path| {
            FakeHost::new(&paths)
                .layout(&entries(&list(path)), "/")
                .err()
        };
        assert_eq!(refusal("/h/gone"), Some(Refusal::Missing("/h/gone".into())));
        let (path, link) = ("/h/far".into(), "/h/open/link".into());
        assert_eq!(
            refusal("/h/far"),
            Some(Refusal::ChangeableLink { path, link })
        );
    }

    /// VERIFIES jail:missing-path-is-handled-by-its-kind
    /// VERIFIES jail:links-stay-links
    #[test]
    fn a_kept_link_opens_the_place_behind_it() {
        let paths = [
            "/h/.foo/old -> /disk/old",
            "/disk/old/run/",
            "/h/.foo/gone -> /disk/gone",
            "/h/.foo/far -> ../open/link",
            "/h/open/link -> /disk/old",
        ];
        let mounts_of = |part, more: &[(&str, Role)]| {
            let list = [
                ("/h", Private),
                ("/h/open", Writable),
                ("/h/.foo", MASKED),
                (&*format!("/h/.foo/{part}"), STATE),
            ];
            let list = entries(&[&list[..], more].concat());
            let layout = FakeHost::new(&paths).layout(&list, "/")?;
            assert_eq!(layout.create.is_empty(), part != "new", "{part}");
            Ok(mounts(&layout))
        };
        let masks = ["private /h", "private /h/.foo"];
        let link = "/h/.foo/old -> /disk/old";
        for (more, expected) in [
            (&[][..], &["rw /disk/old"][..]),
            (&[("/disk/old", Protected)], &["ro /disk/old"]),
            (
                &[("/disk/old/run", Protected)],
                &["rw /disk/old", "ro /disk/old/run"],
            ),
            (&[("/disk/old", Hidden)], &[]),
        ] {
            let found = mounts_of("old", more).expect("a layout");
            let expected = [expected, &[masks[0], masks[1], link, "rw /h/open"]].concat();
            assert_eq!(found, expected, "{more:?}");
        }
        assert!(mounts_of("new", &[]).is_ok());
        let missing = Refusal::BrokenLink {
            path: "/h/.foo/gone".into(),
            link: "/h/.foo/gone".into(),
            place: "/disk/gone".into(),
        };
        assert_eq!(mounts_of("gone", &[]), Err(missing));
        let (path, link) = ("/h/.foo/far".into(), "/h/open/link".into());
        let refusal = Refusal::ChangeableLink { path, link };
        assert_eq!(mounts_of("far", &[]), Err(refusal));
    }

    /// Another session can change a link that this one hides.
    /// VERIFIES jail:read-only-inside-writable
    #[test]
    fn a_kept_link_below_a_writable_folder_stops_the_start() {
        let paths = ["/h/t/foo/old -> /disk/old", "/disk/old/"];
        for (role, stops) in [(Writable, true), (ReadOnly, false), (Private, false)] {
            let list = entries(&[
                ("/h", Private),
                ("/h/t", role.clone()),
                ("/h/t/foo", MASKED),
                ("/h/t/foo/old", STATE),
            ]);
            let result = FakeHost::new(&paths).layout(&list, "/").map(drop);
            let (path, link) = ("/h/t/foo/old".into(), "/h/t/foo/old".into());
            let refusal = Refusal::ChangeableLink { path, link };
            assert_eq!(result.err(), stops.then_some(refusal), "{role:?}");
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

    /// VERIFIES jail:missing-path-is-handled-by-its-kind
    #[test]
    fn a_link_to_nothing_leads_to_nothing() {
        let host = FakeHost::new(&["/a -> b", "/b -> none", "/c -> d", "/d"]);
        for (path, node) in [
            ("/a", Node::Missing),
            ("/a/more", Node::Missing),
            ("/none", Node::Missing),
            ("/c", Node::File),
        ] {
            let found = behind_links(Path::new(path), &|path| host.node(path));
            assert_eq!(found, node, "{path}");
        }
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

    /// VERIFIES jail:read-only-inside-writable
    #[test]
    fn a_link_that_a_command_can_change_stops_the_start() {
        let paths = [
            "/h/t/run -> /h/private",
            "/h/t/now -> /h/private",
            "/h/t/gone -> /h/none",
            "/h/private/run/",
            "/h/conf/config.toml -> /h/t/conf/config.toml",
            "/h/t/conf/config.toml -> real.toml",
            "/h/t/conf/real.toml",
        ];
        for (path, link) in [
            ("/h/t/run", "/h/t/run"),
            ("/h/t/now/run", "/h/t/now"),
            ("/h/t/gone", "/h/t/gone"),
            ("/h/t/gone/run", "/h/t/gone"),
        ] {
            for role in [Protected, ReadOnly, Hidden, Writable, MASKED] {
                let list = entries(&[("/h", Private), ("/h/t", Writable), (path, role)]);
                let refusal = Refusal::ChangeableLink {
                    path: path.into(),
                    link: link.into(),
                };
                assert_eq!(FakeHost::new(&paths).layout(&list, "/"), Err(refusal));
            }
        }
        let list = entries(&[
            ("/h/t", Writable),
            ("/h/conf/config.toml", Role::Configuration),
        ]);
        assert_eq!(
            FakeHost::new(&paths).layout(&list, "/"),
            Err(Refusal::ChangeableLink {
                path: "/h/conf/config.toml".into(),
                link: "/h/t/conf/config.toml".into(),
            })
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

    /// VERIFIES config:configuration-is-read-only-in-the-jail
    #[test]
    fn a_missing_configuration_folder_stops_where_a_command_can_create_it() {
        let paths = ["/h/.config/", "/h/P/dots/", "/h/link -> P/dots/none"];
        for (path, role, stops) in [
            ("/h/.config/ab", Writable, true),
            ("/h/.config/ab/agents", Writable, true),
            ("/h/.config/ab", STATE, true),
            ("/h/.config/ab", MASKED, false),
            ("/h/.config/ab", ReadOnly, false),
            ("/h/.config/ab", Private, false),
            ("/h/P/dots/ab", Private, true),
            ("/h/P/other/ab", Private, false),
            ("/h/link", Private, true),
        ] {
            let list = entries(&[
                ("/h", Private),
                ("/h/P", Projects),
                ("/h/P/dots", Writable),
                ("/h/.config", role.clone()),
                (path, Role::ConfigurationFolder),
            ]);
            let result = FakeHost::new(&paths).layout(&list, "/h/P/dots");
            let refusal = result.err();
            let kind = "folder";
            let expected = stops.then(|| Refusal::Creatable(kind, path.into()));
            assert_eq!(refusal, expected, "{path} {role:?}");
        }
    }

    /// VERIFIES jail:read-only-inside-writable
    #[test]
    fn a_missing_git_path_stops_where_a_command_can_create_it() {
        let paths = ["/h/.config/", "/h/link -> .config/none"];
        for (path, role, kind) in [
            ("/h/.config/git", Role::Sealed, "folder"),
            ("/h/link", Role::Sealed, "folder"),
            ("/h/.config/gitconfig", Role::Git, "file"),
            ("/h/link", Role::Git, "file"),
            ("/h/.config/hooks", Role::Git, "folder"),
        ] {
            for (config, stops) in [(Writable, true), (ReadOnly, false), (Private, false)] {
                let list = entries(&[
                    ("/h", Private),
                    ("/h/.config", config),
                    (path, role.clone()),
                ]);
                let result = FakeHost::new(&paths).layout(&list, "/h");
                if stops {
                    let refusal = Refusal::Creatable(kind, path.into());
                    assert_eq!(result, Err(refusal), "{path} {role:?}");
                } else {
                    // The program creates nothing on the host by itself.
                    let create = result.expect("a layout").create;
                    assert!(create.is_empty(), "{path} {role:?}: {create:?}");
                }
            }
        }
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

    #[test]
    fn links_in_a_circle_end() {
        let paths = ["/a -> b", "/b -> a"];
        let list = [("/a/x", ReadOnly), ("/a", Hidden)];
        check(&paths, &list, "/", &["/a -> b", "/b -> a"]);
    }

    /// What the mounts show at a path, by the last mount above it.
    fn shown(mounts: &[String], path: &str) -> String {
        let above = |mount: &&String| {
            let place = mount.split(' ').nth(1).unwrap_or_default();
            Path::new(path).starts_with(place)
        };
        let last = mounts.iter().rev().find(above);
        last.and_then(|mount| mount.split(' ').next())
            .unwrap_or("absent")
            .to_owned()
    }

    fn place() -> impl Strategy<Value = String> {
        prop::collection::vec(prop::sample::select(vec!["a", "b", "c"]), 1..5)
            .prop_map(|parts| format!("/{}", parts.join("/")))
    }

    fn role() -> impl Strategy<Value = Role> {
        prop::sample::select(vec![
            Private, ReadOnly, Writable, Protected, Hidden, MASKED, STATE,
        ])
    }

    proptest! {
        /// VERIFIES jail:unlisted-path-is-absent
        /// VERIFIES jail:user-extends-the-layout
        /// VERIFIES jail:read-only-inside-writable
        #[test]
        fn each_path_has_the_access_of_its_lists(
            list in prop::collection::vec((place(), role()), 0..8),
            path in place(),
        ) {
            // Each path of the lists exists, as a folder.
            let paths: Vec<String> = list.iter().map(|(path, _)| format!("{path}/a/")).collect();
            let paths: Vec<&str> = paths.iter().map(String::as_str).collect();
            let list: Vec<(&str, Role)> =
                list.iter().map(|(path, role)| (path.as_str(), role.clone())).collect();
            let layout = FakeHost::new(&paths).layout(&entries(&list), "/").expect("a layout");
            let mounts = mounts(&layout);

            let above = |role: &Role| {
                let is_above = |(place, other): &&(&str, Role)| {
                    std::mem::discriminant(other) == std::mem::discriminant(role)
                        && Path::new(&path).starts_with(place)
                };
                list.iter().filter(is_above).count() > 0
            };
            let shown = shown(&mounts, &path);
            if above(&Hidden) {
                prop_assert!(!["ro", "rw"].contains(&&*shown), "{}: {:?}", path, mounts);
            }
            if shown == "rw" {
                prop_assert!(above(&Writable) || above(&STATE), "{}: {:?}", path, mounts);
            }
            if shown == "ro" {
                prop_assert!(above(&ReadOnly) || above(&Protected), "{}: {:?}", path, mounts);
            }

            // Each folder between a writable folder and a closed place in it is a
            // mount point.
            let places: Vec<&str> = mounts.iter().filter_map(|it| it.split(' ').nth(1)).collect();
            for mount in &mounts {
                let (kind, place) = mount.split_once(' ').expect("a mount");
                let parent = Path::new(place).parent().and_then(Path::to_str).expect("a parent");
                if kind != "rw" && self::shown(&mounts, parent) == "rw" {
                    prop_assert!(places.contains(&parent), "{}: {:?}", place, mounts);
                }
            }
        }
    }
}
