//! The file system of the host.

use std::ffi::{OsStr, OsString};
use std::fs;
use std::io;
use std::os::unix::ffi::OsStrExt as _;
use std::path::{Path, PathBuf};

use rustix::fs::{
    Access, AtFlags, CWD, Dir, FileType, Mode, OFlags, ResolveFlags, accessat, openat2, statat,
};
use rustix::io::Errno;

use crate::domain::layout::Node;

/// Reads files and folders. No function changes one.
pub trait Files {
    /// The content of a file.
    fn read(&self, path: &Path) -> io::Result<Vec<u8>>;
    /// The one line of a file of git, which a session can replace. No link on the
    /// way counts, and a pipe has no content.
    fn line(&self, path: &Path) -> Option<String>;
    /// The whole content of such a file.
    fn content(&self, path: &Path) -> Option<Vec<u8>>;
    /// The names in a folder.
    fn names(&self, folder: &Path) -> io::Result<Vec<OsString>>;
    /// Each entry of a folder, and whether it is a folder itself. No link on the way
    /// counts. A folder that is gone has no entry, and one that the user cannot see
    /// whole is an error.
    fn entries(&self, folder: &Path) -> io::Result<Vec<(OsString, bool)>>;
    /// Tells whether nothing stands at a path. A link to nothing is something:
    /// its user wants the settings that it lost, such as a hidden folder.
    fn is_missing(&self, path: &Path) -> bool;
    /// The absolute path of a folder, with each link followed.
    fn real_folder(&self, path: &Path) -> io::Result<PathBuf>;
    /// What stands at a path. A path that the user cannot look at is missing,
    /// because no command of the user can open it either.
    fn node(&self, path: &Path) -> Node;
}

/// The files of the host.
pub struct HostFiles;

