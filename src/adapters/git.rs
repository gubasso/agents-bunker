//! The program `git`, which reads the repository of a folder.
//!
//! The folder of a session is not trusted. So the program reads the files of the
//! repository, and git gets only the text of its settings.

use std::collections::BTreeMap;
use std::fs::{File, Metadata};
use std::io::{self, Read as _};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;
use std::time::Duration;

use rustix::fs::OFlags;

use super::bubblewrap::open;
use super::files::{Files as _, HostFiles};
use crate::domain::commondir::OWN;
use crate::domain::layout::{self, Node, real_place};

/// What the program needs to know about a repository.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Repository {
    /// The main checkout, or the folder of a bare repository.
    pub main: PathBuf,
    /// The address of `origin` as the repository holds it, before a rule of git
    /// changes it. It can hold a login, so no output shows it.
    pub origin: Option<String>,
    /// The main checkout, the git folder, and each linked worktree. A place outside the
    /// checkout is one of them only where both sides name each other.
    pub places: Vec<PathBuf>,
    /// The `.git` of the checkout, and the place outside that it leads to, where that
    /// place does not name it back.
    pub one_sided: Option<(PathBuf, PathBuf)>,
}

/// The host has no git.
#[derive(Debug, PartialEq, Eq)]
pub struct NoGit;

pub trait Git {
    /// The repository of a folder. There is none outside of one, and where git
    /// cannot read it, for example because it belongs to another user.
    fn repository(&self, folder: &Path, projects: &[PathBuf]) -> Result<Option<Repository>, NoGit>;
}

/// The git of the host.
pub struct HostGit;

impl Git for HostGit {
    fn repository(&self, folder: &Path, projects: &[PathBuf]) -> Result<Option<Repository>, NoGit> {
        read(folder, projects).or_else(|why| match why.kind() {
            io::ErrorKind::NotFound => Err(NoGit),
            _ => Ok(None),
        })
    }
}

/// Reads the files of the repository. Git itself follows each name in them, with no
/// check that the other side agrees.
/// SATISFIES config:context-comes-from-the-folder
/// SATISFIES jail:links-stay-links
/// SATISFIES write-set:session-writes-its-repository
fn read(folder: &Path, projects: &[PathBuf]) -> io::Result<Option<Repository>> {
    let node = |path: &Path| HostFiles.node(path);
    let is_git_folder = |top: &Path| {
        node(&top.join("HEAD")) == Node::File && node(&top.join("objects")) == Node::Folder
    };
    // A session in a project can possibly write in the folder around the projects.
    let around = projects.iter().filter_map(|path| real(path, projects));
    let around: Vec<PathBuf> = around.filter(|path| folder.starts_with(path)).collect();
    let is_around = |place: &Path| around.iter().any(|path| path.starts_with(place));
    let mut tops = folder.ancestors().filter(|top| !is_around(top));
    let found = tops.find_map(|top| {
        let link = top.join(".git");
        if node(&link) == Node::Missing {
            is_git_folder(top).then(|| (top, top.to_owned()))
        } else {
            Some((top, link))
        }
    });
    let Some((top, link)) = found else {
        return Ok(None);
    };
    let place = leads_to(&link).filter(|place| !place.starts_with(top));
    let alone = Repository {
        main: top.to_owned(),
        origin: None,
        places: vec![top.to_owned()],
        one_sided: place.map(|place| (link.clone(), place)),
    };
    let Some(entry) = git_folder(&link, projects) else {
        return Ok(Some(alone));
    };

    // The entry of a linked worktree is in `worktrees` of the git folder, and it
    // names the `.git` file of the worktree.
    let above = entry.parent().filter(|above| above.ends_with("worktrees"));
    let back = above.and_then(|_| text(&entry.join("gitdir")));
    let git = above.filter(|_| back.is_some()).and_then(Path::parent);
    let git = git.unwrap_or(&entry);
    let back = back.and_then(|back| real(&entry.join(back), projects));
    let Some(settings) = settings(git)? else {
        // Git works in none of these folders.
        return Ok(alone.one_sided.is_some().then_some(alone));
    };
    let counts = link == top || back.as_ref() == Some(&link);
    let checkout = || {
        let checkout = real(&git.join(settings.get("core.worktree")?), projects)?;
        (git_folder(&checkout.join(".git"), projects)? == git).then_some(checkout)
    };
    let is_bare = settings.get("core.bare").is_some_and(|bare| bare == "true");
    let checkout = checkout();
    let is_inside = git.starts_with(top);
    let is_named = counts || is_inside || checkout.as_deref() == Some(top);
    let main = if is_bare && (counts || is_inside) {
        git.to_owned()
    } else if !counts {
        top.to_owned()
    } else if let Some(checkout) = checkout {
        checkout
    } else {
        let above = git.parent().filter(|_| git.ends_with(".git"));
        above.unwrap_or(top).to_owned()
    };
    let main = Some(main).filter(|main| !is_around(main));
    let main = main.unwrap_or_else(|| top.to_owned());
    let origin = settings.get("remote.origin.url").cloned();
    if !is_named {
        return Ok(Some(Repository {
            main,
            origin,
            ..alone
        }));
    }
    let mut places = worktrees(git, projects);
    // SATISFIES write-set:session-writes-its-repository
    places.retain(|tree| !main.starts_with(tree));
    places.extend([main.clone(), git.to_owned()]);
    Ok(Some(Repository {
        main,
        origin,
        places,
        one_sided: None,
    }))
}

