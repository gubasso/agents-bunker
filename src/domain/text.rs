//! The forms of a text in a configuration or catalog file. Each form has one
//! function that judges a text, for `serde` and for the schema.

use std::fmt;
use std::marker::PhantomData;
use std::path::Path;

use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use super::lines;

/// One form of a text.
pub trait Form {
    /// The name of the form in a schema.
    const NAME: &str;
    /// The type that a user reads.
    const TYPE: &str = Self::NAME;
    /// The accepted values, for a user.
    const ACCEPTED: &str;
    /// A message can quote a wrong value. Each other value can be a secret.
    /// SATISFIES config:unknown-key-is-an-error
    const QUOTED: bool = false;
    /// A user can write a secret into a wrong value, so its message names the
    /// forms of a secret source.
    /// SATISFIES config:secret-in-the-configuration-is-an-error
    const TEMPTS: bool = false;

    /// Tells whether a text has the form.
    fn accepts(text: &str) -> bool;
}

/// A text that has the form `F`.
pub struct Text<F> {
    value: String,
    form: PhantomData<F>,
}

/// A path of the host.
pub type PathText = Text<OfPath>;
/// The path of a file that is a secret or holds one.
pub type SecretPath = Text<OfSecretPath>;
/// A line of the lists `show` and `write`.
pub type ListLine = Text<OfListLine>;
/// A path inside a project.
pub type InnerPath = Text<OfInnerPath>;
/// The name of a folder for the sessions of an agent.
pub type FolderName = Text<OfFolderName>;
/// The name of a file, with `*`.
pub type FilePattern = Text<OfFilePattern>;
/// The address of a service.
pub type Address = Text<OfAddress>;
/// A remote of rclone, with an optional path.
pub type Remote = Text<OfRemote>;
/// A text of one line.
pub type Line = Text<OfLine>;

/// The name of an environment variable.
pub type VariableName = Text<OfVariableName>;

/// The name of a form, and the function that judges a text.
type Judge = (&'static str, fn(&str) -> bool);

/// Each form with its judge, for the validator of a schema.
pub const FORMS: [Judge; 10] = [
    of::<OfPath>(),
    of::<OfSecretPath>(),
    of::<OfListLine>(),
    of::<OfInnerPath>(),
    of::<OfFolderName>(),
    of::<OfFilePattern>(),
    of::<OfAddress>(),
    of::<OfRemote>(),
    of::<OfLine>(),
    of::<OfVariableName>(),
];

const fn of<F: Form>() -> Judge {
    (F::NAME, F::accepts)
}

impl<F: Form> Text<F> {
    /// Takes a text that has the form.
    pub fn new(value: &str) -> Option<Self> {
        F::accepts(value).then(|| Self {
            value: value.to_owned(),
            form: PhantomData,
        })
    }

    pub fn as_str(&self) -> &str {
        &self.value
    }
}

impl<F> fmt::Debug for Text<F> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.value.fmt(f)
    }
}

impl<'de, F: Form> Deserialize<'de> for Text<F> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = String::deserialize(deserializer)?;
        // The error never holds the value.
        Self::new(&value).ok_or_else(|| D::Error::custom(format_args!("no {}", F::NAME)))
    }
}

impl<F> Serialize for Text<F> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.value)
    }
}

impl<F: Form> JsonSchema for Text<F> {
    fn inline_schema() -> bool {
        true
    }

    fn schema_name() -> std::borrow::Cow<'static, str> {
        F::NAME.into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({
            "type": "string",
            "title": F::TYPE,
            "format": F::NAME,
            "x-accepted": F::ACCEPTED,
            "x-quoted": F::QUOTED,
            "x-tempts": F::TEMPTS,
        })
    }
}

/// A path starts at the home folder, at the root, or with a variable.
pub fn is_path(text: &str) -> bool {
    text.starts_with("~/")
        || text.starts_with('/')
        || text.strip_prefix('$').is_some_and(|rest| {
            let name = rest.split('/').next().unwrap_or_default();
            name.starts_with(|letter: char| letter.is_ascii_alphabetic() || letter == '_')
                && name
                    .chars()
                    .all(|letter| letter.is_ascii_alphanumeric() || letter == '_')
        })
}

pub struct OfPath;

impl Form for OfPath {
    const NAME: &str = "path";
    const ACCEPTED: &str = "a path that starts with `~/`, `/`, or a variable such as `$HOME`";
    const QUOTED: bool = true;

    fn accepts(text: &str) -> bool {
        is_path(text)
    }
}

pub struct OfSecretPath;

impl Form for OfSecretPath {
    const NAME: &str = "secret path";
    const TYPE: &str = OfPath::TYPE;
    const ACCEPTED: &str = OfPath::ACCEPTED;

    fn accepts(text: &str) -> bool {
        is_path(text)
    }
}

pub struct OfListLine;

impl Form for OfListLine {
    const NAME: &str = "list line";
    const TYPE: &str = "string";
    const ACCEPTED: &str = "a line such as `~/a/` or `!*.key`";
    const QUOTED: bool = true;

    fn accepts(text: &str) -> bool {
        lines::Line::read(text).is_ok()
    }
}

pub struct OfInnerPath;

impl Form for OfInnerPath {
    const NAME: &str = "relative path";
    const ACCEPTED: &str = "a relative path with no `..`";
    const QUOTED: bool = true;

    fn accepts(text: &str) -> bool {
        !text.is_empty() && !is_path(text) && text.split('/').all(|part| part != "..")
    }
}

pub struct OfFolderName;

