//! Stand-in programs for the coding agents.

use toml::Table;

use super::Fixture;
use super::forge::shipped_file;

/// The configuration that shows the stand-in programs in the jail.
pub const BIN: &str = "[jail]\nread_only = [\"{bin}\"]\n";

/// The names of the shipped agent files.
pub const AGENTS: [&str; 4] = ["claude", "codex", "pi", "opencode"];

/// An agent with its shipped file and a program that takes its place.
pub struct Agent {
    pub file: Table,
    pub command: String,
    /// The first folder that keeps the state of the agent, with `~/`.
    pub state: String,
}

impl Agent {
    /// Puts the program on the host. It answers with the number of its prompts,
    /// which it keeps in its state folder, and runs each prompt that starts with
    /// `!` as a command.
    pub fn install(fx: &Fixture, name: &str) -> Self {
        let file = shipped_file(fx, &format!("agents/{name}"));
        let command = file["command"].as_str().expect("a command").to_owned();
        let state = state_folder(&file).unwrap_or_else(|| panic!("{name} has no state folder"));
        fx.mkdir(&state);
        fx.script(
            format!("bin/{command}"),
            &format!(
                "#!/bin/sh\nfor prompt; do :; done\nstate={state}\necho \"$prompt\" >> \"$state/prompts\" || exit 1\n\
                 echo \"answer $(grep -c . \"$state/prompts\")\"\n\
                 case $prompt in \"!\"*) eval \"${{prompt#?}}\" ;; esac\n"
            ),
        );
        Self {
            file,
            command,
            state,
        }
    }

    /// The login files of the agent in the home folder, with `~/`. An entry can
    /// also start with a variable, which no test sets.
    pub fn login_files(&self) -> Vec<String> {
        let files = self.file.get("login").and_then(|login| login.get("files"));
        let files = files.and_then(toml::Value::as_array).into_iter().flatten();
        files
            .filter_map(toml::Value::as_str)
            .filter(|path| path.starts_with("~/"))
            .map(str::to_owned)
            .collect()
    }

    /// A text of the table `login`, or nothing.
    pub fn login(&self, key: &str) -> Option<String> {
        let login = self.file.get("login")?;
        Some(login.get(key)?.as_str()?.to_owned())
    }
}

/// A folder of the home folder that keeps the state of the agent: a writable one,
/// or a part that a masked folder keeps.
fn state_folder(file: &Table) -> Option<String> {
    let list = |key: &str| {
        file.get(key)
            .and_then(toml::Value::as_array)
            .into_iter()
            .flatten()
    };
    let home = |path: &str| path.starts_with("~/").then(|| path.to_owned());
    let writable = |entry: &toml::Value| {
        let kind = entry.get("kind").and_then(toml::Value::as_str);
        let path = entry.as_str().or_else(|| entry.get("path")?.as_str())?;
        home(path).filter(|_| kind != Some("file"))
    };
    let masked = |entry: &toml::Value| {
        let path = home(entry.get("path")?.as_str()?)?;
        let part = entry.get("keep")?.as_array()?.first()?.as_str()?;
        Some(format!("{}/{part}", path.trim_end_matches('/')))
    };
    list("writable")
        .find_map(writable)
        .or_else(|| list("masked").find_map(masked))
}
