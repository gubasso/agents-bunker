//! The output of each command: text for a person, and JSON for a program. No
//! other part prints.

use std::io::{self, Write as _};

use serde::Serialize;

use crate::domain::key::printable;
use crate::error::AppError;

/// One JSON object of a command, with the version of its form.
#[derive(Serialize)]
struct Versioned<T> {
    schema_version: u8,
    #[serde(flatten)]
    body: T,
}

/// Prints a text on stdout.
pub fn text(text: &str) -> Result<(), AppError> {
    write(io::stdout().lock(), text)
}

/// Writes a text. A closed pipe is no error, because its reader has what it
/// wants, so the command keeps its exit code.
fn write(mut stream: impl io::Write, text: &str) -> Result<(), AppError> {
    match stream
        .write_all(text.as_bytes())
        .and_then(|()| stream.flush())
    {
        Err(why) if why.kind() != io::ErrorKind::BrokenPipe => Err(why.into()),
        _ => Ok(()),
    }
}

/// Prints one JSON object on stdout.
pub fn json(body: impl Serialize) -> Result<(), AppError> {
    text(&object(body)?)
}

/// Prints an error on stderr.
pub fn error(error: &AppError, as_json: bool) {
    #[derive(Serialize)]
    struct Body<'a> {
        error: Fields<'a>,
    }
    #[derive(Serialize)]
    struct Fields<'a> {
        kind: &'a str,
        message: String,
        remediation: &'a str,
    }

    let plain = || format!("error: {error}\nnext: {}\n", error.next());
    let printed = if as_json {
        let body = Body {
            error: Fields {
                kind: error.kind(),
                message: error.to_string(),
                remediation: error.next(),
            },
        };
        object(body).unwrap_or_else(|_| plain())
    } else {
        plain()
    };
    complain(&printed);
}

/// Tells the user a fact about a session that starts.
pub fn note(text: &str) {
    complain(&format!("note: {text}\n"));
}

/// Prints a text on stderr. No other stream can take the error of this one.
pub fn complain(text: &str) {
    let _ = io::stderr().write_all(text.as_bytes());
}

fn object(body: impl Serialize) -> Result<String, AppError> {
    let object = Versioned {
        schema_version: 1,
        body,
    };
    let text = serde_json::to_string(&object).map_err(io::Error::from)?;
    // JSON allows DEL and U+0080 to U+009F as they are.
    // SATISFIES program:no-name-controls-the-terminal
    Ok(printable(&text) + "\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::Exit;

    /// VERIFIES program:exit-codes-are-fixed
    #[test]
    fn a_closed_pipe_is_no_error() {
        let (reader, writer) = io::pipe().expect("a pipe");
        drop(reader);
        assert!(write(writer, "a").is_ok());

        let full = std::fs::OpenOptions::new().write(true).open("/dev/full");
        let error = write(full.expect("a device"), "a").expect_err("a full disk");
        assert_eq!(
            (error.kind(), error.exit()),
            ("output-failed", Exit::Output)
        );
        assert_eq!(error.exit().code(), 74);
    }
}
