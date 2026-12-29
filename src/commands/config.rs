//! The commands `config`.

use serde::Serialize;

use crate::cli::OptionsArgs;
use crate::config::options::{Setting, settings};
use crate::context::Context;
use crate::domain::key::Key;
use crate::error::{AppError, Exit};
use crate::output;
use crate::services::load::load;

pub fn options(arguments: &OptionsArgs) -> Result<Exit, AppError> {
    #[derive(Serialize)]
    struct Body {
        options: Vec<Setting>,
    }

    let prefix = arguments
        .prefix
        .as_deref()
        .map_or_else(|| Some(Key::default()), Key::parse);
    let options = prefix.map_or_else(Vec::new, |prefix| settings(&prefix));
    if options.is_empty() {
        return Err(AppError::Usage {
            message: "no setting has this key".to_owned(),
            next: "agents-bunker config options".to_owned(),
        });
    }
    if arguments.json {
        output::json(Body { options })?;
    } else {
        let lines = options.iter().map(|setting| setting.line() + "\n");
        output::text(&lines.collect::<String>())?;
    }
    Ok(Exit::Done)
}

/// Prints the configuration as it is, because the first format is the current
/// one.
pub fn migrate(context: &Context<'_>) -> Result<Exit, AppError> {
    let loaded = load(context).map_err(AppError::InvalidConfig)?;
    output::text(&loaded.document.text)?;
    Ok(Exit::Done)
}
