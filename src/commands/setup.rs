//! The command `setup`.

use std::path::Path;

use crate::adapters::bubblewrap::{Failure, create};
use crate::context::Context;
use crate::domain::key::printable;
use crate::error::{AppError, Exit};
use crate::output;
use crate::services::session::{NO_HOME, SET_HOME, has_home};
use crate::services::setup::{self, Missing};

/// Creates each missing writable path of the jail.
/// SATISFIES setup:setup-makes-a-host-ready
/// SATISFIES setup:second-run-changes-nothing
pub fn setup(context: &Context<'_>) -> Result<Exit, AppError> {
    // SATISFIES setup:setup-refuses-in-the-jail
    if context.is_in_jail() {
        return Err(AppError::NotInTheJail);
    }
    if !has_home(context) {
        return Err(no_home());
    }
    for (path, missing) in setup::missing_paths(context)? {
        output::text(&step(&path, &missing)?)?;
    }
    Ok(Exit::Done)
}

/// The error for a caller with no home folder.
/// SATISFIES setup:setup-makes-a-host-ready
pub fn no_home() -> AppError {
    AppError::Refused {
        message: NO_HOME.to_owned(),
        next: SET_HOME.to_owned(),
    }
}

/// Creates a path, and returns the line that says so.
/// SATISFIES jail:links-stay-links
fn step(path: &Path, missing: &Missing) -> Result<String, AppError> {
    let shown = |path: &Path| printable(&path.to_string_lossy());
    let why = match &missing.link {
        Some(link) => format!("a session can change the link {}", shown(link)),
        None => match create(path, &missing.kind) {
            Ok(()) => return Ok(format!("created {}\n", shown(path))),
            // A session put it there at this moment.
            Err(Failure::Link(_)) => "a new link is on the way to it".to_owned(),
            Err(Failure::Path(_, why) | Failure::System(why)) => {
                return Err(AppError::NotCreated(path.to_owned(), why));
            }
        },
    };
    Ok(format!("skipped {}: {why}\n", shown(path)))
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::{PermissionsExt as _, symlink};

    use super::*;
    use crate::adapters::files::HostFiles;
    use crate::adapters::files::fake::FakeFiles;
    use crate::adapters::git::fake::FakeGit;
    use crate::context::JAIL;
    use crate::domain::layout::{MARK, Node};

    /// VERIFIES jail:links-stay-links
    /// VERIFIES setup:setup-makes-a-host-ready
    #[test]
    fn setup_follows_no_link_of_a_session() {
        // Each case has a link, its target, the listed path, and the place that
        // setup creates. A session can write in `w` and in `Projects`.
        for (link, target, listed, created) in [
            // The link leads to a folder, or to nothing.
            ("w/link", "there", "w/link/x", None),
            ("w/link", "none", "w/link/x", None),
            ("w/link", "none", "w/link", None),
            ("Projects/foo/link", "there", "Projects/foo/link/x", None),
            // The link is on the way.
            ("w/a/link", "there", "w/a/link/b/c", None),
            // A masked folder keeps `k`, and not the link beside it.
            ("m/k/link", "there", "m/k/link/x", None),
            ("m/link", "there", "m/link/x", Some("there/x")),
            // No session can write the link.
            (".cache/link", "there", ".cache/link/x", Some("there/x")),
            (".cache/link", "none", ".cache/link/x", Some("none/x")),
            (".cache/link", "none", ".cache/link", Some("none")),
            ("disk", "there", "disk/a/b", Some("there/a/b")),
        ] {
            for is_file in [false, true] {
                let folder = tempfile::tempdir().expect("a folder");
                let home = folder.path().canonicalize().expect("a real folder");
                let config = home.join(".config/agents-bunker/config.toml");
                for path in ["w", "Projects", "there", ".config/agents-bunker"] {
                    fs::create_dir_all(home.join(path)).expect("a folder");
                }
                let above = home.join(link);
                fs::create_dir_all(above.parent().expect("a folder")).expect("a folder");
                symlink(home.join(target), above).expect("a link");
                let kind = if is_file { "file" } else { "folder" };
                let text = format!(
                    "version = 1\n[jail]\nmasked = [{{ path = \"~/m\", keep = [\"k\"] }}]\nwritable = [\"~/w\", {}]\n",
                    if is_file {
                        format!("{{ path = \"~/{listed}\", kind = \"file\" }}")
                    } else {
                        format!("\"~/{listed}\"")
                    }
                );
                fs::write(config, text).expect("a file");

                let git = FakeGit::default();
                let variable = |name: &str| (name == "HOME").then(|| home.clone().into());
                let context = Context::new(&HostFiles, &git, &variable).expect("a context");
                let exit = setup(&context).expect("the setup runs");

                assert_eq!(exit, Exit::Done);
                let case = format!("{kind} {listed}, {link} to {target}");
                if let Some(created) = created {
                    let found = fs::symlink_metadata(home.join(created));
                    let found = found.unwrap_or_else(|why| panic!("{case}: {why}"));
                    assert_eq!(found.is_file(), is_file, "{case}");
                    let mode = if is_file { 0o600 } else { 0o700 };
                    assert_eq!(found.permissions().mode() & 0o777, mode, "{case}");
                } else {
                    let inside = fs::read_dir(home.join("there")).expect("the folder");
                    assert_eq!(inside.count(), 0, "{case}");
                    assert!(!home.join("none").exists(), "{case}");
                }
            }
        }
    }

    /// VERIFIES jail:links-stay-links
    /// VERIFIES setup:never-replace-a-file
    #[test]
    fn a_step_follows_no_new_link_and_replaces_no_file() {
        let folder = tempfile::tempdir().expect("a folder");
        let home = folder.path().canonicalize().expect("a real folder");
        fs::create_dir(home.join("there")).expect("a folder");
        symlink(home.join("there"), home.join("link")).expect("a link");
        fs::write(home.join("file"), "text").expect("a file");
        let (link, path) = (home.join("link"), home.join("link/x"));
        for kind in [Node::Folder, Node::File] {
            // The first link is known, and the second one is new at this moment.
            for known in [Some(link.clone()), None] {
                let missing = Missing {
                    kind: kind.clone(),
                    link: known,
                };
                let text = step(&path, &missing).expect("a line");
                let start = format!("skipped {}: ", path.display());
                assert!(text.starts_with(&start), "{text}");
                assert!(text.contains("link"), "{text}");
                assert_eq!(text.lines().count(), 1, "{text}");
            }
        }
        let inside = fs::read_dir(home.join("there")).expect("the folder");
        assert_eq!(inside.count(), 0);

        // Another program can create the file at this moment.
        let missing = Missing {
            kind: Node::File,
            link: None,
        };
        let _ = step(&home.join("file"), &missing);
        assert_eq!(fs::read(home.join("file")).expect("the file"), b"text");
        let text = step(&home.join("new"), &missing).expect("a line");
        assert_eq!(text, format!("created {}\n", home.join("new").display()));
    }

    /// VERIFIES setup:setup-refuses-in-the-jail
    /// VERIFIES jail:two-marks-prove-the-jail
    #[test]
    fn only_both_marks_stop_the_setup() {
        let host = FakeFiles::default().with("/h/file", "");
        let jail = host.clone().with(&format!("{MARK}/file"), "");
        for (files, value, runs) in [
            (&host, Some("1"), true),
            (&jail, None, true),
            (&jail, Some("1"), false),
        ] {
            let git = FakeGit::default();
            let variable = |name: &str| match name {
                "HOME" => Some("/h".into()),
                JAIL => value.map(Into::into),
                _ => None,
            };
            let context = Context::new(files, &git, &variable).expect("a context");
            match setup(&context) {
                Ok(exit) => assert_eq!((exit, runs), (Exit::Done, true)),
                Err(why) => assert_eq!((why.exit().code(), runs), (77, false), "{why}"),
            }
        }
    }

    /// VERIFIES setup:setup-makes-a-host-ready
    #[test]
    fn a_wrong_home_folder_changes_nothing() {
        let folder = tempfile::tempdir().expect("a folder");
        let root = folder.path().canonicalize().expect("a real folder");
        let config = root.join("config/agents-bunker");
        fs::create_dir_all(&config).expect("a folder");
        let text = "version = 1\n[jail]\nwritable = [\"~/x\"]\n";
        fs::write(config.join("config.toml"), text).expect("a file");
        fs::write(root.join("file"), "").expect("a file");
        let path = |name: &str| Some(root.join(name).into_os_string());
        for home in [
            None,
            Some("".into()),
            Some("home".into()),
            path("none"),
            path("file"),
        ] {
            let git = FakeGit::default();
            let variable = |name: &str| match name {
                "HOME" => home.clone(),
                "XDG_CONFIG_HOME" | "XDG_STATE_HOME" => path("config"),
                _ => None,
            };
            let context = Context::new(&HostFiles, &git, &variable).expect("a context");
            let why = setup(&context).expect_err("an error");
            assert_eq!((why.exit().code(), why.kind()), (78, "invalid-config"));
            assert!(why.to_string().contains("HOME"), "{why}");
        }
        assert!(!root.join("none").exists());
    }
}
