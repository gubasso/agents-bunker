//! The types of the catalog files. The interface contract of each domain states
//! the meaning of the fields.

use std::collections::BTreeMap;
use std::net::Ipv4Addr;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::config::types::{Format, Port};
use crate::domain::text::{Address, FolderName, InnerPath, ListLine, PathText, VariableName};

/// `agents/<name>.toml`.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AgentFile {
    pub version: Format,
    /// This field and `command` can come from the file that this one extends.
    pub description: Option<String>,
    pub shipped_checksum: Option<String>,
    pub command: Option<String>,
    pub extends: Option<String>,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub show: Vec<ListLine>,
    #[serde(default)]
    pub write: Vec<ListLine>,
    /// The folders of a server or of a login, which each session hides.
    #[serde(default)]
    pub hidden_folders: Vec<PathText>,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    #[serde(default)]
    pub protected_project_files: Vec<InnerPath>,
    pub skills: Option<PathText>,
    #[serde(default)]
    pub session_files: Vec<ClientFile>,
    #[serde(default)]
    pub login: AgentLogin,
    #[serde(default)]
    pub session: AgentSession,
}

/// What only the sessions of an agent use.
#[derive(Debug, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields, default)]
pub struct AgentSession {
    /// A variable or a path, and the name of the folder for it.
    pub folders: BTreeMap<String, FolderName>,
}

#[derive(Debug, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields, default)]
pub struct AgentLogin {
    pub files: Vec<PathText>,
    pub visible_reason: Option<String>,
    pub token_env: Option<VariableName>,
    pub pipe_env: Option<VariableName>,
    pub token_step: Option<String>,
}

/// A file that the jail shows, with its text.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ClientFile {
    pub path: PathText,
    pub content: String,
}

/// `tools/<name>.toml`.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ToolFile {
    pub version: Format,
    pub description: String,
    pub shipped_checksum: Option<String>,
    pub kind: ToolKind,
    #[serde(default)]
    pub show: Vec<ListLine>,
    #[serde(default)]
    pub write: Vec<ListLine>,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    #[serde(default)]
    pub git_config: BTreeMap<String, String>,
    #[serde(default)]
    pub session_files: Vec<ClientFile>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum ToolKind {
    Tool,
    LargeFiles,
}

/// `services/<name>.toml`.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ServiceFile {
    pub version: Format,
    pub description: String,
    pub shipped_checksum: Option<String>,
    pub port: Port,
    pub url: Option<Address>,
    #[serde(default)]
    pub local_host: LocalHost,
    #[serde(default)]
    pub hosts: BTreeMap<String, String>,
    #[serde(default)]
    pub socket: bool,
    #[serde(default)]
    pub follow_redirects: bool,
    #[serde(default = "yes")]
    pub projects: bool,
    #[serde(default)]
    pub upstreams: Vec<Upstream>,
    #[serde(default)]
    pub credential: Credential,
    #[serde(default)]
    pub git: Git,
    #[serde(default)]
    pub commands: BTreeMap<String, String>,
    #[serde(default)]
    pub settings: Vec<String>,
    pub actions: BTreeMap<String, Action>,
    pub rules: Vec<Rule>,
    #[serde(default)]
    pub session: Session,
    pub test: TestRequest,
}

const fn yes() -> bool {
    true
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, JsonSchema)]
pub enum LocalHost {
    #[default]
    #[serde(rename = "127.0.0.2")]
    First,
    #[serde(rename = "127.0.0.3")]
    Second,
}

impl LocalHost {
    pub const fn address(self) -> Ipv4Addr {
        match self {
            Self::First => Ipv4Addr::new(127, 0, 0, 2),
            Self::Second => Ipv4Addr::new(127, 0, 0, 3),
        }
    }
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Upstream {
    pub path: String,
    pub url: Option<Address>,
    pub strip: Option<String>,
    #[serde(default)]
    pub replace: BTreeMap<String, String>,
    pub credential: Option<CredentialForm>,
}

#[derive(Debug, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields, default)]
pub struct CredentialForm {
    pub header: Option<String>,
    pub form: Option<String>,
    pub remove: Vec<String>,
}

#[derive(Debug, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields, default)]
pub struct Credential {
    pub header: Option<String>,
    pub form: Option<String>,
    pub remove: Vec<String>,
    pub renew: Option<Renewal>,
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Renewal {
    pub method: RenewalMethod,
    pub url: Address,
    pub every: String,
    pub lifetime: Option<String>,
    pub issuer: Option<String>,
    pub token_field: String,
    pub expiry_field: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum RenewalMethod {
    SignedExchange,
    Rotate,
}

#[derive(Debug, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields, default)]
pub struct Git {
    pub addresses: Vec<String>,
    pub config: BTreeMap<String, String>,
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Action {
    pub default: bool,
    pub listed_only: bool,
    pub covers: String,
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    pub action: String,
    pub methods: Vec<String>,
    pub path: String,
    #[serde(default)]
    pub query: BTreeMap<String, String>,
    #[serde(default)]
    pub headers: BTreeMap<String, String>,
    #[serde(default)]
    pub body: Vec<String>,
    #[serde(default)]
    pub graphql: GraphQl,
    #[serde(default)]
    pub project: ProjectOfBody,
    pub reason: String,
    pub source: Option<String>,
}

impl Rule {
    /// Tells whether the rule reads more of a request than its method and its path.
    pub fn reads_more(&self) -> bool {
        !(self.query.is_empty() && self.headers.is_empty() && self.body.is_empty())
            || self.graphql != GraphQl::default()
            || self.project != ProjectOfBody::default()
    }
}

/// The action of a rule that no setting allows.
pub const NEVER: &str = "never";

#[derive(Debug, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields, default)]
pub struct GraphQl {
    pub queries: bool,
    pub mutations: Vec<String>,
}

#[derive(Debug, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields, default)]
pub struct ProjectOfBody {
    pub field: Option<String>,
    pub id_field: Option<String>,
    pub lookup: Option<Lookup>,
}

#[derive(Debug, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Lookup {
    pub method: String,
    pub path: String,
    pub body: String,
    pub field: String,
}

#[derive(Debug, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields, default)]
pub struct Session {
    pub env: BTreeMap<String, String>,
    pub files: Vec<ClientFile>,
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TestRequest {
    pub method: String,
    pub path: String,
    pub status: u16,
}

/// `checks/credentials.toml`.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CredentialList {
    pub version: Format,
    pub description: String,
    pub shipped_checksum: Option<String>,
    pub paths: Vec<Listed>,
    pub sockets: Vec<Listed>,
}

/// A path with the reason why the jail must not show it.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Listed {
    pub path: PathText,
    pub reason: String,
}
