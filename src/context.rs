//! What a command takes from its caller: the places of the files, and the files
//! themselves.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use crate::adapters::files::Files;
use crate::adapters::git::Git;
use crate::error::AppError;

/// The variable that names another configuration file.
const CONFIG_FILE: &str = "AGENTS_BUNKER_CONFIG_FILE";

/// The context of one command.
pub struct Context<'a> {
    pub files: &'a dyn Files,
    pub git: &'a dyn Git,
    /// The variables of the caller.
    pub variable: &'a dyn Fn(&str) -> Option<OsString>,
    /// The configuration folder, which also holds the catalog of the user.
    pub folder: PathBuf,
    /// The configuration file.
    pub file: PathBuf,
    /// The caller named the configuration file, so it must exist.
    pub file_is_named: bool,
}

impl<'a> Context<'a> {
    /// Finds the files with the variables of the caller.
    pub fn new(
        files: &'a dyn Files,
        git: &'a dyn Git,
        variable: &'a dyn Fn(&str) -> Option<OsString>,
    ) -> Result<Self, AppError> {
        let path = |name| variable(name).filter(|value| !value.is_empty());
        let absolute = |name| {
            let path = path(name).map(PathBuf::from);
            path.filter(|path| path.is_absolute())
        };
        let config = absolute("XDG_CONFIG_HOME")
            .or_else(|| Some(absolute("HOME")?.join(".config")))
            .ok_or_else(|| AppError::Usage {
                message: "the variable HOME names no folder".to_owned(),
                next: "set HOME to your home folder".to_owned(),
            })?;
        let folder = config.join("agents-bunker");
        let named = path(CONFIG_FILE).map(PathBuf::from);
        let file_is_named = named.is_some();
        let file = named.map_or_else(
            || folder.join("config.toml"),
            |file| std::path::absolute(Path::new(&file)).unwrap_or(file),
        );
        Ok(Self {
            files,
            git,
            variable,
            folder,
            file,
            file_is_named,
        })
    }

    /// The path that a text of the user means. It can start with `~` or with a
    /// variable, and a variable that is not set gives nothing.
    pub fn path(&self, text: &str) -> Option<PathBuf> {
        let (first, rest) = text.split_once('/').unwrap_or((text, ""));
        let name = match first {
            "~" => "HOME",
            _ => match first.strip_prefix('$') {
                Some(name) => name,
                None => return Some(PathBuf::from(text)),
            },
        };
        let start = (self.variable)(name).filter(|value| !value.is_empty())?;
        Some(PathBuf::from(start).join(rest.trim_start_matches('/')))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::files::fake::FakeFiles;
    use crate::adapters::git::fake::FakeGit;

    #[test]
    fn the_variables_name_the_files() {
        const HOME: (&str, &str) = ("HOME", "/home/user");
        let default = "/home/user/.config/agents-bunker/config.toml";
        for (variables, file, is_named) in [
            (&[HOME][..], default, false),
            (&[HOME, ("XDG_CONFIG_HOME", "")], default, false),
            (&[HOME, ("XDG_CONFIG_HOME", "relative")], default, false),
            (
                &[("XDG_CONFIG_HOME", "/etc/xdg")],
                "/etc/xdg/agents-bunker/config.toml",
                false,
            ),
            (&[HOME, (CONFIG_FILE, "")], default, false),
            (&[HOME, (CONFIG_FILE, "/a.toml")], "/a.toml", true),
        ] {
            let files = FakeFiles::default();
            let git = FakeGit::default();
            let variable = |name: &str| {
                let variable = variables.iter().find(|(other, _)| *other == name);
                variable.map(|(_, value)| value.into())
            };
            let context = Context::new(&files, &git, &variable);
            let Ok(context) = context else {
                panic!("{variables:?} give no context");
            };
            assert_eq!(context.file, Path::new(file), "{variables:?}");
            assert_eq!(context.file_is_named, is_named, "{variables:?}");
        }
    }

    #[test]
    fn a_caller_with_no_home_folder_gets_an_error() {
        let files = FakeFiles::default();
        assert!(Context::new(&files, &FakeGit::default(), &|_| None).is_err());
    }

    #[test]
    fn a_path_can_start_at_the_home_folder_or_with_a_variable() {
        let files = FakeFiles::default();
        let git = FakeGit::default();
        let variable = |name: &str| match name {
            "HOME" => Some("/home/user".into()),
            "WORK" => Some("/srv/work".into()),
            "EMPTY" => Some("".into()),
            _ => None,
        };
        let context = Context::new(&files, &git, &variable).expect("a context");
        for (text, expected) in [
            ("~/a/b", Some("/home/user/a/b")),
            ("~//a", Some("/home/user/a")),
            ("~", Some("/home/user")),
            ("~ada/a", Some("~ada/a")),
            ("$WORK/a", Some("/srv/work/a")),
            ("$WORK", Some("/srv/work")),
            ("$EMPTY/a", None),
            ("$NOPE/a", None),
            ("/a", Some("/a")),
            ("../a", Some("../a")),
        ] {
            assert_eq!(context.path(text), expected.map(PathBuf::from), "{text}");
        }
    }
}
