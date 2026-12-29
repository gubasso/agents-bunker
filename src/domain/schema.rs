//! The schema of a file, which comes from its Rust types. It lists each mistake
//! of a file, and each available setting.
//!
//! These fields are the project's own:
//!
//! - `x-accepted`: the accepted values, for a user.
//! - `x-quoted`: a message can show a wrong value.
//! - `x-tempts`: a wrong value can hold a secret, so a message names the forms of
//!   a secret source.
//! - `x-part`: the keys of the table are free, and this name stands for them.

use std::collections::BTreeSet;

use jsonschema::error::ValidationErrorKind;
use jsonschema::paths::LocationSegment;
use schemars::JsonSchema;
use schemars::generate::SchemaSettings;
use schemars::transform::{RecursiveTransform, Transform};
use serde_json::Value;

use super::key::printable;
use super::lines::Line;
use super::problem::{Fault, Quoted};
use super::text::{FORMS, Form as _, OfListLine};

/// The form of a date for the schema. A file never gives this number, because
/// each other fraction has the form below.
pub const DATE: f64 = 0.25;

/// The form of a value that no key accepts: a float, a time, and an integer that
/// is too large.
pub const FOREIGN: f64 = 0.5;

/// The two forms of a secret source.
pub const SECRET_FORMS: &str = "`{ file = \"<path>\" }` or `{ command = \"<command>\" }`";

/// The schema of one kind of file.
pub struct Schema(Value);

/// One place in a schema.
#[derive(Clone, Copy)]
pub struct Node<'a>(&'a Value);

impl Schema {
    pub fn of<T: JsonSchema>() -> Self {
        let mut settings = SchemaSettings::draft2020_12();
        settings.inline_subschemas = true;
        let mut schema = settings.into_generator().into_root_schema_for::<T>();
        RecursiveTransform(without_null).transform(&mut schema);
        Self(schema.to_value())
    }

    pub const fn root(&self) -> Node<'_> {
        Node(&self.0)
    }

    /// Each mistake of a file, with its path in the file.
    pub fn mistakes(&self, file: &Value) -> Vec<(Vec<String>, Fault)> {
        let mut options = jsonschema::options().should_validate_formats(true);
        for (name, accepts) in FORMS {
            options = options.with_format(name, accepts);
        }
        // A unit test builds each schema.
        let Ok(validator) = options.build(&self.0) else {
            return Vec::new();
        };
        let mut seen = BTreeSet::new();
        let mut found = Vec::new();
        for error in validator.iter_errors(file) {
            let path: Vec<String> = error.instance_path().iter().map(name_of).collect();
            // The last part of the path is the keyword that failed.
            let mut place: Vec<String> = error.schema_path().iter().map(name_of).collect();
            place.pop();
            let node = place.iter().try_fold(&self.0, |node, part| match node {
                Value::Array(list) => list.get(part.parse::<usize>().ok()?),
                _ => node.get(part),
            });
            let node = Node(node.unwrap_or(&Value::Null));
            let inside = |name: &str| [&path[..], &[name.to_owned()]].concat();
            let mistakes = match error.kind() {
                ValidationErrorKind::AdditionalProperties { unexpected } => unexpected
                    .iter()
                    .map(|name| {
                        let known = node.properties().map(|(name, _)| name);
                        (inside(name), Fault::unknown(name, known))
                    })
                    .collect(),
                ValidationErrorKind::Required { property } => {
                    vec![(
                        inside(property.as_str().unwrap_or_default()),
                        Fault::Missing,
                    )]
                }
                _ => vec![(path, node.wrong(error.instance()))],
            };
            for (path, fault) in mistakes {
                if seen.insert(path.clone()) {
                    found.push((path, fault));
                }
            }
        }
        found
    }
}

