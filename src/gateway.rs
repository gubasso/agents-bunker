//! The gateway, which serves the network services on the host.

use std::io;
use std::os::fd::OwnedFd;
use std::path::PathBuf;

use rustix::fs::{CWD, FlockOperation, Mode, OFlags, ResolveFlags, flock, openat2};
use rustix::io::Errno;

use crate::adapters::bubblewrap::{Failure, create};
use crate::context::Context;
use crate::domain::layout::{Node, broken_link};
use crate::error::AppError;
use crate::services::lists::place;
use crate::services::session::{STATE, end_of, shown};

/// Takes the lock of the state folder. The gateway holds it until its end, and the
/// kernel frees it after each kind of end. The file stays.
/// SATISFIES gateway:one-local-port-per-service
pub fn lock(context: &Context<'_>) -> Result<OwnedFd, AppError> {
    let path = state_folder(context)?.join("gateway.lock");
    let not_created = |why: Errno| AppError::NotCreated(path.clone(), why.into());
    let flags = OFlags::CREATE | OFlags::RDWR | OFlags::CLOEXEC;
    let mode = Mode::RUSR | Mode::WUSR;
    let file = openat2(CWD, &path, flags, mode, ResolveFlags::NO_SYMLINKS).map_err(not_created)?;
    match flock(&file, FlockOperation::NonBlockingLockExclusive) {
        Ok(()) => Ok(file),
        Err(Errno::WOULDBLOCK) => Err(AppError::Gateway {
            message: "another gateway is running for the same state folder".to_owned(),
            next: "use the running gateway, or end it first".to_owned(),
        }),
        Err(why) => Err(not_created(why)),
    }
}

/// Creates the state folder where it is missing, and returns its real place.
/// SATISFIES program:state-folder-is-closed
fn state_folder(context: &Context<'_>) -> Result<PathBuf, AppError> {
    let wrong = || AppError::WrongVariable(STATE.to_owned());
    let path = place(context, STATE)?.ok_or_else(wrong)?;
    if let Some((link, end)) = broken_link(&path, &|it| context.files.node(it)) {
        return Err(AppError::Gateway {
            message: format!(
                "the link {} leads to {}, which does not exist",
                shown(&link),
                shown(&end)
            ),
            next: "create that folder, or correct the link".to_owned(),
        });
    }
    let folder = end_of(context, &path);
    create(&folder, &Node::Folder).map_err(|why| match why {
        Failure::Link(link) => {
            AppError::NotCreated(link, io::Error::other("a new link took its place"))
        }
        Failure::Path(_, why) | Failure::System(why) => AppError::NotCreated(folder.clone(), why),
    })?;
    Ok(folder)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::{MetadataExt as _, symlink};
    use std::path::Path;

    use super::*;
    use crate::adapters::files::HostFiles;
    use crate::adapters::git::fake::FakeGit;

    fn lock_in(home: &Path) -> Result<OwnedFd, AppError> {
        let git = FakeGit::default();
        let variable = |name: &str| (name == "HOME").then(|| home.into());
        lock(&Context::new(&HostFiles, &git, &variable).expect("a context"))
    }

    fn mode(path: &Path) -> u32 {
        path.metadata().expect("the path").mode() & 0o777
    }

    /// VERIFIES gateway:one-local-port-per-service
    /// VERIFIES program:state-folder-is-closed
    #[test]
    fn one_gateway_holds_each_real_state_folder() {
        let folder = tempfile::tempdir().expect("a folder");
        let [home, other] = ["home", "other"].map(|name| folder.path().join(name));
        fs::create_dir(&home).expect("a folder");
        let first = lock_in(&home).expect("a lock");
        let state = home.join(".local/state/agents-bunker");
        assert_eq!(mode(&state), 0o700);
        assert_eq!(mode(&state.join("gateway.lock")), 0o600);

        // A second home folder with a link to the same state folder.
        fs::create_dir(&other).expect("a folder");
        symlink(home.join(".local"), other.join(".local")).expect("a link");
        for home in [&home, &other] {
            let why = lock_in(home).expect_err("a second gateway");
            assert_eq!(why.exit().code(), 69);
            assert!(why.to_string().contains("another gateway is running"));
            assert_eq!(why.next(), "use the running gateway, or end it first");
        }
        drop(first);
        assert!(state.join("gateway.lock").exists());
        lock_in(&other).expect("a lock after the end of the first one");
    }

    /// VERIFIES program:state-folder-is-closed
    #[test]
    fn a_state_folder_that_cannot_be_there_is_named() {
        for (link, target, named) in [
            // The link leads to nothing, or to a file.
            (".local/state", "none", ".local/state"),
            (".local/state/agents-bunker", "none/deep", ".local/state"),
            (".local/state/agents-bunker", "file", "gateway.lock"),
            (
                ".local/state/agents-bunker/gateway.lock",
                "file",
                "gateway.lock",
            ),
        ] {
            let folder = tempfile::tempdir().expect("a folder");
            let home = folder.path().canonicalize().expect("a real folder");
            fs::write(home.join("file"), "text").expect("a file");
            let link = home.join(link);
            fs::create_dir_all(link.parent().expect("a folder")).expect("a folder");
            symlink(home.join(target), &link).expect("a link");
            let why = lock_in(&home).expect_err("a stop");
            assert_eq!(why.exit().code(), 69, "{why}");
            assert!(why.to_string().contains(named), "{why}");
            assert!(!home.join("none").exists(), "{why}");
        }
    }
}
