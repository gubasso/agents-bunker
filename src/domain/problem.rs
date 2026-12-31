//! A mistake in a configuration or catalog file, and the text that tells it.
//!
//! A value of a file can be a secret. So a mistake holds a value only as
//! [`Quoted`], and only a path, a pattern, and the name of a catalog file
//! become one. SATISFIES config:unknown-key-is-an-error

use std::fmt;
use std::io;

use super::key::{Key, printable, quoted};
use super::project::is_name;
use super::text::{Form as _, OfPath, OfVariableName, is_path};

/// The place of a file: its absolute path, or `<kind>/<name>` for a shipped one.
pub type Origin = String;

/// One mistake with its place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    /// The file, or nothing where the problem is in no file.
    pub origin: Origin,
    pub line: Option<usize>,
    /// The key, or nothing where the whole file is wrong.
    pub key: Key,
    pub fault: Fault,
}

/// What is wrong.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fault {
    /// The program cannot read the file.
    Unreadable(io::ErrorKind),
    /// The file is no UTF-8.
    NoText,
    /// The file is no TOML. The parser says why, with no text of the file.
    NoToml(String),
    /// Nothing knows the key. The other key has almost the same name.
    Unknown { instead: Option<String> },
    /// The key is needed and not there.
    Missing,
    /// The value has another type or another form.
    Wrong {
        expected: String,
        value: Option<Quoted>,
    },
    /// A line of a list is outside the grammar.
    BadLine { line: Quoted, why: String },
    /// A value has another type, and nothing says which one.
    Refused,
    /// No file of the catalog has the name.
    NoEntry { entry: Quoted },
    /// The file extends itself through other files.
    ExtendsItself,
    /// The tool has the other kind.
    WrongKind {
        entry: Quoted,
        expected: &'static str,
    },
    /// No storage service has the name.
    NoStorage,
    /// The agent file names no login variable.
    NoToken,
    /// Another service has the port.
    SamePort { other: Key },
    /// Another file in use sets the same variable, client file, or git setting to another
    /// value.
    TwoValues { what: String, files: Vec<Quoted> },
    /// Another key gives the credential too.
    SecondCredential { first: &'static str },
    /// The service file has no renewal of this method.
    NoRenewal { method: &'static str, entry: Quoted },
    /// The address of the service is no SSH address.
    NoSsh,
    /// The file names an action that it does not have.
    NoAction,
    /// The file has host names and no socket, where alone they count.
    NoSocket,
    /// The action needs no listed project, but the service has projects.
    NotListed,
    /// The action needs a listed project, but the service has no projects.
    ListedOnly,
    /// The service has no projects.
    NoProjects,
    /// The name of the key is no path of a folder.
    NoFolder,
    /// The name of the key is no name of a project.
    NoProject,
    /// The name of the key is no name of a variable.
    NoVariable,
    /// The variable of the caller with this name holds a relative path.
    Relative,
}

impl Fault {
    /// An unknown key, with the known name that is closest to it.
    pub fn unknown<'a>(name: &str, known: impl IntoIterator<Item = &'a str>) -> Self {
        let instead = known
            .into_iter()
            .map(|other| (strsim::damerau_levenshtein(name, other), other))
            .min()
            .filter(|(distance, _)| *distance <= (name.chars().count() / 3).max(1))
            .map(|(_, other)| other.to_owned());
        Self::Unknown { instead }
    }
}

/// A value of a file that a message can show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Quoted(String);

impl Quoted {
    /// Takes a wrong value of a key whose values are paths or patterns.
    pub fn path_or_pattern(value: &str) -> Self {
        Self(quoted(value))
    }

    /// Takes the name of a catalog file.
    pub fn entry(kind: &str, name: &str) -> Self {
        let text = quoted(&format!("{kind}/{name}"));
        Self(text[1..text.len() - 1].to_owned())
    }

    /// Takes the name of a service, as the key of its table.
    pub fn service(name: &str) -> Self {
        Self(Key(["services", name].map(str::to_owned).to_vec()).to_string())
    }
}

impl fmt::Display for Quoted {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl Problem {
    /// The file and the line, as an editor takes them.
    pub fn place(&self) -> String {
        let origin = printable(&self.origin);
        match self.line {
            Some(line) => format!("{origin}:{line}"),
            None if origin.is_empty() => "the environment".to_owned(),
            None => origin,
        }
    }

    /// The key, with no wrong name of a project, because a user can write an
    /// address with a login in its place.
    /// SATISFIES config:secret-in-the-configuration-is-an-error
    fn shown_key(&self) -> Key {
        let mut key = self.key.clone();
        match &mut key.0[..] {
            [first, folder, ..] if first == "projects" && !is_path(folder) => {
                "<folder>".clone_into(folder);
            }
            [first, _, table, project, ..]
                if first == "services" && table == "projects" && !is_name(project) =>
            {
                "<project>".clone_into(project);
            }
            _ => {}
        }
        key
    }

