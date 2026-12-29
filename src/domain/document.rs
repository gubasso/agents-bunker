//! One TOML file with its place, and the line of each key in it.

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::de::DeserializeOwned;
use serde_json::Value;
use toml::de::{DeInteger, DeTable, DeValue};

use super::key::Key;
use super::problem::{Fault, Origin, Problem};
use super::schema::{DATE, FOREIGN, Schema};

/// A configuration or catalog file.
#[derive(Clone, Debug)]
pub struct Document {
    pub origin: Origin,
    pub text: String,
    content: Result<Content, Problem>,
}

/// What a file holds.
#[derive(Clone, Debug)]
struct Content {
    /// The form that the schema judges.
    value: Value,
    /// The line of each value by its path.
    lines: BTreeMap<Vec<String>, Line>,
}

#[derive(Clone, Copy, Debug)]
struct Line {
    /// The line of the key, or of the entry of a list.
    key: usize,
    /// The line where the value starts, for a table.
    table: Option<usize>,
}

/// Where a key stands in a document.
#[derive(Default)]
struct Place {
    /// The names of the key, without the number of an entry of a list.
    key: Key,
    /// The line of the deepest part of the path that exists.
    line: Option<usize>,
    /// The line where the innermost table of the path starts.
    table: Option<usize>,
}

impl Document {
    /// Takes the bytes of a file.
    pub fn new(origin: Origin, bytes: Vec<u8>) -> Result<Self, Problem> {
        match String::from_utf8(bytes) {
            Ok(text) => Ok(Self::of_text(origin, text)),
            Err(why) => {
                let end = why.utf8_error().valid_up_to();
                Err(Problem {
                    origin,
                    line: Some(LineEnds::of(why.as_bytes()).line(end)),
                    key: Key::default(),
                    fault: Fault::NoText,
                })
            }
        }
    }

    /// Takes the text of a file. A text that is no TOML still has its place.
    pub fn of_text(origin: Origin, text: String) -> Self {
        let ends = LineEnds::of(text.as_bytes());
        let content = match DeTable::parse(&text) {
            Ok(table) => {
                let mut lines = BTreeMap::new();
                let table = DeValue::Table(table.into_inner());
                let value = content(&table, &ends, &[], &mut lines);
                Ok(Content { value, lines })
            }
            Err(why) => Err(Problem {
                origin: origin.clone(),
                line: why.span().map(|span| ends.line(span.start)),
                key: Key::default(),
                // The parser puts no text of the file into its message. The
                // message of a later step can hold a value.
                fault: Fault::NoToml(why.message().to_owned()),
            }),
        };
        Self {
            origin,
            text,
            content,
        }
    }

    /// Takes the text that stands for a missing file. No file sets its keys, so
    /// none of them has a line.
    pub fn of_no_file(origin: Origin, text: String) -> Self {
        let mut document = Self::of_text(origin, text);
        if let Ok(content) = &mut document.content {
            content.lines.clear();
        }
        document
    }

    /// Reads the document as the type `T`, or returns each mistake in it.
    ///
    /// The schema judges first, because `serde` also takes a list for a table. A
    /// secret at a wrong place could then become the value of another key.
    pub fn read<T: DeserializeOwned + JsonSchema>(&self) -> Result<T, Vec<Problem>> {
        let content = self.content.as_ref().map_err(|why| vec![why.clone()])?;
        let mut problems: Vec<Problem> = Schema::of::<T>()
            .mistakes(&content.value)
            .into_iter()
            .map(|(path, fault)| self.problem(&path, fault))
            .collect();
        if problems.is_empty() {
            return toml::from_str(&self.text)
                .map_err(|_| vec![self.problem(NONE, Fault::Refused)]);
        }
        problems.sort_by_key(|problem| problem.line);
        Err(problems)
    }

    /// The text of a key at the top level.
    pub fn text_of(&self, key: &str) -> Option<&str> {
        self.content.as_ref().ok()?.value.get(key)?.as_str()
    }

    /// The line of a key, or nothing where the file does not set it.
    pub fn line<S: AsRef<str>>(&self, path: &[S]) -> Option<usize> {
        let path: Vec<String> = path.iter().map(|part| part.as_ref().to_owned()).collect();
        let line = self.content.as_ref().ok()?.lines.get(&path)?;
        Some(line.key)
    }

    /// The mistake of the value at `path`. A part of the path is a name or the
    /// number of an entry of a list.
    pub fn problem<S: AsRef<str>>(&self, path: &[S], fault: Fault) -> Problem {
        let place = self
            .content
            .as_ref()
            .map_or_else(|_| Place::default(), |content| content.place(path));
        Problem {
            origin: self.origin.clone(),
            line: if matches!(fault, Fault::Missing) {
                place.table
            } else {
                place.line
            },
            key: place.key,
            fault,
        }
    }
}

/// The path of the whole file.
const NONE: &[&str] = &[];