impl Files for HostFiles {
    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        fs::read(path)
    }

    fn line(&self, path: &Path) -> Option<String> {
        super::git::text(path)
    }

    fn content(&self, path: &Path) -> Option<Vec<u8>> {
        super::git::content(path)
    }

    fn names(&self, folder: &Path) -> io::Result<Vec<OsString>> {
        fs::read_dir(folder)?
            .map(|entry| Ok(entry?.file_name()))
            .collect()
    }

    /// SATISFIES jail:links-stay-links
    fn entries(&self, folder: &Path) -> io::Result<Vec<(OsString, bool)>> {
        let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC;
        let open = openat2(CWD, folder, flags, Mode::empty(), ResolveFlags::NO_SYMLINKS);
        let open = match open {
            Err(Errno::NOENT | Errno::NOTDIR) => return Ok(Vec::new()),
            open => open?,
        };
        // A folder with no right to enter still lists its names.
        accessat(&open, ".", Access::EXEC_OK, AtFlags::empty())?;
        let mut names = Vec::new();
        for entry in Dir::read_from(&open)? {
            let entry = entry?;
            let name = entry.file_name();
            if [c".", c".."].contains(&name) {
                continue;
            }
            let kind = match entry.file_type() {
                // Some file systems do not tell the kind here.
                FileType::Unknown => {
                    let found = statat(&open, name, AtFlags::SYMLINK_NOFOLLOW)?;
                    FileType::from_raw_mode(found.st_mode)
                }
                kind => kind,
            };
            let name = OsStr::from_bytes(name.to_bytes()).to_owned();
            names.push((name, kind == FileType::Directory));
        }
        Ok(names)
    }

    fn is_missing(&self, path: &Path) -> bool {
        let is_nothing = |path: &Path| {
            let found = fs::symlink_metadata(path);
            found.is_err_and(|why| why.kind() == io::ErrorKind::NotFound)
        };
        // The deepest part that is there can be a link to nothing.
        let there = path.ancestors().find(|path| !is_nothing(path));
        is_nothing(path) && there.is_none_or(Path::exists)
    }

    fn real_folder(&self, path: &Path) -> io::Result<PathBuf> {
        let real = path.canonicalize()?;
        if real.is_dir() {
            Ok(real)
        } else {
            Err(io::ErrorKind::NotADirectory.into())
        }
    }

    fn node(&self, path: &Path) -> Node {
        match fs::symlink_metadata(path) {
            Ok(found) if found.is_symlink() => {
                fs::read_link(path).map_or(Node::Missing, Node::Link)
            }
            Ok(found) if found.is_dir() => Node::Folder,
            Ok(_) => Node::File,
            Err(_) => Node::Missing,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::{PermissionsExt as _, symlink};

    use super::*;

    /// VERIFIES jail:user-extends-the-layout
    /// VERIFIES jail:links-stay-links
    #[test]
    fn a_folder_gives_each_entry_or_an_error() {
        let folder = tempfile::tempdir().expect("a folder");
        let root = folder.path().canonicalize().expect("a real folder");
        let path = |name: &str| root.join(name);
        fs::create_dir_all(path("a/deep")).expect("a folder");
        fs::write(path("a/file"), "").expect("a file");
        symlink(path("a/deep"), path("a/link")).expect("a link");
        symlink(path("a"), path("link")).expect("a link");

        let mut found = HostFiles.entries(&path("a")).expect("the entries");
        found.sort();
        let expected = [("deep", true), ("file", false), ("link", false)];
        assert_eq!(
            found,
            expected.map(|(name, is_folder)| (name.into(), is_folder))
        );
        // A folder that is gone during the search closes nothing.
        for gone in ["none", "a/file"] {
            assert_eq!(HostFiles.entries(&path(gone)).expect(gone), []);
        }
        assert!(HostFiles.entries(&path("link")).is_err());
        assert!(HostFiles.entries(&path("link/deep")).is_err());
        // The right to list is missing, and then the right to enter.
        for mode in [0o300, 0o600, 0o000] {
            let set = |mode| fs::set_permissions(path("a"), fs::Permissions::from_mode(mode));
            set(mode).expect("the mode");
            let is_error = HostFiles.entries(&path("a")).is_err();
            set(0o700).expect("the mode");
            assert!(is_error, "{mode:o}");
        }
    }

    #[test]
    fn a_link_to_nothing_is_not_missing() {
        let folder = tempfile::tempdir().expect("a folder");
        let path = |name: &str| folder.path().join(name);
        fs::create_dir(path("folder")).expect("a folder");
        symlink(path("folder"), path("link")).expect("a link");
        symlink(path("nothing"), path("broken")).expect("a link");
        for (name, is_missing) in [
            ("folder", false),
            ("link", false),
            ("nothing", true),
            ("nothing/more", true),
            ("folder/more", true),
            ("link/more", true),
            ("broken", false),
            ("broken/more", false),
            ("broken/more/deep", false),
        ] {
            assert_eq!(HostFiles.is_missing(&path(name)), is_missing, "{name}");
        }
    }
}

#[cfg(test)]
pub mod fake {
    use std::collections::{BTreeMap, BTreeSet};

    use super::*;

    /// Files in memory.
    #[derive(Clone, Default)]
    pub struct FakeFiles(
        pub BTreeMap<PathBuf, Vec<u8>>,
        /// Each link with its target. Only `node` knows them.
        BTreeMap<PathBuf, PathBuf>,
    );

    impl FakeFiles {
        pub fn with(mut self, path: &str, content: impl Into<Vec<u8>>) -> Self {
            self.0.insert(PathBuf::from(path), content.into());
            self
        }

        pub fn with_link(mut self, path: &str, target: &str) -> Self {
            self.1.insert(path.into(), target.into());
            self
        }
    }

    impl Files for FakeFiles {
        fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
            let missing = || io::Error::from(io::ErrorKind::NotFound);
            self.0.get(path).cloned().ok_or_else(missing)
        }

        fn line(&self, path: &Path) -> Option<String> {
            let text = String::from_utf8(self.read(path).ok()?).ok()?;
            Some(text.trim_end_matches('\n').to_owned())
        }

        fn content(&self, path: &Path) -> Option<Vec<u8>> {
            self.read(path).ok()
        }

        fn names(&self, folder: &Path) -> io::Result<Vec<OsString>> {
            let inside = self.0.keys().filter(|path| path.parent() == Some(folder));
            Ok(inside
                .filter_map(|path| Some(path.file_name()?.to_owned()))
                .collect())
        }

        fn entries(&self, folder: &Path) -> io::Result<Vec<(OsString, bool)>> {
            let paths = self.0.keys().chain(self.1.keys());
            let below = paths.filter_map(|path| path.strip_prefix(folder).ok()?.iter().next());
            let names: BTreeSet<_> = below.collect();
            let is_folder = |name: &OsStr| self.node(&folder.join(name)) == Node::Folder;
            let names = names.into_iter();
            Ok(names.map(|it| (it.to_owned(), is_folder(it))).collect())
        }

        fn is_missing(&self, path: &Path) -> bool {
            !self.0.keys().any(|file| file.starts_with(path))
        }

        /// Each folder exists, and no path is a link. The current folder is made up.
        fn real_folder(&self, path: &Path) -> io::Result<PathBuf> {
            let is_current = path == Path::new(".");
            Ok(if is_current {
                "/h/Projects/foo".into()
            } else {
                path.to_owned()
            })
        }

        fn node(&self, path: &Path) -> Node {
            if let Some(target) = self.1.get(path) {
                return Node::Link(target.clone());
            }
            if self.0.contains_key(path) {
                Node::File
            } else if self.is_missing(path) {
                Node::Missing
            } else {
                Node::Folder
            }
        }
    }
}
