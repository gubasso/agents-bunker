//! The commands `config`.

use serde::Serialize;

use crate::cli::{ConfigGetArgs, ConfigListArgs, OptionsArgs, ProjectArgs};
use crate::config::options::{Setting, settings};
use crate::config::values::{Entry, Place, SESSION, Scope, Values};
use crate::context::Context;
use crate::domain::key::{Key, printable};
use crate::domain::level::Level;
use crate::domain::value::{json_of, line_of};
use crate::error::{AppError, Exit};
use crate::output;
use crate::services::load::load;
use crate::services::project::Project;

pub fn list(context: &Context<'_>, arguments: &ConfigListArgs) -> Result<Exit, AppError> {
    let (scope, mut values) = values(context, &arguments.project)?;
    if let Some(prefix) = &arguments.prefix {
        let key = Key::parse(prefix).ok_or_else(|| no_key(prefix))?;
        values.settings.retain(|entry| entry.is_under(&key));
        values.variables.retain(|entry| entry.is_under(&key));
        let is_known = !settings(&key).is_empty()
            || !values.variables.is_empty()
            || SESSION.map(str::to_owned).starts_with(&key.0);
        if !is_known {
            return Err(no_key(prefix));
        }
    }
    print(&scope, &values, false, arguments.json)
}

pub fn get(context: &Context<'_>, arguments: &ConfigGetArgs) -> Result<Exit, AppError> {
    let (scope, mut values) = values(context, &arguments.project)?;
    let unknown = || no_key(&arguments.key);
    let key = Key::parse(&arguments.key).ok_or_else(unknown)?;
    values.settings.retain(|entry| entry.is_of(&key));
    values.variables.retain(|entry| entry.is_of(&key));
    if values.settings.is_empty() && values.variables.is_empty() {
        return Err(unknown());
    }
    print(&scope, &values, arguments.all_levels, arguments.json)
}

fn no_key(key: &str) -> AppError {
    AppError::Usage {
        message: format!("no setting has the key {} here", printable(key)),
        next: "agents-bunker config options".to_owned(),
    }
}

/// The values in use for the project that the caller names.
fn values(context: &Context<'_>, project: &ProjectArgs) -> Result<(Scope, Values), AppError> {
    let project = Project::find(context, project.project.as_deref(), project.general)?;
    let loaded = load(context).map_err(AppError::InvalidConfig)?;
    let scope = project.scope(context, &loaded.config, &loaded.used);
    let values = loaded.values(&scope);
    Ok((scope, values))
}

fn print(
    scope: &Scope,
    values: &Values,
    each_level: bool,
    as_json: bool,
) -> Result<Exit, AppError> {
    if as_json {
        output::json(Body::new(scope, values, each_level))?;
    } else {
        output::text(&plain(values, each_level))?;
    }
    Ok(Exit::Done)
}

/// The lines of the values, with a tab between the three fields of each one.
pub fn plain(values: &Values, each_level: bool) -> String {
    let settings = values.settings.iter().map(|entry| (entry, None));
    let variables = values
        .variables
        .iter()
        .map(|entry| (entry, Some("session")));
    let lines = settings.chain(variables).flat_map(|(entry, level)| {
        shown(entry, each_level).into_iter().map(move |place| {
            let level = level.unwrap_or_else(|| level_of(place).name());
            let origin = place.and_then(Place::text);
            let value = place.map(|place| line_of(&place.value));
            format!(
                "{level}\t{}\t{}={}\n",
                origin.as_deref().unwrap_or("-"),
                entry.key,
                value.as_deref().unwrap_or("<unset>")
            )
        })
    });
    lines.collect()
}

fn level_of(place: Option<&Place>) -> Level {
    place.map_or(Level::Default, |place| place.level)
}

/// The place in use or each place, and nothing for a key with no value.
fn shown(entry: &Entry, each_level: bool) -> Vec<Option<&Place>> {
    if each_level && !entry.places.is_empty() {
        entry.places.iter().map(Some).collect()
    } else {
        vec![entry.places.first()]
    }
}

/// The JSON object of the values.
#[derive(Serialize)]
pub struct Body<'a> {
    context: ScopeRow<'a>,
    settings: Vec<SettingRow<'a>>,
    session_env: Vec<ValueRow<'a>>,
}

#[derive(Serialize)]
struct ScopeRow<'a> {
    project: Option<&'a str>,
    repository: Option<&'a str>,
    service: Option<&'a str>,
}

#[derive(Serialize)]
struct SettingRow<'a> {
    #[serde(flatten)]
    value: ValueRow<'a>,
    /// The configuration holds no secret.
    secret: bool,
    level: Level,
}

#[derive(Serialize)]
struct ValueRow<'a> {
    key: String,
    value: Option<serde_json::Value>,
    origin: Option<&'a str>,
    line: Option<usize>,
}

impl<'a> ValueRow<'a> {
    fn new(entry: &Entry, place: Option<&'a Place>) -> Self {
        Self {
            key: entry.key.to_string(),
            value: place.map(|place| json_of(&place.value)),
            origin: place.and_then(|place| place.origin.as_deref()),
            line: place.and_then(|place| place.line),
        }
    }
}

impl<'a> Body<'a> {
    pub fn new(scope: &'a Scope, values: &'a Values, each_level: bool) -> Self {
        let settings = values.settings.iter().flat_map(|entry| {
            let places = shown(entry, each_level).into_iter();
            places.map(|place| SettingRow {
                value: ValueRow::new(entry, place),
                secret: false,
                level: level_of(place),
            })
        });
        let session_env = values.variables.iter().flat_map(|entry| {
            let places = shown(entry, each_level).into_iter();
            places.map(|place| ValueRow::new(entry, place))
        });
        let [project, repository, service] = scope.facts();
        Self {
            context: ScopeRow {
                project,
                repository,
                service,
            },
            settings: settings.collect(),
            session_env: session_env.collect(),
        }
    }
}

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
        return Err(no_key(arguments.prefix.as_deref().unwrap_or_default()));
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

/// Both outputs of the values with each level.
#[cfg(test)]
pub fn plain_and_json(scope: &Scope, values: &Values) -> [String; 2] {
    let json = serde_json::to_string(&Body::new(scope, values, true));
    [plain(values, true), json.unwrap_or_default()]
}
