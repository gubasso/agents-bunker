//! The calls of the git safeguard: the hook as an agent starts it, and the
//! commands that read a save.

use std::path::Path;

use serde_json::{Value, json};

use super::Fixture;
use super::fixture::Outcome;

/// The input that an agent sends before it runs a shell command in a folder.
pub fn input(folder: &Path, command: &str) -> String {
    json!({ "tool_input": { "command": command }, "cwd": folder }).to_string()
}

/// Passes a shell command to the hook, which starts in another folder.
#[track_caller]
pub fn hook(fx: &Fixture, folder: &Path, command: &str) -> Outcome {
    let hook = fx.ab(&["safeguard", "hook"]);
    hook.stdin(&input(folder, command)).go()
}

/// Runs a command that reads or restores a save.
#[track_caller]
pub fn safeguard(fx: &Fixture, folder: &Path, args: &[&str]) -> Outcome {
    let args = [&["safeguard"], args].concat();
    fx.ab(&args).dir(folder).go()
}

/// The saves that `list --json` prints, the newest first.
pub fn listed(outcome: Outcome) -> Vec<Value> {
    let object = outcome.exits(0).json();
    object["saves"].as_array().expect("the saves").clone()
}

/// The saves of a repository, the newest first.
#[track_caller]
pub fn saves(fx: &Fixture, folder: &Path) -> Vec<Value> {
    listed(safeguard(fx, folder, &["list", "--json"]))
}

/// The id of a save.
pub fn id(save: &Value) -> &str {
    save["id"].as_str().expect("an id")
}

/// Makes a save with the hook, and returns its id.
#[track_caller]
pub fn save(fx: &Fixture, folder: &Path, command: &str) -> String {
    hook(fx, folder, command).exits(0);
    let saves = saves(fx, folder);
    id(saves.first().expect("a save")).to_owned()
}

/// The content of a save.
#[track_caller]
pub fn show(fx: &Fixture, folder: &Path, id: &str) -> Value {
    let show = safeguard(fx, folder, &["show", id, "--json"]);
    show.exits(0).json()
}

/// Restores from a save.
#[track_caller]
pub fn restore(fx: &Fixture, folder: &Path, id: &str, more: &[&str]) -> Outcome {
    safeguard(fx, folder, &[&["restore", id], more].concat())
}
