//! A value of TOML as an output shows it.

use toml::Value;

use super::key::{Key, quoted};

/// The value as TOML on one line.
pub fn line_of(value: &Value) -> String {
    match value {
        Value::String(text) => quoted(text),
        Value::Array(list) => {
            let list: Vec<String> = list.iter().map(line_of).collect();
            format!("[{}]", list.join(", "))
        }
        Value::Table(table) if table.is_empty() => "{}".to_owned(),
        Value::Table(table) => {
            let pairs = table.iter().map(|(name, value)| {
                let name = Key(vec![name.clone()]);
                format!("{name} = {}", line_of(value))
            });
            format!("{{ {} }}", pairs.collect::<Vec<_>>().join(", "))
        }
        other => other.to_string(),
    }
}

/// The value as JSON, with a date as a text.
pub fn json_of(value: &Value) -> serde_json::Value {
    match value {
        Value::String(text) => text.as_str().into(),
        Value::Integer(number) => (*number).into(),
        Value::Float(number) => (*number).into(),
        Value::Boolean(value) => (*value).into(),
        Value::Datetime(date) => date.to_string().into(),
        Value::Array(list) => list.iter().map(json_of).collect(),
        Value::Table(table) => table
            .iter()
            .map(|(name, value)| (name.clone(), json_of(value)))
            .collect::<serde_json::Map<_, _>>()
            .into(),
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn a_value_has_both_forms() {
        for (text, json) in [
            ("2026-01-31", "\"2026-01-31\""),
            ("[\"~/a\", 1, true]", "[\"~/a\",1,true]"),
            (
                "{ \"b c\" = {}, file = \"~/a\" }",
                "{\"file\":\"~/a\",\"b c\":{}}",
            ),
        ] {
            let table: toml::Table = toml::from_str(&format!("a = {text}")).expect("a value");
            assert_eq!(line_of(&table["a"]), text);
            let json: serde_json::Value = serde_json::from_str(json).expect("a value");
            assert_eq!(json_of(&table["a"]), json);
        }
    }

    proptest! {
        #[test]
        fn a_text_stays_on_one_line_and_reads_back(text in any::<String>()) {
            let line = line_of(&Value::String(text.clone()));
            prop_assert!(!line.contains(char::is_control), "{}", line);
            let table: toml::Table = toml::from_str(&format!("a = {line}")).expect("a value");
            prop_assert_eq!(table["a"].as_str(), Some(&*text));
        }
    }
}