/// Each linked worktree of a git folder. Its entry there names its `.git` file, and the
/// file names the entry.
fn worktrees(git: &Path, projects: &[PathBuf]) -> Vec<PathBuf> {
    let folder = git.join("worktrees");
    let entries = HostFiles.entries(&folder).unwrap_or_default().into_iter();
    let tree = |(name, _)| {
        let entry = folder.join(name);
        let link = real(&entry.join(text(&entry.join("gitdir"))?), projects)?;
        let is_named = link.ends_with(".git") && git_folder(&link, projects)? == entry;
        is_named.then(|| link.parent().map(Path::to_owned))?
    };
    entries.filter_map(tree).collect()
}

/// The place behind a `.git` that is a file or a link, wherever it is.
fn leads_to(link: &Path) -> Option<PathBuf> {
    let name = match HostFiles.node(link) {
        Node::Link(target) => target,
        Node::File => text(link)?.strip_prefix("gitdir:")?.trim_start().into(),
        Node::Folder | Node::Missing => return None,
    };
    let host = |path: &Path| HostFiles.node(path);
    Some(layout::real(&link.parent()?.join(name), true, &host).0)
}

/// The folder that `.git` is, or that the file `.git` names.
fn git_folder(link: &Path, projects: &[PathBuf]) -> Option<PathBuf> {
    let place = real(link, projects)?;
    if HostFiles.node(&place) != Node::File {
        return Some(place);
    }
    let name = text(&place)?;
    let name = name.strip_prefix("gitdir:")?.trim_start();
    real(&place.parent()?.join(name), projects)
}

fn real(path: &Path, projects: &[PathBuf]) -> Option<PathBuf> {
    real_place(path, projects, &|path| HostFiles.node(path))
}

/// Opens a file of git with no link followed. A session can put a pipe or a file of any
/// size in its place, so only a regular file of a usual size counts.
fn file(path: &Path) -> Option<File> {
    const MOST: u64 = 1 << 20;
    let flags = OFlags::RDONLY | OFlags::NONBLOCK | OFlags::CLOEXEC;
    let file = File::from(open(path, flags).ok()?);
    let is_usual = |found: Metadata| found.is_file() && found.len() <= MOST;
    file.metadata().is_ok_and(is_usual).then_some(file)
}

/// The one line of a file. Only a start of the file counts.
pub fn text(path: &Path) -> Option<String> {
    let text = io::read_to_string(file(path)?.take(8192)).ok()?;
    Some(text.trim_end_matches('\n').to_owned())
}

/// The whole content of a file.
pub fn content(path: &Path) -> Option<Vec<u8>> {
    let bytes = io::BufReader::new(file(path)?).bytes();
    bytes.collect::<io::Result<_>>().ok()
}

