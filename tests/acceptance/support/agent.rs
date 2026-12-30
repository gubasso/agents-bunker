//! Stand-in programs for the coding agents.

use toml::Table;

use super::Fixture;
use super::forge::shipped_file;

/// The configuration that shows the stand-in programs in the jail.
pub const BIN: &str = "[jail]\nshow = [\"{bin}/\"]\n";

/// The same configuration with more lines of `show`.
pub fn bin_and(lines: &[&str]) -> String {
    let all = [&["{bin}/"], lines].concat().join("\", \"");
    format!("[jail]\nshow = [\"{all}\"]\n")
}

/// The names of the shipped agent files.
pub const AGENTS: [&str; 4] = ["claude", "codex", "pi", "opencode"];

/// The folder of the host that holds the folders of the sessions.
pub const CLIENTS: &str = "~/.local/share/agents-bunker/clients";

/// An agent with its shipped file and a program that takes its place.
pub struct Agent {
    pub file: Table,
    pub command: String,
    /// The first folder of the host that keeps the state of the agent, with `~/`.
    pub state: String,
    /// The folders of the sessions: the start of a path in the agent file, the
    /// folder in the jail, and the folder of the host.
    folders: Vec<[String; 3]>,
}

impl Agent {
    /// Puts the program on the host. It answers with the number of its prompts,
    /// which it keeps in its state folder, and runs each prompt that starts with
    /// `!` as a command.
    pub fn install(fx: &Fixture, name: &str) -> Self {
        let file = shipped_file(fx, &format!("agents/{name}"));
        let command = file["command"].as_str().expect("a command").to_owned();
        let folders = session_folders(&file, name);
        // The folder of the sessions holds only logins where a token can replace them.
        let only_logins = file
            .get("login")
            .is_some_and(|login| login.get("token_env").is_some());
        let (state, inside) = if let (Some([_, inside, host]), false) =
            (folders.first(), only_logins)
        {
            // The program creates this folder.
            (host.clone(), inside.clone())
        } else {
            let state = state_folder(&file).unwrap_or_else(|| panic!("{name} has no state folder"));
            fx.mkdir(&state);
            (state.clone(), state)
        };
        fx.script(
            format!("bin/{command}"),
            &format!(
                "#!/bin/sh\nfor prompt; do :; done\nstate={inside}\necho \"$prompt\" >> \"$state/prompts\" || exit 1\n\
                 echo \"answer $(grep -c . \"$state/prompts\")\"\n\
                 case $prompt in \"!\"*) eval \"${{prompt#?}}\" ;; esac\n"
            ),
        );
        Self {
            file,
            command,
            state,
            folders,
        }
    }

    /// The login files of the agent on the host, with `~/`. An entry can also
    /// start with a variable, which no test sets.
    pub fn login_files(&self) -> Vec<String> {
        self.logins(2)
    }

    /// The paths of the same files in the jail.
    pub fn login_files_in_the_jail(&self) -> Vec<String> {
        self.logins(1)
    }

    /// The login files in a folder of the sessions, on the host and in the jail.
    pub fn logins_of_the_sessions(&self) -> Vec<(String, String)> {
        let files = self.login_files().into_iter();
        let files = files.zip(self.login_files_in_the_jail());
        files
            .filter(|(host, _)| host.starts_with(CLIENTS))
            .collect()
    }

    fn logins(&self, side: usize) -> Vec<String> {
        let files = self.file.get("login").and_then(|login| login.get("files"));
        let files = files.and_then(toml::Value::as_array).into_iter().flatten();
        files
            .filter_map(toml::Value::as_str)
            .map(|path| {
                let path = with_defaults(path);
                let inside = self.folders.iter().find_map(|folder| {
                    let rest = path.strip_prefix(&folder[0])?;
                    let whole = rest.is_empty() || rest.starts_with('/');
                    whole.then(|| format!("{}{rest}", folder[side]))
                });
                inside.unwrap_or(path)
            })
            .filter(|path| path.starts_with("~/"))
            .collect()
    }

    /// A text of the table `login`, or nothing.
    pub fn login(&self, key: &str) -> Option<String> {
        let login = self.file.get("login")?;
        Some(login.get(key)?.as_str()?.to_owned())
    }
}

/// A path of a catalog file with the default of each XDG variable.
fn with_defaults(path: &str) -> String {
    [
        ("$HOME", "~"),
        ("$XDG_CACHE_HOME", "~/.cache"),
        ("$XDG_CONFIG_HOME", "~/.config"),
        ("$XDG_DATA_HOME", "~/.local/share"),
        ("$XDG_STATE_HOME", "~/.local/state"),
    ]
    .iter()
    .find_map(|(name, folder)| {
        let rest = path.strip_prefix(name)?;
        (rest.is_empty() || rest.starts_with('/')).then(|| format!("{folder}{rest}"))
    })
    .unwrap_or_else(|| path.to_owned())
}

/// The entries of `session.folders`. For a variable, the folder has one path on
/// both sides. For a path, the jail shows the folder there.
fn session_folders(file: &Table, name: &str) -> Vec<[String; 3]> {
    let folders = file.get("session").and_then(|part| part.get("folders"));
    let folders = folders.and_then(toml::Value::as_table);
    folders
        .into_iter()
        .flatten()
        .map(|(key, folder)| {
            let folder = folder.as_str().expect("the name of a folder");
            let host = format!("{CLIENTS}/{name}/{folder}");
            if key.contains('/') {
                let path = with_defaults(key);
                [path.clone(), path, host]
            } else {
                [
                    format!("${}", key.trim_start_matches('$')),
                    host.clone(),
                    host,
                ]
            }
        })
        .collect()
}

/// The first folder of the home folder that the agent file opens for writing. A
/// line that ends in `/` names a folder.
fn state_folder(file: &Table) -> Option<String> {
    let lines = file.get("write").and_then(toml::Value::as_array);
    let mut lines = lines.into_iter().flatten().filter_map(toml::Value::as_str);
    let folder = lines.find(|line| line.starts_with("~/") && line.ends_with('/'));
    folder.map(|line| line.trim_end_matches('/').to_owned())
}