/// SATISFIES agents:sessions-have-a-folder-of-their-own
impl Form for OfFolderName {
    const NAME: &str = "folder name";
    const ACCEPTED: &str = "the name of one folder. To use a folder of the host, set the variable to it in your shell, and open it with a line of `write` in an own agent file that extends the shipped one";

    fn accepts(text: &str) -> bool {
        !text.starts_with('$') && Path::new(text).file_name() == Some(text.as_ref())
    }
}

pub struct OfFilePattern;

impl Form for OfFilePattern {
    const NAME: &str = "file pattern";
    const ACCEPTED: &str = "a file name with no `/`, where `*` stands for any text";
    const QUOTED: bool = true;

    fn accepts(text: &str) -> bool {
        !text.is_empty() && !text.contains('/')
    }
}

pub struct OfAddress;

impl Form for OfAddress {
    const NAME: &str = "address";
    const ACCEPTED: &str = "an `https://`, `http://`, or `ssh://` address with no `?`, no `#`, and no login, except the user of `ssh://`";
    const TEMPTS: bool = true;

    /// A query and a fragment can hold a token.
    fn accepts(text: &str) -> bool {
        let is_wrong =
            |letter: char| letter.is_whitespace() || letter.is_control() || "?#".contains(letter);
        if text.contains(is_wrong) {
            return false;
        }
        let Some((scheme, rest)) = text.split_once("://") else {
            return false;
        };
        // A login can hold a slash, so no `@` passes at any place.
        let host = match (scheme, rest.split_once('@')) {
            ("https" | "http" | "ssh", None) => rest,
            ("ssh", Some((user, host))) if is_user(user) && !host.contains('@') => host,
            _ => return false,
        };
        !host.is_empty() && !host.starts_with('/')
    }
}

/// The name of a user, with no password and no code for a letter.
fn is_user(text: &str) -> bool {
    !text.is_empty()
        && text
            .chars()
            .all(|letter| letter.is_ascii_alphanumeric() || "._-".contains(letter))
}

pub struct OfRemote;

impl Form for OfRemote {
    const NAME: &str = "remote";
    const TYPE: &str = "string";
    const ACCEPTED: &str = "a remote name of the rclone configuration, `:`, and an optional path that does not start with `//`";
    const TEMPTS: bool = true;

    /// The other forms of rclone take parameters, such as a password. The
    /// documentation of rclone gives the characters of a name. A path that starts
    /// with `//` is the rest of an address, which can hold a login.
    fn accepts(text: &str) -> bool {
        text.split_once(':').is_some_and(|(name, path)| {
            !name.is_empty()
                && !name.starts_with(['-', ' '])
                && !name.ends_with(' ')
                && name
                    .chars()
                    .all(|letter| letter.is_alphanumeric() || "_-.+@ ".contains(letter))
                && !path.starts_with("//")
                && !path.contains(char::is_control)
        })
    }
}

pub struct OfLine;

impl Form for OfLine {
    const NAME: &str = "line";
    const ACCEPTED: &str = "a text of one line";

    fn accepts(text: &str) -> bool {
        !text.contains(char::is_control)
    }
}

impl Default for Line {
    fn default() -> Self {
        Self {
            value: String::new(),
            form: PhantomData,
        }
    }
}

pub struct OfVariableName;

impl Form for OfVariableName {
    const NAME: &str = "variable name";
    const ACCEPTED: &str = "a variable name with no `=`";

    fn accepts(text: &str) -> bool {
        !text.is_empty() && !text.contains(|letter: char| letter == '=' || letter.is_control())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check<F: Form>(accepted: &[&str], refused: &[&str]) {
        for text in accepted {
            assert!(F::accepts(text), "{}: {text:?}", F::NAME);
        }
        for text in refused {
            assert!(!F::accepts(text), "{}: {text:?}", F::NAME);
        }
    }

    #[test]
    fn each_form_accepts_its_texts_only() {
        check::<OfPath>(
            &["~/a", "/a", "$HOME", "$XDG_DATA_HOME/a"],
            &["", "a", "~", "~ada/a", "$", "$/a", "$1", "$A-B/c", "./a"],
        );
        check::<OfInnerPath>(
            &[".envrc", ".tool/settings.json", "a..b"],
            &["", "/a", "~/a", "$HOME/a", "../a", "a/.."],
        );
        check::<OfFilePattern>(&[".env.local", "*.key"], &["", "a/b"]);
        check::<OfAddress>(
            &[
                "https://a.example",
                "http://127.0.0.1:1/x",
                "ssh://git@a:22",
            ],
            &[
                "",
                "a.example",
                "https://",
                "https:///a",
                "ftp://a",
                "https://a b",
                "https://ada:abc@a",
                "https://a/x?token=abc",
                "https://a?token=abc",
                "https://a/x#abc",
                "ssh://git@a/x?token=abc",
            ],
        );
        check::<OfRemote>(
            &[
                "cloud:",
                "cloud-crypt:a/b",
                "my cloud_1.a+b@c:",
                "nuage\u{e9}:a:b",
                "cloud:/a//b",
            ],
            &[
                "",
                "cloud",
                ":",
                "/a",
                ":webdav,pass=b:",
                "cloud,pass=b:",
                "-a:",
                " a:",
                "a :",
                "a:\n",
                "https://ada:abc@h.example/x",
                "sftp://h.example/x",
            ],
        );
        check::<OfVariableName>(&["A", "MY_KEY"], &["", "A=1", "A\n"]);
        check::<OfLine>(&["", "ask me"], &["a\nb", "a\u{1b}[1m"]);
    }
}