/// Tells whether a `commondir` names its own folder. Another first start can be between the
/// creation of the file and its content, so a part of it gets a second look.
/// SATISFIES write-set:git-hooks-stay-protected
pub fn is_own(look: impl Fn() -> Option<Vec<u8>>) -> bool {
    let mut found = look();
    if found.as_ref().is_some_and(|it| it.len() < OWN.len()) {
        thread::sleep(Duration::from_millis(100));
        found = look();
    }
    found.is_some_and(|it| it == OWN.as_bytes())
}

/// The first value of each setting of a git folder, or nothing where git cannot read
/// them. Git fetches from the first address too. It gets the open file and no variable of
/// the caller, and it follows no include. It starts a pager only for a terminal, and its
/// output is a pipe here.
/// SATISFIES write-set:git-hooks-stay-protected
fn settings(git: &Path) -> io::Result<Option<BTreeMap<String, String>>> {
    let Some(config) = file(&git.join("config")) else {
        return Ok(None);
    };
    let output = Command::new("git")
        .args(["config", "--file", "-", "--no-includes", "-z", "--list"])
        .env_clear()
        .envs(std::env::var_os("PATH").map(|path| ("PATH", path)))
        .current_dir("/")
        .stdin(config)
        .output()?;
    let text = String::from_utf8_lossy(&output.stdout);
    let settings = text.rsplit('\0').filter_map(|text| text.split_once('\n'));
    let settings = settings.map(|(key, value)| (key.to_owned(), value.to_owned()));
    Ok(output.status.success().then(|| settings.collect()))
}

#[cfg(test)]
pub mod fake {
    use super::*;

    /// A git that finds one repository in each folder, or none.
    #[derive(Default)]
    pub struct FakeGit(pub Option<Repository>);

    impl Git for FakeGit {
        fn repository(&self, _: &Path, _: &[PathBuf]) -> Result<Option<Repository>, NoGit> {
            Ok(self.0.clone())
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::fs;

    use rustix::fs::Mode;

    use super::*;

    /// Runs git with no setting and no variable of the caller. The tests run in
    /// a git hook too, where `GIT_DIR` names the repository of the program.
    fn run(folder: &Path, arguments: &str) {
        let status = Command::new("git")
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap_or_default())
            .args(["-c", "user.name=a", "-c", "user.email=a@example.com"])
            .args(arguments.split(' '))
            .current_dir(folder)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .status();
        assert!(status.expect("git").success(), "git {arguments}");
    }

    #[test]
    fn each_folder_of_a_repository_has_its_main_checkout() {
        const ORIGIN: &str = "https://git.example/acme/foo.git";
        let folder = tempfile::tempdir().expect("a folder");
        let root = folder.path().canonicalize().expect("a real folder");
        let path = |name: &str| root.join(name);
        run(&root, "init --quiet foo");
        fs::create_dir(path("foo/inside")).expect("a folder");
        run(&path("foo"), "commit --quiet --allow-empty -m a");
        run(&path("foo"), "worktree add --quiet ../foo@fix");
        run(&path("foo"), &format!("remote add origin {ORIGIN}"));
        // Git fetches from the first address only.
        run(
            &path("foo"),
            "remote set-url --add origin https://b.example/b",
        );
        run(&root, "init --quiet --separate-git-dir apart.git apart");
        run(&root, "clone --quiet --bare foo bare.git");
        run(&path("bare.git"), "worktree add --quiet ../bare@fix");
        fs::create_dir(path("hidden")).expect("a folder");
        run(&root, "clone --quiet --bare foo hidden/.bare");
        fs::write(path("hidden/.git"), "gitdir: ./.bare\n").expect("a file");

        run(&path("apart"), "commit --quiet --allow-empty -m a");
        run(&path("apart"), "worktree add --quiet ../apart@fix");
        run(&root, "init --quiet super");
        run(
            &path("super"),
            "-c protocol.file.allow=always submodule --quiet add ../foo sub",
        );
        run(&path("super/sub"), "worktree add --quiet ../../sub@fix");

        let foo = path("foo").to_string_lossy().into_owned();
        for (folder, main, origin) in [
            ("foo", "foo", Some(ORIGIN)),
            ("foo/inside", "foo", Some(ORIGIN)),
            ("foo/.git", "foo", Some(ORIGIN)),
            ("foo@fix", "foo", Some(ORIGIN)),
            ("apart", "apart", None),
            // Its git folder names no checkout.
            ("apart@fix", "apart@fix", None),
            ("super/sub", "super/sub", Some(&*foo)),
            ("super/.git/modules/sub", "super/sub", Some(&*foo)),
            ("sub@fix", "super/sub", Some(&*foo)),
            ("bare.git", "bare.git", Some(&*foo)),
            ("bare@fix", "bare.git", Some(&*foo)),
            ("hidden", "hidden/.bare", Some(&*foo)),
        ] {
            let found = HostGit.repository(&path(folder), &[]);
            let found = found.expect("git").expect("a repository");
            let expected = (path(main), origin.map(str::to_owned));
            assert_eq!((found.main, found.origin), expected, "{folder}");
        }
        assert_eq!(HostGit.repository(&root, &[]), Ok(None));
    }

