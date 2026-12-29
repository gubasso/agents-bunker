//! The types of `config.toml`. The first sentence of each comment is the meaning
//! that `config options` prints.

use std::collections::BTreeMap;

use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::{Deserialize, Serialize};
use toml::value::Datetime;

use crate::domain::schema::{DATE, SECRET_FORMS};
use crate::domain::text::{
    Address, FilePattern, InnerPath, Line, PathText, Pattern, Remote, SecretPath, Text,
    VariableName,
};

/// The whole configuration.
#[derive(Debug, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Config {
    /// The format of the file.
    pub version: Format,
    /// The agents whose paths open in each session.
    #[serde(default)]
    #[schemars(extend("x-accepted" = "names of agent files"))]
    pub agents: Vec<String>,
    /// The tools that work in each session.
    #[serde(default)]
    #[schemars(extend("x-accepted" = "names of tool files of the kind `tool`"))]
    pub tools: Vec<String>,
    #[serde(default)]
    pub jail: Jail,
    #[serde(default)]
    #[schemars(extend("x-part" = "<name>"))]
    pub services: BTreeMap<String, Service>,
    #[serde(default)]
    #[schemars(extend("x-part" = "\"<folder>\""))]
    pub projects: BTreeMap<String, Project>,
    #[serde(default)]
    pub personal_values: PersonalValues,
    #[serde(default)]
    pub doctor: Doctor,
}

/// The number of the current format, the only one so far.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize)]
#[serde(try_from = "i64", into = "i64")]
pub struct Format;

impl Format {
    const NUMBER: i64 = 1;
}

impl TryFrom<i64> for Format {
    type Error = &'static str;

    fn try_from(number: i64) -> Result<Self, Self::Error> {
        if number == Self::NUMBER {
            Ok(Self)
        } else {
            Err("another format")
        }
    }
}

impl From<Format> for i64 {
    fn from(_: Format) -> Self {
        Format::NUMBER
    }
}

impl JsonSchema for Format {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "format".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({ "type": "integer", "const": Self::NUMBER })
    }
}

/// The table `jail`.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields, default)]
pub struct Jail {
    /// The folders that hold the projects, which the jail shows read-only.
    #[schemars(extend("x-accepted" = "folders"))]
    pub projects: Vec<PathText>,
    /// The patterns of more project folders that each session can write.
    pub write_projects: Vec<Pattern>,
    /// The files of a main checkout that a session cannot change.
    pub protected_project_files: Vec<InnerPath>,
    /// More paths that the jail shows read-only.
    pub read_only: Vec<PathText>,
    /// More paths outside the projects that the jail shows writable.
    pub writable: Vec<WritablePath>,
    /// The paths that the jail hides, also inside an open folder.
    pub hidden: Vec<PathText>,
    /// The folders inside a writable path that stay read-only.
    pub protected: Vec<PathText>,
    /// The folders that the jail shows empty, except for the parts that an entry keeps.
    #[schemars(extend("x-accepted" = "tables `{ path, keep }`, where `keep` lists subfolders"))]
    pub masked: Vec<MaskedPath>,
    /// The variables of the caller that do not reach the jail.
    pub remove_env: Vec<VariableName>,
    /// The variables that each session gets.
    #[schemars(extend("x-accepted" = "variable names and values"))]
    pub env: BTreeMap<String, String>,
}

impl Default for Jail {
    fn default() -> Self {
        Self {
            projects: Text::new("~/Projects").into_iter().collect(),
            write_projects: Vec::new(),
            protected_project_files: Vec::new(),
            read_only: Vec::new(),
            writable: Vec::new(),
            hidden: Vec::new(),
            protected: Vec::new(),
            masked: Vec::new(),
            remove_env: Vec::new(),
            env: BTreeMap::new(),
        }
    }
}

/// A writable folder, or a writable file.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(untagged)]
#[schemars(
    title = "path",
    extend(
        "x-accepted" = "a path that starts with `~/`, `/`, or a variable such as `$HOME`, or `{ path, kind = \"file\" }` for a file",
        "x-quoted" = true
    )
)]
pub enum WritablePath {
    Folder(PathText),
    File(WritableFile),
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WritableFile {
    pub path: PathText,
    pub kind: FileKind,
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum FileKind {
    File,
}

/// A folder that the jail shows empty, with the parts that it keeps.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MaskedPath {
    pub path: PathText,
    pub keep: Vec<InnerPath>,
}

/// The table `services.<name>`.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields, default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each one is a key of the user"
)]
pub struct Service {
    /// The service file, which is the one with the name of the table by default.
    #[schemars(extend("x-accepted" = "the name of a service file"))]
    pub template: Option<String>,
    /// The address of the service, which the service file can give.
    pub url: Option<Address>,
    /// The local port of the service, which the service file gives by default.
    pub port: Option<Port>,
    /// Allows an action on each listed project, with its default in the service file.
    #[schemars(extend("x-part" = "<action>"))]
    pub allow: BTreeMap<String, bool>,
    #[schemars(extend("x-part" = "\"<project>\""))]
    pub projects: BTreeMap<String, ServiceProject>,
    /// Gives a session the variables and the client files of the service.
    pub client_settings: bool,
    /// The next step that the refusal of a push names.
    pub push_help: Line,
    /// A value that the service file asks for.
    #[schemars(extend("x-part" = "<key>"))]
    pub settings: BTreeMap<String, SettingValue>,
    /// The source of the token.
    pub token: Option<SecretSource>,
    /// The source of the private key that signs the request for a token.
    pub signing_key: Option<SecretSource>,
    /// The day when the user made the signing key.
    pub key_created: Option<Day>,
    /// Replaces the token at the interval of the service file.
    pub rotate: bool,
    /// The SSH private key for an `ssh://` address.
    pub key: Option<SecretPath>,
    /// The remote of rclone that a storage service serves, such as `cloud-crypt:`.
    pub remote: Option<Remote>,
    /// The configuration file of rclone, which is the default file of rclone when unset.
    pub rclone_config: Option<PathText>,
    /// Requires that the remote is encrypted.
    pub encrypted: bool,
    /// Deletes a file with no hidden copy.
    pub permanent_delete: bool,
}

