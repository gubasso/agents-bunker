//! The file system of the host.

use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::domain::layout::Node;

/// Reads files and folders. No function changes one.
pub trait Files {
    /// The content of a file.
    fn read(&self, path: &Path) -> io::Result<Vec<u8>>;
    /// The one line of a file of git, which a session can replace. No link on the
    /// way counts, and a pipe has no content.
    fn line(&self, path: &Path) -> Option<String>;
    /// The names in a folder.
    fn names(&self, folder: &Path) -> io::Result<Vec<OsString>>;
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

    fn names(&self, folder: &Path) -> io::Result<Vec<OsString>> {
        fs::read_dir(folder)?
            .map(|entry| Ok(entry?.file_name()))
            .collect()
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
    use std::os::unix::fs::symlink;

    use super::*;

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
    use std::collections::BTreeMap;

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

        fn names(&self, folder: &Path) -> io::Result<Vec<OsString>> {
            let inside = self.0.keys().filter(|path| path.parent() == Some(folder));
            Ok(inside
                .filter_map(|path| Some(path.file_name()?.to_owned()))
                .collect())
        }

        fn is_missing(&self, path: &Path) -> bool {
            !self.0.keys().any(|file| file.starts_with(path))
        }

        /// Each folder exists, and no path is a link.
        fn real_folder(&self, path: &Path) -> io::Result<PathBuf> {
            Ok(path.to_owned())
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