    /// Makes a repository in plain files, in the new folder of a test. A path that
    /// ends in `/` is a folder, `a -> b` is a link, and `a = b` is a file.
    fn made(root: &Path, paths: &[&str]) {
        let parent = |path: &Path| {
            fs::create_dir_all(path.parent().expect("a folder")).expect("a folder");
        };
        for text in paths {
            if let Some((link, target)) = text.split_once(" -> ") {
                parent(&root.join(link));
                std::os::unix::fs::symlink(target, root.join(link)).expect("a link");
            } else if let Some((file, content)) = text.split_once(" = ") {
                parent(&root.join(file));
                fs::write(
                    root.join(file),
                    content.replace("ROOT", &root.to_string_lossy()),
                )
                .expect("a file");
            } else {
                fs::create_dir_all(root.join(text)).expect("a folder");
            }
        }
    }

    /// The parts of each git folder.
    fn git_folder(root: &Path, name: &str, config: &str) {
        let part = |part: &str| format!("{name}/{part}");
        let config = format!("{name}/config = {config}");
        let head = part("HEAD = ref: refs/heads/a\n");
        made(root, &[&head, &part("objects/"), &part("refs/"), &config]);
    }

    /// The checkouts of the next test, and the files that name them.
    const CHECKOUTS: &[&str] = &[
        "P/foo/inside/",
        "P/foo@fix/.git = gitdir: ROOT/P/foo/.git/worktrees/fix\n",
        "P/foo/.git/worktrees/fix/gitdir = ROOT/P/foo@fix/.git\n",
        // Git can write relative names.
        "P/foo@two/.git = gitdir: ../foo/.git/worktrees/two\n",
        "P/foo/.git/worktrees/two/gitdir = ../../../../foo@two/.git\n",
        "P/h/.git = gitdir: ./.bare\n",
        "P/h/main/.git = gitdir: ROOT/P/h/.bare/worktrees/main\n",
        "P/h/.bare/worktrees/main/gitdir = ROOT/P/h/main/.git\n",
        "P/foo/lib/.git = gitdir: ../.git/modules/lib\n",
        "P/lib@fix/.git = gitdir: ROOT/P/foo/.git/modules/lib/worktrees/fix\n",
        "P/foo/.git/modules/lib/worktrees/fix/gitdir = ROOT/P/lib@fix/.git\n",
        "P/apart/.git = gitdir: ROOT/P/data\n",
        "P/apart@fix/.git = gitdir: ROOT/P/data/worktrees/fix\n",
        "P/data/worktrees/fix/gitdir = ROOT/P/apart@fix/.git\n",
        "P/evil@fix/.git = gitdir: ROOT/P/evil/.git/worktrees/fix\n",
        "P/evil/.git/worktrees/fix/gitdir = ROOT/P/evil@fix/.git\n",
        // Each of these leads to `bar`, which does not name it back.
        "P/folder/.git = gitdir: ROOT/P/bar/.git\n",
        "P/entry/.git = gitdir: ROOT/P/bar/.git/worktrees/old\n",
        "P/stale/.git = gitdir: ROOT/P/bar/.git/worktrees/gone\n",
        "P/bar/.git/worktrees/old/gitdir = ROOT/P/bar@old/.git\n",
        "P/bar/.git/worktrees/gone/gitdir = ROOT/P/bar@gone/.git\n",
        "P/bar@gone -> stale",
        "P/link/.git -> ../bar/.git",
        "P/common/.git = gitdir: ROOT/P/foo/.git/worktrees/common\n",
        "P/foo/.git/worktrees/common/gitdir = ROOT/P/common/.git\n",
        "P/foo/.git/worktrees/common/commondir = ../../../../bar/.git\n",
        // The folder of the projects moved, and a link leads to it.
        "old -> P",
        "P/moved/.git = gitdir: ROOT/old/foo/.git/worktrees/moved\n",
        "P/foo/.git/worktrees/moved/gitdir = ROOT/old/moved/.git\n",
        // Another link does not count.
        "other -> P",
        "P/other/.git = gitdir: ROOT/other/foo/.git/worktrees/other\n",
        "P/foo/.git/worktrees/other/gitdir = ROOT/P/other/.git\n",
    ];