impl<'a> Node<'a> {
    fn text(self, key: &str) -> Option<&'a str> {
        self.0.get(key)?.as_str()
    }

    /// The fixed keys of a table.
    pub fn properties(self) -> impl Iterator<Item = (&'a str, Self)> {
        let table = self.0.get("properties").and_then(Value::as_object);
        table
            .into_iter()
            .flatten()
            .map(|(name, node)| (name.as_str(), Node(node)))
    }

    /// The name that stands for each free key of a table of settings, and what
    /// the table holds.
    pub fn free_part(self) -> Option<(&'a str, Self)> {
        let inner = self.0.get("additionalProperties")?;
        Some((self.text("x-part")?, Node(inner)))
    }

    /// A table with free keys, which are no settings of their own.
    pub fn is_open_table(self) -> bool {
        self.0
            .get("additionalProperties")
            .is_some_and(Value::is_object)
    }

    pub fn description(self) -> Option<&'a str> {
        self.text("description")
    }

    /// The default, or nothing where it is no fixed value.
    pub fn default(self) -> Option<&'a Value> {
        self.0.get("default").filter(|value| !value.is_null())
    }

    /// The name of the type.
    pub fn type_name(self) -> String {
        if let Some(name) = self.text("title") {
            return name.to_owned();
        }
        let of_many = |key: &str| {
            let inner = self.0.get(key).filter(|inner| inner.is_object());
            inner.map(|inner| format!(" of {}s", Node(inner).type_name()))
        };
        match self.text("type") {
            Some("array") => format!("list{}", of_many("items").unwrap_or_default()),
            Some("object") => {
                format!(
                    "table{}",
                    of_many("additionalProperties").unwrap_or_default()
                )
            }
            Some(name) => name.to_owned(),
            None => "value".to_owned(),
        }
    }

    /// The accepted values: a list, a text, or nothing for each value of the
    /// type.
    pub fn accepted(self) -> Option<Value> {
        let own = |key: &str| self.0.get(key).cloned();
        let of_type = || match self.text("type")? {
            "boolean" => Some(Value::from(vec![true, false])),
            "array" => Node(self.0.get("items")?).accepted(),
            _ => None,
        };
        own("x-accepted")
            .or_else(|| own("enum"))
            .or_else(|| Some(Value::Array(vec![own("const")?])))
            .or_else(of_type)
    }

    /// The mistake of a value that the schema refuses here.
    fn wrong(self, value: &Value) -> Fault {
        let line = value.as_str();
        let line = line.filter(|_| self.text("format") == Some(OfListLine::NAME));
        if let Some((line, Err(why))) = line.map(|line| (line, Line::read(line))) {
            let (line, why) = (Quoted::path_or_pattern(line), printable(&why));
            return Fault::BadLine { line, why };
        }
        let accepted = self.accepted().map(|accepted| match accepted {
            Value::Array(list) => list
                .iter()
                .map(|value| format!("`{}`", value.to_string().trim_matches('"')))
                .collect::<Vec<_>>()
                .join(" or "),
            text => text.as_str().unwrap_or_default().to_owned(),
        });
        let name = self.type_name();
        let article = if name.starts_with(['a', 'e', 'i', 'o']) {
            "an"
        } else {
            "a"
        };
        let expected = match accepted {
            // The text of a form names the type.
            Some(accepted)
                if self.0.get("format").is_some()
                    || accepted.starts_with(&format!("{article} {name} ")) =>
            {
                accepted
            }
            Some(accepted) if name != "boolean" => format!("{article} {name}, {accepted}"),
            _ => format!("{article} {name}"),
        };
        let is_set = |key| self.0.get(key) == Some(&Value::Bool(true));
        let expected = if is_set("x-tempts") {
            format!("{expected}, and a secret comes from {SECRET_FORMS}")
        } else {
            expected
        };
        Fault::Wrong {
            expected,
            value: value
                .as_str()
                .filter(|_| is_set("x-quoted"))
                .map(Quoted::path_or_pattern),
        }
    }
}

fn name_of(part: LocationSegment<'_>) -> String {
    match part {
        LocationSegment::Property(name) => name.into_owned(),
        LocationSegment::Index(index) => index.to_string(),
    }
}

/// Takes the null of an optional key away, because TOML has none.
fn without_null(schema: &mut schemars::Schema) {
    let Some(table) = schema.as_object_mut() else {
        return;
    };
    let null = |value: &Value| value == "null" || value["type"] == "null";
    if let Some(Value::Array(types)) = table.get_mut("type") {
        types.retain(|name| !null(name));
        if let [name] = &types[..] {
            let name = name.clone();
            table.insert("type".to_owned(), name);
        }
    }
    if let Some(Value::Array(forms)) = table.get_mut("anyOf") {
        forms.retain(|form| !null(form));
        if let [Value::Object(form)] = &forms[..] {
            let form = form.clone();
            table.remove("anyOf");
            for (key, value) in form {
                table.entry(key).or_insert(value);
            }
        }
    }
    if let Some(Value::Array(values)) = table.get_mut("enum") {
        values.retain(|value| !value.is_null());
    }
}
