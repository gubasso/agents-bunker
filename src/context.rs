//! What a command takes from its caller: the places of the files, and the files
//! themselves.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use crate::adapters::files::Files;
use crate::error::AppError;

/// The variable that names another configuration file.
const CONFIG_FILE: &str = "AGENTS_BUNKER_CONFIG_FILE";

/// The context of one command.
pub struct Context<'a> {
    pub files: &'a dyn Files,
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
        variable: impl Fn(&str) -> Option<OsString>,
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
            folder,
            file,
            file_is_named,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::files::fake::FakeFiles;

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
            let context = Context::new(&files, |name| {
                let variable = variables.iter().find(|(other, _)| *other == name);
                variable.map(|(_, value)| value.into())
            });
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
        assert!(Context::new(&files, |_| None).is_err());
    }
}