    /// VERIFIES config:context-comes-from-the-folder
    /// VERIFIES write-set:session-writes-its-repository
    /// VERIFIES write-set:git-hooks-stay-protected
    /// VERIFIES jail:links-stay-links
    #[test]
    fn a_place_counts_where_both_sides_name_each_other() {
        const NAMED: &str = "[core]\n\tbare = false\n[remote \"origin\"]\n\turl = NAME\n";
        const BARE: &str = "[core]\n\tbare = true\n";
        let temporary = tempfile::tempdir().expect("a folder");
        let root = &temporary.path().canonicalize().expect("a real folder");
        for (name, config) in [
            ("P/foo/.git", NAMED.replace("NAME", "foo")),
            ("P/bar/.git", NAMED.replace("NAME", "bar")),
            ("P/h/.bare", BARE.to_owned()),
            ("P/data", NAMED.replace("NAME", "data")),
            (
                "P/foo/.git/modules/lib",
                "[core]\n\tworktree = ../../../lib\n".to_owned(),
            ),
            // A session changed the setting, or the file in its own project.
            ("P/evil/.git", "[core]\n\tworktree = ../../bar\n".to_owned()),
        ] {
            git_folder(root, name, &config);
        }
        made(root, CHECKOUTS);
        let projects = [root.join("old")];
        let of_foo = &["common", "foo", "foo/.git", "foo@fix", "foo@two", "moved"][..];
        let of_h = &["h/.bare", "h/.bare", "h/main"][..];
        let of_lib = &["foo/.git/modules/lib", "foo/lib", "lib@fix"][..];
        let of_evil = &["evil", "evil/.git", "evil@fix"][..];
        for (folder, main, origin, places, away) in [
            ("foo", "foo", Some("foo"), of_foo, None),
            ("foo/inside", "foo", Some("foo"), of_foo, None),
            ("foo@fix", "foo", Some("foo"), of_foo, None),
            ("foo@two", "foo", Some("foo"), of_foo, None),
            ("moved", "foo", Some("foo"), of_foo, None),
            ("common", "foo", Some("foo"), of_foo, None),
            ("h", "h/.bare", None, of_h, None),
            ("h/.bare", "h/.bare", None, of_h, None),
            ("h/main", "h/.bare", None, of_h, None),
            ("foo/lib", "foo/lib", None, of_lib, None),
            ("lib@fix", "foo/lib", None, of_lib, None),
            ("apart", "apart", Some("data"), &["apart"], Some("data")),
            (
                "apart@fix",
                "apart@fix",
                Some("data"),
                &["apart@fix", "data"],
                None,
            ),
            ("evil", "evil", None, of_evil, None),
            ("evil@fix", "evil", None, of_evil, None),
            (
                "folder",
                "folder",
                Some("bar"),
                &["folder"],
                Some("bar/.git"),
            ),
            (
                "entry",
                "entry",
                Some("bar"),
                &["entry"],
                Some("bar/.git/worktrees/old"),
            ),
            (
                "stale",
                "stale",
                Some("bar"),
                &["stale"],
                Some("bar/.git/worktrees/gone"),
            ),
            // No name leads through a link of a session.
            ("link", "link", None, &["link"], Some("bar/.git")),
            (
                "other",
                "other",
                None,
                &["other"],
                Some("foo/.git/worktrees/other"),
            ),
        ] {
            let inside = |name: &str| root.join("P").join(name);
            let found = HostGit.repository(&inside(folder), &projects);
            let mut found = found.expect("git").expect("a repository");
            found.places.sort();
            let expected = Repository {
                main: inside(main),
                origin: origin.map(str::to_owned),
                places: places.iter().map(|it| inside(it)).collect(),
                one_sided: away.map(|it| (inside(folder).join(".git"), inside(it))),
            };
            assert_eq!(found, expected, "{folder}");
        }
    }