    /// What is wrong.
    pub fn message(&self) -> String {
        let key = self.shown_key();
        match &self.fault {
            Fault::Unreadable(why) => format!("the file cannot be read: {why}"),
            Fault::NoText => "the file is not in UTF-8".to_owned(),
            Fault::NoToml(why) => format!("the file is no TOML: {why}"),
            Fault::Unknown { .. } => format!("unknown key `{key}`"),
            Fault::Missing => format!("the key `{key}` is missing"),
            Fault::Wrong { expected, value } => {
                let value = value
                    .as_ref()
                    .map_or_else(String::new, |value| format!(", and not {value}"));
                format!("the value of `{key}` is wrong: it must be {expected}{value}")
            }
            // SATISFIES write-set:bad-pattern-stops-the-start
            Fault::BadLine { line, why } => format!("the line {line} of `{key}` is wrong: {why}"),
            Fault::Refused => "a value has a wrong type".to_owned(),
            Fault::NoEntry { entry } => {
                format!("`{key}` names the catalog file `{entry}`, which does not exist")
            }
            Fault::ExtendsItself => format!("`{key}` leads back to the same file"),
            Fault::WrongKind { entry, expected } => {
                format!("`{key}` names `{entry}`, which is not of the kind `{expected}`")
            }
            Fault::NoStorage => format!("`{key}` names no storage service"),
            Fault::NoToken => format!("`{key}` names an agent file with no `login.token_env`"),
            Fault::SamePort { other } => format!("`{key}` is the port of `{other}` too"),
            Fault::TwoValues { what, files } => {
                let way_out = if key.0[0] == "services" {
                    ". A service with `client_settings = false` sets none"
                } else {
                    ""
                };
                let (one, two, what) = (&files[0], &files[1], printable(what));
                format!("`{one}` and `{two}` set the {what} to different values{way_out}")
            }
            Fault::SecondCredential { first } => {
                format!("`{key}` is a second credential beside `{first}`")
            }
            Fault::NoRenewal { method, entry } => format!(
                "`{key}` has no use: the service file `{entry}` has no renewal with the method `{method}`"
            ),
            Fault::NoSsh => {
                format!("`{key}` has no use: the address of the service is not `ssh://`")
            }
            Fault::NoAction => format!("`{key}` names no action of the file"),
            Fault::NoSocket => format!("`{key}` counts only with a socket"),
            Fault::NotListed => format!("`{key}` must be true in a service with projects"),
            Fault::ListedOnly => format!("`{key}` counts only in a service with projects"),
            Fault::NoProjects => format!("`{key}` has no use: the service has no projects"),
            Fault::NoFolder => format!("the last part of `{key}` must be {}", OfPath::ACCEPTED),
            Fault::NoProject => {
                format!("the last part of `{key}` must be the name of a project, with no `:`")
            }
            Fault::Relative => format!("the variable `{key}` holds a relative path"),
            Fault::NoVariable => format!(
                "the last part of `{key}` must be {}",
                OfVariableName::ACCEPTED
            ),
        }
    }

    /// The next step of the user.
    pub fn next(&self) -> String {
        let key = self.shown_key();
        match &self.fault {
            Fault::Unreadable(_) | Fault::NoText | Fault::NoToml(_) | Fault::Refused => {
                "correct the file".to_owned()
            }
            Fault::Unknown {
                instead: Some(name),
            } => format!("write `{name}` in place of the last part of `{key}`"),
            Fault::Unknown { instead: None } | Fault::NoToken | Fault::NoProjects => {
                format!("remove `{key}`")
            }
            Fault::Missing => format!("add `{key}`"),
            Fault::NotListed => format!(
                "write `{key} = true`, or `projects = false` for a service with no projects"
            ),
            Fault::ListedOnly => format!("write `{key} = false`, or remove `projects = false`"),
            Fault::NoSocket => format!("add `socket = true`, or remove `{key}`"),
            Fault::NoEntry { .. } => {
                "run `agents-bunker catalog list`, and write one of its names".to_owned()
            }
            Fault::SamePort { .. } => format!("set `{key}` to a free port"),
            Fault::TwoValues { .. } => "correct one of the two files, or take it out".to_owned(),
            Fault::SecondCredential { .. } => format!("keep one of the two, or remove `{key}`"),
            Fault::NoRenewal { .. } => "use the key `token`".to_owned(),
            Fault::Relative => "set the variable to an absolute path".to_owned(),
            Fault::NoSsh => "use the key `token`, or an `ssh://` address".to_owned(),
            Fault::NoFolder | Fault::NoProject | Fault::NoVariable => {
                format!("correct the name of `{key}`")
            }
            Fault::BadLine { .. } => "correct the line".to_owned(),
            Fault::Wrong { .. }
            | Fault::ExtendsItself
            | Fault::WrongKind { .. }
            | Fault::NoStorage
            | Fault::NoAction => format!("correct the value of `{key}`"),
        }
    }
}

/// The mistakes of a configuration.
#[derive(Debug)]
pub struct Mistakes {
    pub problems: Vec<Problem>,
    /// Each check ran, so no more mistakes can follow after a correction.
    pub is_complete: bool,
}

/// A file or a value that does not read ends the checks.
impl From<Vec<Problem>> for Mistakes {
    fn from(problems: Vec<Problem>) -> Self {
        Self {
            problems,
            is_complete: false,
        }
    }
}
