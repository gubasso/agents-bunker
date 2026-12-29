//! The key of a setting, such as `services.github.port`.

use std::fmt::{self, Write as _};

/// The parts of a key, each with no quotes.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Key(pub Vec<String>);

impl Key {
    /// Reads a key as a user types it. A part with a dot stands in quotes.
    /// `None` means that the text is no key.
    pub fn parse(text: &str) -> Option<Self> {
        let mut parts = Vec::new();
        let mut rest = text;
        loop {
            let (part, after) = match rest.chars().next()? {
                '"' => basic(rest)?,
                '\'' => {
                    let (part, after) = rest[1..].split_once('\'')?;
                    (part.to_owned(), after)
                }
                _ => {
                    let end = rest.find('.').unwrap_or(rest.len());
                    if end == 0 {
                        return None;
                    }
                    (rest[..end].to_owned(), &rest[end..])
                }
            };
            parts.push(part);
            if after.is_empty() {
                break;
            }
            rest = after.strip_prefix('.')?;
        }
        Some(Self(parts))
    }
}

/// Splits a part in double quotes from the text after it. The escapes are the
/// ones that JSON and TOML share.
fn basic(text: &str) -> Option<(String, &str)> {
    let mut escaped = false;
    let end = text.char_indices().skip(1).find_map(|(index, letter)| {
        let ends = letter == '"' && !escaped;
        escaped = letter == '\\' && !escaped;
        ends.then_some(index + 1)
    })?;
    let part = serde_json::from_str(&text[..end]).ok()?;
    Some((part, &text[end..]))
}

/// A text in double quotes, on one line, and with no control character.
pub fn quoted(text: &str) -> String {
    printable(&serde_json::Value::from(text).to_string())
}

/// A text on one line and with no control character. A terminal then never acts
/// on a text of a file.
pub fn printable(text: &str) -> String {
    text.chars().fold(String::new(), |mut printed, letter| {
        if letter.is_control() {
            // A write to a string never fails.
            let _ = write!(printed, "\\u{:04x}", u32::from(letter));
        } else {
            printed.push(letter);
        }
        printed
    })
}

impl fmt::Display for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (index, part) in self.0.iter().enumerate() {
            if index > 0 {
                f.write_str(".")?;
            }
            let bare = |letter: char| letter.is_ascii_alphanumeric() || "-_".contains(letter);
            if !part.is_empty() && part.chars().all(bare) {
                f.write_str(part)?;
            } else {
                f.write_str(&quoted(part))?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn key(parts: &[&str]) -> Key {
        Key(parts.iter().map(|&part| part.to_owned()).collect())
    }

    #[test]
    fn reads_each_form_of_a_part() {
        for (text, parts) in [
            ("jail.env", &["jail", "env"][..]),
            ("a.\"acme/foo.x\".b", &["a", "acme/foo.x", "b"]),
            ("a.'~/x.y'", &["a", "~/x.y"]),
            ("a.\"x\\\"y\"", &["a", "x\"y"]),
            ("services.<name>.port", &["services", "<name>", "port"]),
        ] {
            assert_eq!(Key::parse(text), Some(key(parts)), "{text}");
        }
    }

    #[test]
    fn refuses_a_text_that_is_no_key() {
        for text in ["", "a.", ".a", "a..b", "\"a", "'a", "\"a\"b", "a.\"b\"c"] {
            assert_eq!(Key::parse(text), None, "{text}");
        }
    }

    proptest! {
        #[test]
        fn a_printed_key_reads_back(parts in prop::collection::vec(any::<String>(), 1..4)) {
            let key = Key(parts);
            prop_assert_eq!(Key::parse(&key.to_string()), Some(key));
        }

        #[test]
        fn a_printed_key_has_no_control_character(parts in prop::collection::vec(any::<String>(), 1..4)) {
            let text = Key(parts).to_string();
            prop_assert!(!text.chars().any(char::is_control), "{}", text);
        }
    }
}