    /// VERIFIES write-set:session-writes-its-repository
    #[test]
    fn a_folder_of_the_projects_is_no_repository() {
        const BARE: &str = "[core]\n\tbare = true\n";
        const SELF: &str = "P/foo/.git/gitdir = ROOT/P/foo/.git\n";
        for (git, file, folder, main) in [
            ("P/n.git", "P/.git = gitdir: ./n.git\n", "notes", "notes"),
            ("P/n.git", "P/.git = gitdir: ./n.git\n", "n.git", "n.git"),
            ("P/h/.bare", ".git = gitdir: P/h/.bare\n", "notes", "notes"),
            ("P", "P/notes/", "notes", "notes"),
            // Only an entry in `worktrees` leads to the folder above it.
            ("P", SELF, "foo", "foo"),
            (
                "P/c",
                "P/c/foo/.git/gitdir = ROOT/P/c/foo/.git\n",
                "c/foo",
                "c/foo",
            ),
            (
                "P",
                "P/worktrees/.git/gitdir = ROOT/P/worktrees/.git\n",
                "worktrees",
                "worktrees",
            ),
        ] {
            let temporary = tempfile::tempdir().expect("a folder");
            let root = &temporary.path().canonicalize().expect("a real folder");
            git_folder(root, git, BARE);
            made(root, &["P/notes/", file]);
            if let Some((own, _)) = file.split_once("/gitdir = ") {
                git_folder(root, own, "");
            }
            let projects = [root.join("P")];
            let folder = projects[0].join(folder);
            let found = HostGit.repository(&folder, &projects).expect("git");
            let found = found.map_or(folder, |found| found.main);
            assert_eq!(found, projects[0].join(main), "{git} {file}");
        }
    }

    /// VERIFIES write-set:git-hooks-stay-protected
    #[test]
    fn a_file_that_another_start_writes_gets_a_second_look() {
        for (first, second, is_right) in [
            ("./\n", "", true),
            ("", "./\n", true),
            ("./", "./\n", true),
            ("", "", false),
            (".", "..\n", false),
            ("..\n", "./\n", false),
        ] {
            let looks = Cell::new(0);
            let look = || {
                let before = looks.replace(looks.get() + 1);
                Some(if before == 0 { first } else { second }.into())
            };
            assert_eq!(is_own(look), is_right, "{first:?} {second:?}");
        }
        assert!(!is_own(|| None));
    }

    /// VERIFIES write-set:git-hooks-stay-protected
    #[test]
    fn only_a_regular_file_of_a_usual_size_counts() {
        let folder = tempfile::tempdir().expect("a folder");
        let root = folder.path().canonicalize().expect("a folder");
        for name in ["config", "commondir"] {
            let path = root.join(name);
            fs::write(&path, OWN).expect("a file");
            let file = File::options().write(true).open(&path).expect("a file");
            assert!(is_own(|| content(&path)), "{name}");
            file.set_len(1 << 20).expect("a size");
            assert_eq!(content(&path).map(|it| it.len()), Some(1 << 20), "{name}");
            for size in [(1 << 20) + 1, 1 << 40] {
                file.set_len(size).expect("a size");
                assert_eq!(content(&path), None, "{name}");
            }

            // A pipe with no writer looks like an empty file.
            let pipe = root.join(format!("{name}-pipe"));
            rustix::fs::mkfifoat(rustix::fs::CWD, &pipe, Mode::RWXU).expect("a pipe");
            assert_eq!(content(&pipe), None, "{name}");
        }
    }

