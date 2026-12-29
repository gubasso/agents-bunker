//! The program `git`, which reads the repository of a folder.
//!
//! The folder of a session is not trusted. Both commands only read the files of
//! the repository, and neither one starts a program that a setting names.

use std::ffi::{OsStr, OsString};
use std::io;
use std::os::unix::ffi::{OsStrExt as _, OsStringExt as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

/// What the program needs to know about a repository.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Repository {
    /// The main checkout, or the folder of a bare repository.
    pub main: PathBuf,
    /// The address of `origin` as the repository holds it, before a rule of git
    /// changes it. It can hold a login, so no output shows it.
    pub origin: Option<String>,
}

/// Why git gives no answer.
#[derive(Debug, PartialEq, Eq)]
pub enum GitError {
    /// The host has no git.
    NoProgram,
    /// Git does not read the repository, for example because it belongs to
    /// another user.
    Refused,
}

pub trait Git {
    /// The repository of a folder, or nothing outside of one.
    fn repository(&self, folder: &Path) -> Result<Option<Repository>, GitError>;
}

/// The git of the host.
pub struct HostGit;

impl Git for HostGit {
    fn repository(&self, folder: &Path) -> Result<Option<Repository>, GitError> {
        // The checkout comes last, because git stops there in a bare repository
        // after it printed the other two.
        let folders = git(
            folder,
            &[
                "rev-parse",
                "--path-format=absolute",
                "--git-dir",
                "--git-common-dir",
                "--show-toplevel",
            ],
        )?;
        let lines: Vec<&[u8]> = folders
            .stdout
            .strip_suffix(b"\n")
            .map_or_else(Vec::new, |text| text.split(|&byte| byte == b'\n').collect());
        let path = |line: &[u8]| PathBuf::from(OsStr::from_bytes(line));
        let main = match lines[..] {
            [git, common, checkout] if folders.status.success() && git == common => path(checkout),
            [_, common, _] if folders.status.success() => without_git(path(common)),
            [_, common] => without_git(path(common)),
            [] if is_no_repository(&folders.stderr) => return Ok(None),
            // The path of a folder holds a line end, or git refuses to read.
            _ => return Err(GitError::Refused),
        };
        let origin = git(
            folder,
            &["config", "--local", "-z", "--get-all", "remote.origin.url"],
        )?;
        // Git fetches from the first address.
        let first = origin.stdout.split(|&byte| byte == 0).next();
        let first = first.filter(|address| !address.is_empty());
        Ok(Some(Repository {
            main,
            origin: first.map(|address| String::from_utf8_lossy(address).into_owned()),
        }))
    }
}

/// The checkout that holds a git folder, or the folder of a bare repository.
fn without_git(folder: PathBuf) -> PathBuf {
    match folder.parent() {
        Some(parent) if folder.ends_with(".git") => parent.to_owned(),
        _ => folder,
    }
}

fn is_no_repository(stderr: &[u8]) -> bool {
    String::from_utf8_lossy(stderr).contains("not a git repository")
}

/// Runs git in a folder. A variable such as `GIT_DIR`, which a git hook has,
/// names another repository than the one of the folder.
fn git(folder: &Path, arguments: &[&str]) -> Result<Output, GitError> {
    let mut command = Command::new("git");
    let is_of_git = |name: &OsString| name.clone().into_vec().starts_with(b"GIT_");
    for (name, _) in std::env::vars_os().filter(|(name, _)| is_of_git(name)) {
        command.env_remove(name);
    }
    let output = command
        .args(arguments)
        .current_dir(folder)
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .output();
    output.map_err(|why| match why.kind() {
        io::ErrorKind::NotFound => GitError::NoProgram,
        _ => GitError::Refused,
    })
}

#[cfg(test)]
pub mod fake {
    use super::*;

    /// A git that finds one repository in each folder, or none.
    #[derive(Default)]
    pub struct FakeGit(pub Option<Repository>);

    impl Git for FakeGit {
        fn repository(&self, _: &Path) -> Result<Option<Repository>, GitError> {
            Ok(self.0.clone())
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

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

        let foo = path("foo").to_string_lossy().into_owned();
        for (folder, main, origin) in [
            ("foo", "foo", Some(ORIGIN)),
            ("foo/inside", "foo", Some(ORIGIN)),
            ("foo/.git", "foo", Some(ORIGIN)),
            ("foo@fix", "foo", Some(ORIGIN)),
            ("apart", "apart", None),
            ("bare.git", "bare.git", Some(&*foo)),
            ("bare@fix", "bare.git", Some(&*foo)),
            ("hidden", "hidden/.bare", Some(&*foo)),
        ] {
            let expected = Repository {
                main: path(main),
                origin: origin.map(str::to_owned),
            };
            let found = HostGit.repository(&path(folder));
            assert_eq!(found, Ok(Some(expected)), "{folder}");
        }
        assert_eq!(HostGit.repository(&root), Ok(None));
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

    #[test]
    fn a_repository_that_git_cannot_read_is_an_error() {
        let folder = tempfile::tempdir().expect("a folder");
        run(folder.path(), "init --quiet .");
        fs::write(folder.path().join(".git/config"), "[core\n").expect("a file");
        let found = HostGit.repository(folder.path());
        assert_eq!(found, Err(GitError::Refused));
    }

    #[test]
    fn an_origin_comes_from_the_repository_alone() {
        let folder = tempfile::tempdir().expect("a folder");
        run(folder.path(), "init --quiet .");
        let more = "[remote \"origin\"]\n\turl = https://more.example/a/b\n";
        fs::write(folder.path().join(".git/more"), more).expect("a file");
        run(folder.path(), "config include.path more");
        let found = HostGit.repository(folder.path());
        let origin = found.expect("an answer").expect("a repository").origin;
        assert_eq!(origin, None);
    }
}
