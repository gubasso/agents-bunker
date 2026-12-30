//! The list of the available settings, which comes from the types.

use serde::Serialize;
use serde_json::Value;

use super::types::Config;
use crate::domain::key::Key;
use crate::domain::schema::{Node, Schema};
use crate::domain::value::line_of;

/// One available setting.
#[derive(Debug, Serialize)]
pub struct Setting {
    pub key: String,
    #[serde(rename = "type")]
    pub type_name: String,
    /// The list of the accepted values, one text for a form, or nothing for each
    /// value of the type.
    pub accepted: Option<Value>,
    /// The default, or nothing where the key has no fixed one.
    pub default: Option<Value>,
    pub description: String,
    /// The configuration holds no secret.
    pub secret: bool,
    #[serde(skip)]
    parts: Vec<Part>,
}

/// One part of the key of a setting.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Part {
    Fixed(String),
    /// A name that the user picks. The text stands for it.
    Free(String),
}

impl Part {
    fn text(&self) -> &str {
        match self {
            Self::Fixed(text) | Self::Free(text) => text,
        }
    }
}

/// Each setting under the prefix, sorted by the parts of its key.
pub fn settings(prefix: &Key) -> Vec<Setting> {
    let mut found = Vec::new();
    collect(Schema::of::<Config>().root(), &[], "", &mut found);
    found.retain(|setting| setting.is_under(prefix));
    found.sort_by(|one, other| {
        let texts = |setting: &Setting| -> Vec<String> {
            let parts = setting.parts.iter();
            parts.map(|part| part.text().to_owned()).collect()
        };
        texts(one).cmp(&texts(other))
    });
    found
}

fn collect(node: Node<'_>, parts: &[Part], above: &str, found: &mut Vec<Setting>) {
    let description = node.description().unwrap_or(above);
    let inside = |part| [parts, &[part]].concat();
    if let Some((name, inner)) = node.free_part() {
        let part = Part::Free(name.to_owned());
        return collect(inner, &inside(part), description, found);
    }
    let mut keys = node.properties().peekable();
    if keys.peek().is_some() {
        for (name, inner) in keys {
            let part = Part::Fixed(name.to_owned());
            collect(inner, &inside(part), description, found);
        }
        return;
    }
    let mut parts = parts.to_vec();
    let key = parts.iter().map(Part::text).collect::<Vec<_>>().join(".");
    if node.is_open_table() {
        // The key of an entry selects its table.
        parts.push(Part::Free(String::new()));
    }
    found.push(Setting {
        key,
        type_name: node.type_name(),
        accepted: node.accepted(),
        default: node.default().cloned(),
        description: description.to_owned(),
        secret: false,
        parts,
    });
}

impl Setting {
    fn is_under(&self, prefix: &Key) -> bool {
        prefix.0.len() <= self.parts.len()
            && prefix
                .0
                .iter()
                .zip(&self.parts)
                .all(|(name, part)| matches!(part, Part::Free(_)) || part.text() == name)
    }

    /// The five fields of the plain output, with a tab between them.
    pub fn line(&self) -> String {
        let accepted = self.accepted.as_ref().map(|accepted| match accepted {
            Value::Array(values) => {
                let values = values.iter().map(Value::to_string);
                values.collect::<Vec<_>>().join(", ")
            }
            Value::String(text) => text.clone(),
            other => other.to_string(),
        });
        let default = self
            .default
            .as_ref()
            .and_then(|default| toml::Value::try_from(default).ok())
            .map(|default| line_of(&default));
        [
            &self.key,
            &self.type_name,
            accepted.as_deref().unwrap_or("-"),
            default.as_deref().unwrap_or("-"),
            &self.description,
        ]
        .join("\t")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(prefix: &str) -> Vec<String> {
        let prefix = Key::parse(prefix).expect("a key");
        settings(&prefix)
            .into_iter()
            .map(|setting| setting.key)
            .collect()
    }

    #[test]
    fn a_prefix_selects_whole_parts() {
        for (prefix, expected) in [
            ("jail.show", &["jail.show"][..]),
            ("jail.env.FOO", &["jail.env"]),
            ("jail.env.FOO.more", &[]),
            ("jail.show.more", &[]),
            ("jai", &[]),
            ("services.github.port", &["services.<name>.port"]),
            (
                "services.\"a.b\".allow",
                &["services.<name>.allow.<action>"],
            ),
            (
                "services.github.projects.\"acme/foo\"",
                &["services.<name>.projects.\"<project>\".allow.<action>"],
            ),
            ("projects.\"~/foo\".env.A", &["projects.\"<folder>\".env"]),
        ] {
            assert_eq!(keys(prefix), expected, "{prefix}");
        }
    }

    #[test]
    fn a_line_shows_what_a_user_can_write() {
        let line = |key: &str| {
            let key = Key::parse(key).expect("a key");
            settings(&key).first().map(Setting::line)
        };
        for (key, expected) in [
            ("version", "version\tinteger\t1\t-\tThe format of the file."),
            (
                "jail.env",
                "jail.env\ttable of strings\tvariable names and values\t{}\tThe variables that each session gets.",
            ),
            (
                "jail.processes",
                "jail.processes\tstring\t\"see\", \"manage\"\t\"see\"\tLets a session only see the processes outside of it, or also manage them with signals.",
            ),
            (
                "projects.a.processes",
                "projects.\"<folder>\".processes\tstring\t\"see\", \"manage\"\t-\tReplaces `jail.processes` for this project.",
            ),
            (
                "services.a.encrypted",
                "services.<name>.encrypted\tboolean\ttrue, false\ttrue\tRequires that the remote is encrypted.",
            ),
            (
                "services.a.port",
                "services.<name>.port\tinteger\t1024 to 65535\t-\tThe local port of the service, which the service file gives by default.",
            ),
            (
                "services.a.key_created",
                "services.<name>.key_created\tdate\tsuch as 2026-01-31\t-\tThe day when the user made the signing key.",
            ),
            (
                "services.a.settings.b",
                "services.<name>.settings.<key>\tstring or integer\t-\t-\tA value that the service file asks for.",
            ),
            (
                "doctor.secret_names",
                "doctor.secret_names\tlist of file patterns\ta file name with no `/`, where `*` stands for any text\t[\".envrc.local\", \".env.local\", \".env\"]\tThe names of files in a project that can hold a secret.",
            ),
        ] {
            assert_eq!(line(key).as_deref(), Some(expected));
        }
    }
}