    #[test]
    fn a_long_file_is_read_only_in_part() {
        let folder = tempfile::tempdir().expect("a folder");
        let path = folder.path().canonicalize().expect("a folder").join("a");
        fs::write(&path, "a".repeat(100_000)).expect("a file");
        assert_eq!(text(&path).map(|text| text.len()), Some(8192));
    }

    /// Runs a test of this module again, as a git hook of another repository
    /// runs a program.
    #[test]
    fn the_folder_decides_and_no_variable_of_git() {
        const TEST: &str =
            "adapters::git::tests::each_folder_of_a_repository_has_its_main_checkout";
        let folder = tempfile::tempdir().expect("a folder");
        run(folder.path(), "init --quiet .");
        let other = folder.path().join(".git");
        let output = Command::new(std::env::current_exe().expect("the tests"))
            .args(["--exact", TEST])
            .env("GIT_DIR", &other)
            .env("GIT_INDEX_FILE", other.join("index"))
            .output()
            .expect("a run");
        let text = String::from_utf8_lossy(&output.stdout);
        assert!(output.status.success(), "{text}");
        assert!(text.contains("1 passed"), "{text}");
    }

    /// VERIFIES config:context-comes-from-the-folder
    #[test]
    fn a_repository_that_git_cannot_read_has_no_values() {
        let folder = tempfile::tempdir().expect("a folder");
        run(folder.path(), "init --quiet broken");
        for (name, text) in [
            ("broken/.git/config", "[core\n"),
            ("lost/.git", "gitdir: ../nothing\n"),
        ] {
            let file = folder.path().join(name);
            fs::create_dir_all(file.parent().expect("a folder")).expect("a folder");
            fs::write(file, text).expect("a file");
        }
        let root = folder.path().canonicalize().expect("a real folder");
        let find = |name| HostGit.repository(&root.join(name), &[]).expect("git");
        assert_eq!(find("broken"), None);
        // The user moved the repository of this worktree.
        let lost = find("lost").expect("a checkout");
        assert_eq!(lost.main, root.join("lost"));
        let away = (root.join("lost/.git"), root.join("nothing"));
        assert_eq!(lost.one_sided, Some(away));
    }

    /// Runs itself again, once for each `PATH`.
    #[test]
    fn a_missing_git_is_an_error_and_a_broken_one_finds_nothing() {
        const EXPECTED: &str = "EXPECTED";
        if let Ok(expected) = std::env::var(EXPECTED) {
            let folder = std::env::current_dir().expect("a folder");
            let found = HostGit.repository(&folder, &[]);
            assert_eq!(format!("{found:?}"), expected);
            return;
        }
        let folder = tempfile::tempdir().expect("a folder");
        // This file has no right to run.
        fs::write(folder.path().join("git"), "").expect("a file");
        git_folder(folder.path(), "repository", "");
        for (path, expected) in [
            (folder.path().join("none"), "Err(NoGit)"),
            (folder.path().to_owned(), "Ok(None)"),
        ] {
            let name =
                "adapters::git::tests::a_missing_git_is_an_error_and_a_broken_one_finds_nothing";
            let output = Command::new(std::env::current_exe().expect("the tests"))
                .args(["--exact", name])
                .current_dir(folder.path().join("repository"))
                .env("PATH", path)
                .env(EXPECTED, expected)
                .output()
                .expect("a run");
            let text = String::from_utf8_lossy(&output.stdout);
            assert!(output.status.success(), "{text}");
            assert!(text.contains("1 passed"), "{text}");
        }
    }

    #[test]
    fn an_origin_comes_from_the_repository_alone() {
        let folder = tempfile::tempdir().expect("a folder");
        run(folder.path(), "init --quiet .");
        let more = "[remote \"origin\"]\n\turl = https://more.example/a/b\n";
        fs::write(folder.path().join(".git/more"), more).expect("a file");
        let whole = folder.path().join(".git/more");
        for name in ["more", &whole.to_string_lossy()] {
            run(folder.path(), &format!("config include.path {name}"));
            let found = HostGit.repository(folder.path(), &[]);
            let origin = found.expect("an answer").expect("a repository").origin;
            assert_eq!(origin, None, "{name}");
        }
    }
}