impl Content {
    fn place<S: AsRef<str>>(&self, path: &[S]) -> Place {
        let mut place = Place::default();
        let mut value = Some(&self.value);
        let mut open = Vec::new();
        for part in path {
            let part = part.as_ref();
            let inner = match value {
                Some(Value::Array(list)) => {
                    part.parse().ok().and_then(|index: usize| list.get(index))
                }
                other => {
                    place.key.0.push(part.to_owned());
                    other.and_then(|table| table.get(part))
                }
            };
            open.push(part.to_owned());
            if let Some(line) = self.lines.get(&open) {
                place.line = Some(line.key);
                place.table = line.table.or(place.table);
            }
            value = inner;
        }
        place
    }
}

/// The form of a value for the schema, with the line of each part of it.
fn content(
    value: &DeValue<'_>,
    ends: &LineEnds,
    path: &[String],
    lines: &mut BTreeMap<Vec<String>, Line>,
) -> Value {
    let mut inside = |name: String, key: usize, inner: &toml::Spanned<DeValue<'_>>| {
        let path = [path, &[name]].concat();
        let line = Line {
            key: ends.line(key),
            table: inner
                .get_ref()
                .is_table()
                .then(|| ends.line(inner.span().start)),
        };
        lines.insert(path.clone(), line);
        content(inner.get_ref(), ends, &path, lines)
    };
    match value {
        DeValue::String(text) => text.as_ref().into(),
        DeValue::Integer(number) => integer(number).map_or_else(|| FOREIGN.into(), Value::from),
        DeValue::Boolean(value) => (*value).into(),
        DeValue::Datetime(date) if date.date.is_some() && date.time.is_none() => DATE.into(),
        DeValue::Float(_) | DeValue::Datetime(_) => FOREIGN.into(),
        DeValue::Array(list) => list
            .iter()
            .enumerate()
            .map(|(index, inner)| inside(index.to_string(), inner.span().start, inner))
            .collect(),
        DeValue::Table(table) => table
            .iter()
            .map(|(name, inner)| {
                let text = name.get_ref().to_string();
                (text.clone(), inside(text, name.span().start, inner))
            })
            .collect::<serde_json::Map<_, _>>()
            .into(),
    }
}

fn integer(number: &DeInteger<'_>) -> Option<i64> {
    i64::from_str_radix(number.as_str(), number.radix()).ok()
}

/// The place of each line end of a text. One search in it gives the line of a
/// key, and no key reads the text from its start.
struct LineEnds(Vec<usize>);

impl LineEnds {
    fn of(bytes: &[u8]) -> Self {
        let places = bytes.iter().enumerate();
        Self(
            places
                .filter(|&(_, &byte)| byte == b'\n')
                .map(|(place, _)| place)
                .collect(),
        )
    }

    /// The number of the line that holds the byte `offset`.
    fn line(&self, offset: usize) -> usize {
        1 + self.0.partition_point(|&end| end < offset)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The line that `problem` gives for a path.
    fn line(text: &str, path: &[&str], fault: Fault) -> Option<usize> {
        let document = Document::of_text("a file".to_owned(), text.to_owned());
        document.problem(path, fault).line
    }

    #[test]
    fn each_key_has_the_line_where_it_stands() {
        let text =
            "a = 1\n\n[b.c]\nd = 1\ne.f = 2\ng = [\n  1,\n  2,\n]\n\n[[h]]\ni = 1\n[[h]]\ni = 2\n";
        for (path, expected) in [
            (&["a"][..], 1),
            (&["b"], 3),
            (&["b", "c"], 3),
            (&["b", "c", "d"], 4),
            (&["b", "c", "e", "f"], 5),
            (&["b", "c", "g"], 6),
            (&["b", "c", "g", "1"], 8),
            (&["h", "0"], 11),
            (&["h", "1", "i"], 14),
            (&["b", "c", "nope"], 3),
        ] {
            let found = line(text, path, Fault::NoStorage);
            assert_eq!(found, Some(expected), "{path:?}");
        }
    }

    #[test]
    fn a_missing_key_has_the_line_of_its_table() {
        let text = "a = 1\n[b]\nc = 1\n[b.d]\ne = 1\n\n[[h]]\ni = 1\n[[h]]\ni = 2\n";
        for (path, expected) in [
            (&["nope"][..], None),
            (&["b", "nope"], Some(2)),
            (&["b", "d", "nope"], Some(4)),
            (&["b", "nope", "nope"], Some(2)),
            (&["h", "1", "nope"], Some(9)),
        ] {
            assert_eq!(line(text, path, Fault::Missing), expected, "{path:?}");
        }
    }

    #[test]
    fn a_key_leaves_out_the_number_of_an_entry() {
        let text = "[[rules]]\n[[rules]]\n".to_owned();
        let document = Document::of_text("a file".to_owned(), text);
        let problem = document.problem(&["rules", "1", "reason"], Fault::Missing);
        assert_eq!(problem.key.to_string(), "rules.reason");
    }

    #[test]
    fn a_file_in_another_encoding_has_the_line_of_its_first_wrong_byte() {
        let problem = Document::new("a file".to_owned(), b"a = 1\nb = \"\xff\"\n".to_vec());
        assert_eq!(problem.err().and_then(|problem| problem.line), Some(2));
    }
}
