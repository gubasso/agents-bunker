//! What a command takes from its caller: the places of the files, and the files
//! themselves.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use crate::adapters::files::Files;
use crate::adapters::git::Git;
use crate::domain::layout::{MARK, Node, behind_links};
use crate::error::AppError;

/// The variable that names another configuration file.
const CONFIG_FILE: &str = "AGENTS_BUNKER_CONFIG_FILE";

/// The variable that is `1` in the jail.
pub const JAIL: &str = "AGENTS_BUNKER_JAIL";

/// The context of one command.
#[derive(Clone)]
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
        let name = "XDG_CONFIG_HOME";
        let folder = match folder_of(variable, name) {
            Some(folder) if folder.is_absolute() => folder.join("agents-bunker"),
            Some(_) if set(variable, name).is_some() => {
                return Err(AppError::WrongVariable(format!("${name}")));
            }
            _ => {
                return Err(AppError::Usage {
                    message: "the variable HOME names no folder".to_owned(),
                    next: "set HOME to your home folder".to_owned(),
                });
            }
        };
        let named = set(variable, CONFIG_FILE).map(PathBuf::from);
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

    /// Each variable of a folder of the user that holds a relative path.
    pub fn wrong_folders(&self) -> Vec<&'static str> {
        let mut names = vec!["XDG_STATE_HOME", "XDG_DATA_HOME", "XDG_CACHE_HOME"];
        names
            .retain(|name| set(self.variable, name).is_some_and(|it| Path::new(&it).is_relative()));
        names
    }

    /// Tells whether the variable says that the command runs in the jail.
    pub fn claims_jail(&self) -> bool {
        (self.variable)(JAIL).is_some_and(|value| value == "1")
    }

    /// Tells whether the command runs in the jail. A caller can set the
    /// variable, so the folder of the jail counts too.
    /// SATISFIES jail:two-marks-prove-the-jail
    pub fn is_in_jail(&self) -> bool {
        self.claims_jail() && self.files.node(Path::new(MARK)) == Node::Folder
    }

    /// Tells whether a folder of the `PATH` holds a program.
    pub fn finds_program(&self, name: &str) -> bool {
        let path = (self.variable)("PATH").unwrap_or_default();
        std::env::split_paths(&path)
            .map(|folder| folder.join(name))
            .any(|program| behind_links(&program, &|it| self.files.node(it)) == Node::File)
    }

    /// The path that a text of the user means. It can start with `~` or with a
    /// variable, and a variable that is not set and has no default gives nothing.
    /// SATISFIES jail:variables-can-name-folders
    pub fn path(&self, text: &str) -> Option<PathBuf> {
        let (first, rest) = text.split_once('/').unwrap_or((text, ""));
        let name = match first {
            "~" => "HOME",
            _ => match first.strip_prefix('$') {
                Some(name) => name,
                None => return Some(PathBuf::from(text)),
            },
        };
        Some(folder_of(self.variable, name)?.join(rest.trim_start_matches('/')))
    }
}

/// The value of a variable. An empty one counts as not set.
pub fn set(variable: &dyn Fn(&str) -> Option<OsString>, name: &str) -> Option<OsString> {
    variable(name).filter(|value| !value.is_empty())
}

/// The folder that a variable names, or its default inside the home folder.
pub fn folder_of(variable: &dyn Fn(&str) -> Option<OsString>, name: &str) -> Option<PathBuf> {
    let default = || Some(PathBuf::from(set(variable, "HOME")?).join(inside_home(name)?));
    set(variable, name).map(PathBuf::from).or_else(default)
}

/// The default of a folder of the user, inside the home folder.
fn inside_home(variable: &str) -> Option<&'static str> {
    Some(match variable {
        "XDG_CONFIG_HOME" => ".config",
        "XDG_DATA_HOME" => ".local/share",
        "XDG_STATE_HOME" => ".local/state",
        "XDG_CACHE_HOME" => ".cache",
        _ => return None,
    })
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
            (
                &[HOME, ("XDG_CONFIG_HOME", "/etc/xdg")],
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

    /// VERIFIES jail:variables-can-name-folders
    #[test]
    fn a_folder_of_the_desktop_standard_has_a_default() {
        let (files, git) = (FakeFiles::default(), FakeGit::default());
        for value in [None, Some(""), Some("/x")] {
            let variable = |name: &str| match name {
                "HOME" => Some("/h".into()),
                "TOOL_DIR" => value.filter(|value| value.is_empty()).map(Into::into),
                _ => value.map(Into::into),
            };
            let context = Context::new(&files, &git, &variable).expect("a context");
            for (name, default) in [
                ("XDG_CONFIG_HOME", "/h/.config"),
                ("XDG_DATA_HOME", "/h/.local/share"),
                ("XDG_STATE_HOME", "/h/.local/state"),
                ("XDG_CACHE_HOME", "/h/.cache"),
            ] {
                let folder = value.filter(|value| !value.is_empty()).unwrap_or(default);
                let found = context.path(&format!("${name}/a"));
                assert_eq!(found, Some(Path::new(folder).join("a")), "{name}");
            }
            assert_eq!(context.path("$TOOL_DIR/a"), None);
        }
    }

    /// VERIFIES jail:variables-can-name-folders
    #[test]
    fn a_relative_folder_of_the_program_is_an_error() {
        let (files, git) = (FakeFiles::default(), FakeGit::default());
        let name = "XDG_CONFIG_HOME";
        let variable = |other: &str| match other {
            "HOME" => Some("/h".into()),
            _ => (other == name).then(|| "docs".into()),
        };
        let error = Context::new(&files, &git, &variable).err();
        let error = error.expect("an error");
        assert_eq!(error.exit().code(), 78);
        assert!(error.to_string().contains(name), "{error}");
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
