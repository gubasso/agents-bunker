//! The links on the way of a path to its real place.

use std::collections::VecDeque;
use std::ffi::{OsStr, OsString};
use std::path::{Component, Path, PathBuf};

use super::{Host, Node, Role};

/// The way from a listed path to its real place.
pub(super) struct Way {
    pub(super) path: PathBuf,
    pub(super) role: Role,
    /// Each link on the way, with its target.
    pub(super) links: Vec<(PathBuf, PathBuf)>,
    pub(super) end: PathBuf,
    pub(super) node: Node,
}

/// The most links on one way, as in Linux.
const MOST_LINKS: usize = 40;

pub(super) fn follow(path: &Path, role: Role, host: &Host<'_>) -> Way {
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

pub(super) fn folder_of(path: &Path) -> &Path {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::layout::Refusal;
    use crate::domain::layout::Role::{Hidden, Private, Protected, ReadOnly, Writable};
    use crate::domain::layout::fake::{FakeHost, MASKED, STATE, check, entries, mounts};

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

    #[test]
    fn links_in_a_circle_end() {
        let paths = ["/a -> b", "/b -> a"];
        let list = [("/a/x", ReadOnly), ("/a", Hidden)];
        check(&paths, &list, "/", &["/a -> b", "/b -> a"]);
    }
}