impl Default for Service {
    fn default() -> Self {
        Self {
            template: None,
            url: None,
            port: None,
            allow: BTreeMap::new(),
            projects: BTreeMap::new(),
            client_settings: true,
            push_help: Line::default(),
            settings: BTreeMap::new(),
            token: None,
            signing_key: None,
            key_created: None,
            rotate: false,
            key: None,
            remote: None,
            rclone_config: None,
            encrypted: true,
            permanent_delete: false,
        }
    }
}

impl Service {
    /// The name of the service file of the service `name`.
    pub fn template<'a>(&'a self, name: &'a str) -> &'a str {
        self.template.as_deref().unwrap_or(name)
    }
}

/// The table `services.<name>.projects."<project>"`.
#[derive(Debug, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields, default)]
pub struct ServiceProject {
    /// Allows an action on this project, in place of the value for each project.
    #[schemars(extend("x-part" = "<action>"))]
    pub allow: BTreeMap<String, bool>,
}

/// A port of the gateway.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(try_from = "u16", into = "u16")]
pub struct Port(u16);

impl Port {
    const FIRST: u16 = 1024;
}

impl TryFrom<u16> for Port {
    type Error = &'static str;

    fn try_from(number: u16) -> Result<Self, Self::Error> {
        if number >= Self::FIRST {
            Ok(Self(number))
        } else {
            Err("a low port")
        }
    }
}

impl From<Port> for u16 {
    fn from(port: Port) -> Self {
        port.0
    }
}

impl JsonSchema for Port {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "port".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({
            "type": "integer",
            "minimum": Self::FIRST,
            "maximum": u16::MAX,
            "x-accepted": format!("{} to {}", Self::FIRST, u16::MAX),
        })
    }
}

// The comment is not for a user, because each key under `settings` has its own.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(untagged)]
#[schemars(title = "string or integer")]
pub enum SettingValue {
    Text(String),
    Number(i64),
}

/// Where a secret comes from.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(
    title = "secret source",
    extend("x-accepted" = SECRET_FORMS)
)]
pub enum SecretSource {
    /// The secret is in a file.
    File(SecretPath),
    /// The secret is the output of a command.
    Command(String),
}

/// A date with no time.
#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(try_from = "Datetime", into = "Datetime")]
pub struct Day(Datetime);

impl TryFrom<Datetime> for Day {
    type Error = &'static str;

    fn try_from(date: Datetime) -> Result<Self, Self::Error> {
        if date.date.is_some() && date.time.is_none() {
            Ok(Self(date))
        } else {
            Err("no day")
        }
    }
}

impl From<Day> for Datetime {
    fn from(day: Day) -> Self {
        day.0
    }
}

impl JsonSchema for Day {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "date".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({
            "title": "date",
            "x-accepted": "such as 2026-01-31",
            "const": DATE,
        })
    }
}

/// The table `projects."<folder>"`.
#[derive(Debug, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields, default)]
pub struct Project {
    /// The variables that a session in this project gets.
    #[schemars(extend("x-accepted" = "variable names and values"))]
    pub env: BTreeMap<String, String>,
    pub large_files: LargeFiles,
}

/// The table `projects."<folder>".large_files`.
#[derive(Debug, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields, default)]
pub struct LargeFiles {
    /// The tool that copies the large files of this project.
    #[schemars(extend("x-accepted" = "the name of a tool file of the kind `large-files`"))]
    pub tool: Option<String>,
    /// The storage service for the large files of this project.
    #[schemars(extend("x-accepted" = "the name of a storage service"))]
    pub storage: Option<String>,
}

/// The table `personal_values`.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields, default)]
pub struct PersonalValues {
    /// The folder that holds the secret values of each project.
    #[schemars(extend("x-accepted" = "a folder"))]
    pub folder: Option<PathText>,
}

impl Default for PersonalValues {
    fn default() -> Self {
        Self {
            folder: Text::new("~/.config/project-env"),
        }
    }
}

/// The table `doctor`.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields, default)]
pub struct Doctor {
    /// More paths of a credential that the diagnosis looks for in the jail.
    pub credential_paths: Vec<PathText>,
    /// More sockets of the host that the diagnosis looks for in the jail.
    pub socket_paths: Vec<PathText>,
    /// The names of files in a project that can hold a secret.
    pub secret_names: Vec<FilePattern>,
}

impl Default for Doctor {
    fn default() -> Self {
        Self {
            credential_paths: Vec::new(),
            socket_paths: Vec::new(),
            secret_names: [".envrc.local", ".env.local"]
                .iter()
                .filter_map(|name| Text::new(name))
                .collect(),
        }
    }
}
