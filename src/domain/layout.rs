//! The layout of the jail: what a command sees of the host.
//!
//! Each list that names a path gives an [`Entry`]. The links on the way of a
//! path stay links, and each view stands at the real place of the path. So one
//! place has one view, whatever name a list has for it:
//!
//! - At one place, the strongest [`View`] wins.
//! - Below a hidden place, nothing else counts.
//! - Elsewhere, the closest place above a path decides.

#[cfg(test)]
mod fake;
mod links;
mod views;

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

use self::links::{Way, follow};
pub use self::links::{behind_links, broken_link, link_below, places, real, real_place};
use self::views::{View, Views};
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
    for way in &ways {
        views.keep(way);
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

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::Role::{Hidden, Private, Projects, Protected, ReadOnly, Writable};
    use super::fake::{FakeHost, MASKED, STATE, entries, mounts};
    use super::*;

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

    /// A closed folder that a session can move with the folder around it.
    fn movable() -> Role {
        Role::Masked {
            free: vec!["/".into()],
            is_created: true,
        }
    }

    /// A closed path of a line that acts only in `/w/a`.
    fn bound() -> Role {
        Role::Masked {
            free: vec!["/w/a".into()],
            is_created: true,
        }
    }

    fn role() -> impl Strategy<Value = Role> {
        prop::sample::select(vec![
            Private,
            ReadOnly,
            Writable,
            Protected,
            Hidden,
            MASKED,
            STATE,
            movable(),
        ])
    }

    /// A place that a mount of a folder above it covers later.
    fn covered(mounts: &[String]) -> Option<&str> {
        let places = mounts.iter().filter_map(|it| it.split(' ').nth(1));
        let places: Vec<&str> = places.collect();
        let mut earlier = places.iter().enumerate();
        let is_covered = |(index, place): &(usize, &&str)| {
            let mut later = places[*index..].iter().filter(|it| it != place);
            later.any(|it| Path::new(place).starts_with(it))
        };
        earlier.find(is_covered).map(|(_, place)| *place)
    }

    /// What the last word of the lists gives at a path, read from the top down.
    fn access(list: &[(&str, Role)], path: &str) -> &'static str {
        let mut access = "none";
        let mut folders: Vec<&Path> = Path::new(path).ancestors().collect();
        folders.reverse();
        for folder in folders {
            let roles = list.iter().filter(|(place, _)| Path::new(place) == folder);
            let roles: Vec<&Role> = roles.map(|(_, role)| role).collect();
            let is_file = folder.ends_with("f");
            let is_masked = roles.contains(&&movable()) || roles.contains(&&bound());
            if roles.contains(&&Hidden) || is_file && is_masked {
                return "none";
            }
            let is_closed = |it: &&&Role| matches!(it, Role::Masked { .. } | Role::Client(_));
            if roles.iter().any(|it| is_closed(&it)) {
                access = "none";
            } else if roles.contains(&&ReadOnly) || roles.contains(&&Role::ConfigurationFolder) {
                access = "ro";
            } else if roles.contains(&&Writable) {
                access = "rw";
            } else if roles.contains(&&Private) {
                access = "none";
            }
            let is_kept = |it: &&Role| matches!(it, Protected | Role::Guarded(_));
            if access == "rw" && roles.into_iter().any(|it| is_kept(&it)) {
                access = "ro";
            }
        }
        access
    }

    /// A place below `/w` with its role. A client file is always a file, and a line can
    /// hide a file or a folder.
    fn inside() -> impl Strategy<Value = (String, Role)> {
        let role = prop::sample::select(vec![
            Private,
            ReadOnly,
            Writable,
            Protected,
            Hidden,
            movable(),
            bound(),
            MASKED,
            Role::ConfigurationFolder,
            Role::Guarded(None),
            Role::GitFolder,
            Role::Client("text".to_owned()),
        ]);
        (place(), role, any::<bool>()).prop_map(|(place, role, is_file)| {
            let is_client = matches!(role, Role::Client(_));
            let end = if is_client || is_file && [movable(), bound()].contains(&role) {
                "/f"
            } else {
                ""
            };
            (format!("/w{place}{end}"), role)
        })
    }

    /// Tells whether a folder with no role of its own must stay in its place: something
    /// in it is closed, and not only by a line or by the protection of a git folder.
    fn stays(list: &[(&str, Role)], folder: &Path) -> bool {
        // A command can move the folder anywhere in the mount around it.
        let is_mount = |it: &&Path| {
            let is_git = list.contains(&(it.to_str().expect("a text"), Role::GitFolder));
            let above = it.parent().and_then(Path::to_str).expect("a parent");
            is_git || access(list, above) != "rw"
        };
        let around = folder.ancestors().skip(1).find(is_mount);
        let is_near = around.is_some_and(|it| it.starts_with("/w/a"));
        let can_move = [Writable, movable(), Role::GitFolder, Role::Guarded(None)];
        let can_move = |role: &Role| can_move.contains(role) || is_near && *role == bound();
        let mut kept = list.iter().filter(|(_, role)| !can_move(role));
        // Another role can open the same place.
        kept.any(|(place, _)| Path::new(place).starts_with(folder) && access(list, place) != "rw")
    }

    /// A git folder or a guarded folder below `/w`, with one more path in it.
    fn repository() -> impl Strategy<Value = [(String, Role); 2]> {
        let roles = vec![
            Protected,
            ReadOnly,
            Hidden,
            movable(),
            bound(),
            Role::Guarded(None),
        ];
        let around = vec![Role::GitFolder, Role::Guarded(None)];
        let roles = (prop::sample::select(roles), prop::sample::select(around));
        (place(), roles).prop_map(|(place, (role, around))| {
            let git = format!("/w{place}/.git");
            [(format!("{git}/a"), role), (git, around)]
        })
    }

    proptest! {
        /// VERIFIES jail:user-extends-the-layout
        /// VERIFIES jail:read-only-inside-writable
        /// VERIFIES write-set:git-hooks-stay-protected
        #[test]
        fn the_last_word_of_the_lists_stands_on_top(
            mut list in prop::collection::vec(inside(), 0..10),
            repositories in prop::collection::vec(repository(), 0..3),
        ) {
            list.extend(repositories.into_iter().flatten());
            list.push(("/w".to_owned(), Writable));
            let mut paths: Vec<String> = Vec::new();
            for (place, _) in &list {
                let folder = place.strip_suffix("/f").unwrap_or(place);
                paths.extend([format!("{folder}/f"), format!("{folder}/a/")]);
            }
            let host: Vec<&str> = paths.iter().map(String::as_str).collect();
            let host = FakeHost::new(&host);
            let mut list: Vec<(&str, Role)> =
                list.iter().map(|(place, role)| (place.as_str(), role.clone())).collect();
            let layout = host.layout(&entries(&list), "/w").or_else(|_| {
                // No session starts with a client file in a writable folder.
                list.retain(|(_, role)| !matches!(role, Role::Client(_)));
                host.layout(&entries(&list), "/w")
            });
            let mounts = mounts(&layout.expect("a layout"));
            prop_assert_eq!(covered(&mounts), None, "{:?}", mounts);
            for path in paths.iter().map(|path| path.trim_end_matches('/')) {
                let shown = shown(&mounts, path);
                let shown = if ["ro", "rw"].contains(&&*shown) { &*shown } else { "none" };
                prop_assert_eq!(shown, access(&list, path), "{}: {:?}", path, mounts);
            }
            // Linux renames no mount point, and each other folder in a writable one.
            let places: Vec<_> = mounts.iter().filter_map(|it| it.split(' ').nth(1)).collect();
            let folders = list.iter().flat_map(|(place, _)| Path::new(place).ancestors().skip(1));
            for folder in folders.filter(|it| it.starts_with("/w")) {
                let name = folder.to_str().expect("a text");
                let has_role = list.iter().any(|(place, _)| *place == name);
                if !has_role && access(&list, name) == "rw" {
                    let is_held = places.contains(&name);
                    prop_assert_eq!(is_held, stays(&list, folder), "{}: {:?}", name, mounts);
                }
            }
        }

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

            prop_assert_eq!(covered(&mounts), None, "{:?}", mounts);

            // Each folder between a writable folder and a closed place in it is a
            // mount point.
            let places: Vec<&str> = mounts.iter().filter_map(|it| it.split(' ').nth(1)).collect();
            for mount in &mounts {
                let (kind, place) = mount.split_once(' ').expect("a mount");
                let parent = Path::new(place).parent().and_then(Path::to_str).expect("a parent");
                let can_move = list.contains(&(place, movable()));
                if kind != "rw" && !can_move && self::shown(&mounts, parent) == "rw" {
                    prop_assert!(places.contains(&parent), "{}: {:?}", place, mounts);
                }
            }
        }
    }
}
