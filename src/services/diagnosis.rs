//! The checks of the diagnosis.

use std::path::{Path, PathBuf};

use serde::Serialize;

use super::folders::{covers, login_file};
use super::lists::{Places, is_project, place, projects_of};
use super::load::load;
use super::project::{Project, tables_with_no_effect};
use super::session::{joined, shown};
use crate::catalog::check::InUse;
use crate::catalog::entries::Kind;
use crate::config::types::{Config, Jail};
use crate::config::values::{Entry, Place, Scope, Values};
use crate::context::Context;
use crate::domain::key::{Key, printable};
use crate::domain::layout::Node;
use crate::domain::lines::{Line, List, Rules};
use crate::domain::problem::{Fault, Mistakes, Problem};
use crate::error::AppError;
use crate::gateway;

/// The result of a check, from the best to the worst.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Pass,
    Warn,
    Fail,
}

/// What a check that does not pass means.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Weight {
    /// Something does not work, or is not protected.
    Hard,
    /// A warning.
    Soft,
    /// A fact, which always passes.
    Note,
}

/// The result of one check.
#[derive(Debug, Serialize)]
pub struct Check {
    pub id: &'static str,
    pub category: &'static str,
    #[serde(rename = "kind")]
    pub weight: Weight,
    pub status: Status,
    pub message: String,
    #[serde(rename = "remediation")]
    pub next: Option<String>,
}

/// The results of the checks of one category.
#[derive(Debug)]
pub struct Report {
    /// The command runs in the jail.
    pub in_jail: bool,
    pub checks: Vec<Check>,
    /// Each check that did not run, because the configuration holds an error.
    pub skipped: Vec<&'static str>,
    /// What only the category `config` shows.
    pub config: Option<ConfigReport>,
}

#[derive(Debug)]
pub struct ConfigReport {
    pub scope: Scope,
    /// The values in use, or none while the configuration holds an error.
    pub values: Values,
    pub problems: Vec<Problem>,
    /// The configuration file.
    pub file: PathBuf,
    /// No check of the configuration was left out.
    pub is_complete: bool,
}

impl Report {
    /// The worst result of a check.
    pub fn status(&self) -> Status {
        let results = self.checks.iter().map(|check| check.status);
        results.max().unwrap_or(Status::Pass)
    }
}

const CATEGORY: &str = "config";
const LOGIN_VISIBLE: &str = "login-visible";
const WRITE_PATTERNS: &str = "write-patterns";
const PERMISSIONS_OPENED: &str = "permissions-opened";
const SHIPPED_FILE_CHANGED: &str = "shipped-file-changed";
/// Runs on the host only.
const PROJECT_TABLES: &str = "project-tables";
/// Runs on the host only.
const GATEWAY_RUNNING: &str = "gateway-running";

/// Checks the configuration and the files of the catalog.
/// SATISFIES doctor:config-shows-the-context
/// SATISFIES doctor:config-check-survives-a-broken-file
pub fn config(context: &Context<'_>, project: &Project) -> Result<Report, AppError> {
    let mut loaded = load(context);
    for name in context.wrong_folders() {
        let mut mistakes = loaded.err().unwrap_or(Mistakes {
            problems: Vec::new(),
            is_complete: true,
        });
        mistakes.problems.push(Problem {
            origin: String::new(),
            line: None,
            key: Key(vec![name.to_owned()]),
            fault: Fault::Relative,
        });
        loaded = Err(mistakes);
    }
    let mut report = match loaded {
        Ok(loaded) => {
            let scope = project.scope(context, &loaded.config, &loaded.used)?;
            let values = loaded.values(&scope);
            Report {
                in_jail: context.is_in_jail(),
                checks: vec![
                    config_valid(&[], CATEGORY),
                    permissions_opened(&values),
                    shipped_file_changed(&loaded.catalog.changed()),
                    project_tables(&tables_with_no_effect(context, &loaded.config)),
                ],
                skipped: Vec::new(),
                config: Some(ConfigReport {
                    scope,
                    values,
                    problems: Vec::new(),
                    file: context.file.clone(),
                    is_complete: true,
                }),
            }
        }
        Err(mistakes) => Report {
            in_jail: context.is_in_jail(),
            checks: vec![config_valid(&mistakes.problems, CATEGORY)],
            skipped: vec![PERMISSIONS_OPENED, SHIPPED_FILE_CHANGED, PROJECT_TABLES],
            config: Some(ConfigReport {
                // No service is known, so only the project itself has a name.
                scope: project.scope(context, &Config::default(), &InUse::default())?,
                values: Values::default(),
                problems: mistakes.problems,
                file: context.file.clone(),
                is_complete: mistakes.is_complete,
            }),
        },
    };
    if report.in_jail {
        report.checks.retain(|check| check.id != PROJECT_TABLES);
        report.skipped.retain(|id| *id != PROJECT_TABLES);
    }
    Ok(report)
}

/// Checks the lists of the jail, on the host only.
/// SATISFIES doctor:category-runs-alone
pub fn jail(context: &Context<'_>) -> Result<Report, AppError> {
    let in_jail = context.is_in_jail();
    let (mut checks, mut skipped) = (Vec::new(), Vec::new());
    match load(context) {
        Err(mistakes) => {
            checks.push(config_valid(&mistakes.problems, "jail"));
            skipped.extend((!in_jail).then_some(WRITE_PATTERNS));
        }
        Ok(loaded) if !in_jail => checks.push(write_patterns(context, &loaded.config.jail)?),
        Ok(_) => {}
    }
    Ok(Report {
        in_jail,
        checks,
        skipped,
        config: None,
    })
}

/// Counts the paths of each line that has a wildcard, closes a path, or opens one in the
/// projects.
/// SATISFIES doctor:write-patterns-are-counted
fn write_patterns(context: &Context<'_>, jail: &Jail) -> Result<Check, AppError> {
    let node = |path: &Path| context.files.node(path);
    let list_of = |folder: &Path| Ok(joined(folder, context.files.entries(folder)?));
    let projects = projects_of(context, jail)?;
    let (lists, mut places) = ([(None, &*jail.show, &*jail.write)], Places::default());
    places.add(context, &lists, Vec::new(), &projects, &node, &list_of)?;

    let (mut counts, mut empty) = (Vec::new(), Vec::new());
    let show = jail.show.iter().map(|text| (List::Show, text.as_str()));
    let write = jail.write.iter().map(|text| (List::Write, text.as_str()));
    for (list, text) in show.chain(write) {
        // The form of the text is right already.
        let Ok(line) = Line::read(text) else { continue };
        if line.opens && line.rest.is_none() {
            let path = place(context, &line.fixed)?;
            if !path.is_some_and(|it| is_project(&it, &projects, &node)) {
                continue;
            }
        }
        let rules = places.files.iter();
        let found = rules.flat_map(|rules| rules.decided_by(list, text));
        let count = found.filter(|it| node(it) != Node::Missing).count();
        let folders = places.files.iter().flat_map(Rules::acting);
        let folders = folders.filter(|it| line.fixed.is_empty() && node(it) == Node::Folder);
        let folders: Vec<String> = folders.map(|it| shown(it)).collect();
        let place = if folders.is_empty() { "" } else { " in " };
        let text = printable(text);
        counts.push(format!("{text} ({count}{place}{})", folders.join(", ")));
        empty.extend((count == 0).then_some(text));
    }
    let next = "correct each line that matches nothing, or take it out of its list";
    let all = format!("the number of paths of each line: {}", counts.join(", "));
    let bad = format!("{all}. These lines match nothing");
    let mut check = soft(WRITE_PATTERNS, [&all, &bad], &empty, next.to_owned());
    check.category = "jail";
    if counts.is_empty() {
        "no line needs a number".clone_into(&mut check.message);
    }
    Ok(check)
}

/// Checks on the host that the gateway runs, where at least one service needs it.
/// SATISFIES doctor:category-runs-alone
/// SATISFIES doctor:only-enabled-parts-are-checked
pub fn network(context: &Context<'_>) -> Report {
    let in_jail = context.is_in_jail();
    let (check, is_skipped) = match load(context) {
        Err(mistakes) => (Some(config_valid(&mistakes.problems, "network")), !in_jail),
        Ok(loaded) => {
            let is_needed = !in_jail && !loaded.config.services.is_empty();
            (is_needed.then(|| gateway_running(context)), false)
        }
    };
    Report {
        in_jail,
        checks: check.into_iter().collect(),
        skipped: is_skipped.then_some(GATEWAY_RUNNING).into_iter().collect(),
        config: None,
    }
}

/// SATISFIES doctor:check-names-its-next-step
fn gateway_running(context: &Context<'_>) -> Check {
    let (status, message, next) = if gateway::is_running(context) {
        (Status::Pass, "the gateway runs", None)
    } else {
        let next = "run `agents-bunker gateway run` in a terminal of the host";
        let message = "the gateway does not run, so no service answers";
        (Status::Fail, message, Some(next.to_owned()))
    };
    Check {
        id: GATEWAY_RUNNING,
        category: "network",
        weight: Weight::Hard,
        status,
        message: message.to_owned(),
        next,
    }
}

/// Checks the agents: the listed ones, and each one whose command is on the host.
/// SATISFIES doctor:category-runs-alone
pub fn agents(context: &Context<'_>) -> Report {
    let loaded = load(context).and_then(|mut loaded| {
        let mut names = loaded.agents_on_the_host(context);
        names.retain(|name| !loaded.config.agents.contains(name));
        for name in &names {
            loaded.used.add_agent(&loaded.catalog, name)?;
        }
        names.extend(loaded.config.agents.iter().cloned());
        Ok((loaded, names))
    });
    let (check, skipped) = match &loaded {
        Ok((loaded, names)) => (login_visible(context, &loaded.used, names), Vec::new()),
        Err(mistakes) => {
            let check = config_valid(&mistakes.problems, "agents");
            (Some(check), vec![LOGIN_VISIBLE])
        }
    };
    Report {
        in_jail: context.is_in_jail(),
        checks: check.into_iter().collect(),
        skipped,
        config: None,
    }
}

/// Names each login file that a session can read, with its reason.
/// SATISFIES agents:needed-login-is-an-accepted-risk
fn login_visible(context: &Context<'_>, used: &InUse, agents: &[String]) -> Option<Check> {
    let visible = agents.iter().filter_map(|name| {
        let agent = used.agent(name);
        let files = agent.login_files().filter(|it| covers(context, &agent, it));
        // A variable that is not set names no file.
        let files = files.filter_map(|it| login_file(context, &agent, it.as_str()));
        let files: Vec<String> = files.map(|file| shown(&file)).collect();
        let (name, reason) = (printable(name), printable(agent.visible_reason()?));
        (!files.is_empty()).then(|| format!("agents/{name} shows {} ({reason})", files.join(", ")))
    });
    let visible: Vec<String> = visible.collect();
    (!agents.is_empty()).then(|| Check {
        id: LOGIN_VISIBLE,
        category: "agents",
        weight: Weight::Note,
        status: Status::Pass,
        message: if visible.is_empty() {
            "no session can read a login file".to_owned()
        } else {
            format!(
                "a session can read these login files: {}",
                visible.join("; ")
            )
        },
        next: None,
    })
}

/// Checks the configuration for a category. Only the category `config` has its own
/// list of the errors, so the message of another one names them.
/// SATISFIES catalog:broken-entry-is-named
fn config_valid(problems: &[Problem], category: &str) -> Check {
    let (status, message, next) = match problems.len() {
        0 => (Status::Pass, "the configuration is valid".to_owned(), None),
        count => (
            Status::Fail,
            if category == CATEGORY {
                format!("the configuration is not valid, errors: {count}")
            } else {
                AppError::InvalidConfig(problems.to_vec()).to_string()
            },
            Some(format!(
                "correct each error, and run `agents-bunker doctor {category}` again"
            )),
        ),
    };
    Check {
        id: "config-valid",
        category: CATEGORY,
        weight: Weight::Hard,
        status,
        message,
        next,
    }
}

/// Names each permission that is more open than its default.
fn permissions_opened(values: &Values) -> Check {
    let opened = values.settings.iter().filter(|entry| entry.is_opened());
    let names: Vec<String> = opened.map(name_and_place).collect();
    let message = if names.is_empty() {
        "no permission is more open than its default".to_owned()
    } else {
        format!("more open than the default: {}", names.join(", "))
    };
    Check {
        id: PERMISSIONS_OPENED,
        category: CATEGORY,
        weight: Weight::Note,
        status: Status::Pass,
        message,
        next: None,
    }
}

fn name_and_place(entry: &Entry) -> String {
    let place = entry.places.first().and_then(Place::text);
    let place = place.map(|place| format!(" ({place})"));
    format!("{}{}", entry.key, place.unwrap_or_default())
}

fn shipped_file_changed(changed: &[(Kind, &str)]) -> Check {
    let names: Vec<String> = changed
        .iter()
        .map(|(kind, name)| format!("{}/{}", kind.name(), printable(name)))
        .collect();
    let first = names.first().map_or("", String::as_str);
    let next = format!(
        "compare your copy with `agents-bunker catalog view {first} --shipped`, and then take its `shipped_checksum`"
    );
    let texts = [
        "each copy comes from the current shipped file",
        "the shipped file changed since the copy",
    ];
    soft(SHIPPED_FILE_CHANGED, texts, &names, next)
}

/// Names each project table that does not count because of a link in its name.
/// SATISFIES jail:links-stay-links
fn project_tables(names: &[String]) -> Check {
    let texts = [
        "each table can have an effect",
        "some tables have no effect",
    ];
    let next = "join the tables that name the same folder into one. In place of a name with a link, write the real path of the project, for example the output of `realpath .` in its main checkout, and make sure that it is the right project";
    soft(PROJECT_TABLES, texts, names, next.to_owned())
}

/// A check that warns where it found something. The texts are the one of a pass
/// and the one before the names.
fn soft(id: &'static str, [good, bad]: [&str; 2], names: &[String], next: String) -> Check {
    let is_good = names.is_empty();
    Check {
        id,
        category: CATEGORY,
        weight: Weight::Soft,
        status: if is_good { Status::Pass } else { Status::Warn },
        message: if is_good {
            good.to_owned()
        } else {
            format!("{bad}: {}", names.join(", "))
        },
        next: (!is_good).then_some(next),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::files::HostFiles;
    use crate::adapters::files::fake::FakeFiles;
    use crate::adapters::git::fake::FakeGit;

    /// VERIFIES doctor:category-runs-alone
    /// VERIFIES doctor:only-enabled-parts-are-checked
    #[test]
    fn only_the_host_checks_the_gateway() {
        for (config, in_jail, checks, skipped) in [
            (
                "services.firecrawl = {}",
                false,
                &[GATEWAY_RUNNING][..],
                &[][..],
            ),
            ("services.firecrawl = {}", true, &[], &[]),
            ("", false, &[], &[]),
            ("wrong = 1", false, &["config-valid"], &[GATEWAY_RUNNING]),
            ("wrong = 1", true, &["config-valid"], &[]),
        ] {
            let config = format!("version = 1\n{config}\n");
            let files = FakeFiles::default().with("/h/.config/agents-bunker/config.toml", config);
            let mark = format!("{}/file", crate::domain::layout::MARK);
            let files = if in_jail {
                files.with(&mark, "")
            } else {
                files
            };
            let git = FakeGit::default();
            let variable = |name: &str| match name {
                "HOME" => Some("/h".into()),
                crate::context::JAIL => in_jail.then(|| "1".into()),
                _ => None,
            };
            let context = Context::new(&files, &git, &variable).expect("a context");
            let report = network(&context);
            let ids: Vec<_> = report.checks.iter().map(|check| check.id).collect();
            assert_eq!((&*ids, &*report.skipped), (checks, skipped), "{in_jail}");
        }
    }

    /// VERIFIES doctor:write-patterns-are-counted
    /// VERIFIES doctor:category-runs-alone
    #[test]
    fn each_line_has_the_number_of_its_paths() {
        const NONE: &str = "no line needs a number";
        const ALL: &str = "the number of paths of each line: ";
        for (jail, expected, empty) in [
            ("write = [\"~/w/\"]", NONE.to_owned(), None),
            // The last line comes after the ones that open its folders, so nothing takes
            // its paths back. No folder inside another one is named.
            (
                "show = [\"~/w/\", \"*.key\"]\nwrite = [\"~/w/deep/\", \"~/Projects/foo/\", \"!*.key\"]",
                format!(
                    "{ALL}*.key (2 in /h/Projects, /h/w), ~/Projects/foo/ (1), !*.key (2 in /h/Projects, /h/w)"
                ),
                None,
            ),
            // A folder above the projects has no number, and the projects folder has one.
            (
                "write = [\"~/\", \"~/Projects/\"]",
                format!("{ALL}~/Projects/ (1)"),
                None,
            ),
            // A line that starts above the projects has no effect in them.
            (
                "write = [\"~/**/*.ws/\", \"~/*/a.ws/\"]",
                format!("{ALL}~/**/*.ws/ (1), ~/*/a.ws/ (0)"),
                Some("~/*/a.ws/"),
            ),
            // A variable that is not set names no path.
            (
                "write = [\"!$NOT_SET/a\", \"$NOT_SET/b/\", \"~/Projects/none/\"]",
                format!("{ALL}!$NOT_SET/a (0), ~/Projects/none/ (0)"),
                Some("!$NOT_SET/a, ~/Projects/none/"),
            ),
        ] {
            let config = format!("version = 1\n[jail]\n{jail}\n");
            let files = FakeFiles::default()
                .with("/h/.config/agents-bunker/config.toml", config)
                .with("/h/w/deep/a.key", "")
                .with("/h/w/b.ws/file", "")
                .with("/h/Projects/a.ws/file", "")
                .with("/h/Projects/foo/b.key", "");
            let git = FakeGit::default();
            let variable = |name: &str| (name == "HOME").then(|| "/h".into());
            let context = Context::new(&files, &git, &variable).expect("a context");
            let report = super::jail(&context).expect("a report");
            let [check] = &report.checks[..] else {
                panic!("{:?}", report.checks);
            };
            assert!(check.message.starts_with(&expected), "{}", check.message);
            let is_empty = empty.is_none_or(|it| check.message.ends_with(it));
            assert!(is_empty, "{}", check.message);
            assert_eq!(check.status == Status::Warn, empty.is_some(), "{jail}");
        }
    }

    /// VERIFIES doctor:config-shows-the-context
    #[test]
    fn the_check_names_each_opened_permission_with_its_place() {
        let github = "version = 1\n[services.github]\nallow.push = true\nallow.merge = true\n[services.github.projects.\"acme/foo\"]\nallow.tags = true\n";
        let place = "/home/user/.config/agents-bunker/config.toml";
        for (config, name, expected, skipped) in [
            (
                "version = 1\n",
                None,
                Some("no permission is more open than its default".to_owned()),
                0,
            ),
            (
                github,
                None,
                Some(format!(
                    "more open than the default: services.github.allow.push ({place}:3)"
                )),
                0,
            ),
            (
                github,
                Some("acme/foo"),
                Some(format!(
                    "more open than the default: services.github.allow.push ({place}:3), services.github.allow.tags ({place}:6)"
                )),
                0,
            ),
            // While the configuration holds an error, no value is in use.
            ("version = 1\nnope = 1\n", None, None, 3),
        ] {
            let (files, git) = (FakeFiles::default().with(place, config), FakeGit::default());
            let variable = |name: &str| (name == "HOME").then(|| "/home/user".into());
            let context = Context::new(&files, &git, &variable).expect("a context");
            let project = Project::find(&context, name, name.is_none()).expect("a project");
            let report = super::config(&context, &project).expect("a report");
            let check = report
                .checks
                .iter()
                .find(|check| check.id == PERMISSIONS_OPENED);
            assert_eq!(check.map(|check| check.message.clone()), expected);
            assert_eq!(report.skipped.len(), skipped);
            let shown = report.config.expect("the values");
            assert_eq!(shown.values.settings.is_empty(), skipped > 0);
        }
    }

    /// VERIFIES catalog:broken-entry-is-named
    #[test]
    fn a_broken_agent_file_that_no_list_names_is_named() {
        let folder = "/h/.config/agents-bunker";
        let agent = "version = 1\ndescription = \"made up\"\ncommand = \"one\"\nnope = 1\n";
        let files = FakeFiles::default()
            .with(&format!("{folder}/agents/one.toml"), agent)
            .with("/bin/one", "");
        let git = FakeGit::default();
        let variable = |name: &str| match name {
            "HOME" => Some("/h".into()),
            "PATH" => Some("/bin".into()),
            _ => None,
        };
        let context = Context::new(&files, &git, &variable).expect("a context");
        let report = super::agents(&context);
        let place = "agents/one.toml:4: ";
        assert_eq!(report.status(), Status::Fail);
        assert!(report.checks[0].message.contains(place), "{report:?}");
        let next = report.checks[0].next.as_deref().expect("a next step");
        assert!(next.contains("doctor agents"), "{next}");

        let why = super::super::setup::missing_paths(&context).expect_err("an error");
        assert_eq!((why.exit().code(), why.kind()), (78, "invalid-config"));
        assert!(why.to_string().contains(place), "{why}");
        assert!(why.next().contains("doctor config"), "{}", why.next());
    }

    /// VERIFIES agents:needed-login-is-an-accepted-risk
    #[test]
    fn each_visible_login_has_its_reason() {
        let folder = "/h/.config/agents-bunker";
        let agent = "version = 1\ndescription = \"made up\"\ncommand = \"one\"\n\
            session.folders = { ONE_HOME = \"own\" }\n\
            [login]\nfiles = [\"~/.one/login\", \"$ONE_HOME/login\", \"$NOT_SET/login\"]\n";
        let reason = "visible_reason = \"needed\"\n";
        let shown = "a session can read these login files: agents/one shows /h/.local/share/agents-bunker/clients/one/own/login (needed)";
        let hidden = "no session can read a login file";
        for (config, agent, on_host, expected) in [
            (
                "agents = [\"one\"]\n",
                format!("{agent}{reason}"),
                false,
                vec![shown],
            ),
            ("", format!("{agent}{reason}"), true, vec![shown]),
            ("", agent.to_owned(), true, vec![hidden]),
            ("", format!("{agent}{reason}"), false, vec![]),
        ] {
            let mut files = FakeFiles::default()
                .with(
                    &format!("{folder}/config.toml"),
                    format!("version = 1\n{config}"),
                )
                .with(&format!("{folder}/agents/one.toml"), agent);
            if on_host {
                files = files.with("/bin/one", "");
            }
            let git = FakeGit::default();
            let variable = |name: &str| match name {
                "HOME" => Some("/h".into()),
                "PATH" => Some("/bin".into()),
                _ => None,
            };
            let context = Context::new(&files, &git, &variable).expect("a context");
            let report = super::agents(&context);
            let messages: Vec<&str> = report.checks.iter().map(|it| it.message.as_str()).collect();
            assert_eq!(messages, expected);
            assert_eq!(report.status(), Status::Pass);
        }
    }

    /// VERIFIES agents:needed-login-is-an-accepted-risk
    /// VERIFIES agents:sessions-have-a-folder-of-their-own
    #[test]
    fn a_login_is_the_one_in_the_folder_of_the_sessions() {
        let clients = "/h/.local/share/agents-bunker/clients";
        let mine = "version = 1\nextends = \"codex\"\n";
        let placed = "version = 1\ndescription = \"made up\"\ncommand = \"placed\"\n\
            session.folders = { \"$XDG_DATA_HOME/placed\" = \"data\" }\n\
            login = { files = [\"~/.local/share/placed/login\"], visible_reason = \"needed\" }\n";
        for (agent, caller, expected) in [
            ("codex", None, format!("{clients}/codex/data/auth.json")),
            // The folder belongs to the file that sets the field.
            ("mine", None, format!("{clients}/codex/data/auth.json")),
            ("placed", None, format!("{clients}/placed/data/login")),
            (
                "codex",
                Some("/srv/codex"),
                "/srv/codex/auth.json".to_owned(),
            ),
        ] {
            let folder = "/h/.config/agents-bunker";
            let files = FakeFiles::default()
                .with(
                    &format!("{folder}/config.toml"),
                    format!("version = 1\nagents = [\"{agent}\"]\n"),
                )
                .with(&format!("{folder}/agents/mine.toml"), mine)
                .with(&format!("{folder}/agents/placed.toml"), placed);
            let git = FakeGit::default();
            let variable = |name: &str| match name {
                "HOME" => Some("/h".into()),
                "CODEX_HOME" => caller.map(Into::into),
                _ => None,
            };
            let context = Context::new(&files, &git, &variable).expect("a context");
            let report = super::agents(&context);
            let message = &report.checks.first().expect("a check").message;
            let named = format!("agents/{agent} shows {expected}");
            assert!(message.contains(&named), "{message}");
        }
    }

    /// VERIFIES jail:links-stay-links
    #[test]
    fn a_table_that_a_link_closes_has_a_warning_on_the_host() {
        let table = |name: &str| format!("[projects.\"{name}\".env]\nA = \"WALNUT\"\n");
        for (names, status, texts) in [
            (&["~/Projects/foo"][..], Status::Pass, vec![]),
            (
                &["~/Projects/foo", "~/l", "~/none"],
                Status::Warn,
                vec!["\"~/l\"", "\"~/none\""],
            ),
        ] {
            let temporary = tempfile::tempdir().expect("a folder");
            let root = temporary.path().canonicalize().expect("a real folder");
            let config: String = names.iter().map(|name| table(name)).collect();
            let config = format!("version = 1\n{config}");
            let path = |name: &str| root.join(name);
            std::fs::create_dir_all(path("Projects/foo")).expect("a folder");
            std::fs::write(path("config.toml"), config).expect("a file");
            std::os::unix::fs::symlink("Projects/foo", path("l")).expect("a link");
            std::os::unix::fs::symlink("nothing", path("none")).expect("a link");
            let variable = |name: &str| match name {
                "HOME" => Some(root.clone().into()),
                "AGENTS_BUNKER_CONFIG_FILE" => Some(path("config.toml").into()),
                _ => None,
            };
            let git = FakeGit::default();
            let context = Context::new(&HostFiles, &git, &variable).expect("a context");
            let mut report = super::config(&context, &Project::General).expect("a report");
            report.checks.retain(|check| check.id == PROJECT_TABLES);
            let check = report.checks.pop().expect("the check");
            assert_eq!(check.status, status);
            assert_eq!(check.next.is_some(), status == Status::Warn);
            let message = check.message;
            assert!(texts.iter().all(|text| message.contains(text)), "{message}");
            assert!(
                !message.contains("~/Projects/foo") && !message.contains("WALNUT"),
                "{message}"
            );
        }
    }

    #[test]
    fn the_check_of_the_project_tables_is_not_in_the_jail() {
        for (jail, is_there) in [("", true), ("1", false)] {
            for more in ["", "nope = 1\n"] {
                let file = "/home/user/.config/agents-bunker/config.toml";
                let files = FakeFiles::default()
                    .with(file, format!("version = 1\n{more}"))
                    .with("/run/agents-bunker/file", "");
                let variable = |name: &str| match name {
                    "HOME" => Some("/home/user".into()),
                    "AGENTS_BUNKER_JAIL" => Some(jail.into()),
                    _ => None,
                };
                let git = FakeGit::default();
                let context = Context::new(&files, &git, &variable).expect("a context");
                let report = super::config(&context, &Project::General).expect("a report");
                let ids = report.checks.iter().map(|check| check.id);
                let mut ids = ids.chain(report.skipped);
                assert_eq!(
                    ids.any(|id| id == PROJECT_TABLES),
                    is_there,
                    "{jail} {more}"
                );
            }
        }
    }

    /// VERIFIES doctor:config-shows-the-context
    /// VERIFIES config:context-comes-from-the-folder
    #[test]
    fn the_check_names_each_table_with_no_effect() {
        let tables = |names: &[&str]| {
            let table = |name: &&str| format!("[projects.{name:?}.env]\nA = \"1\"\n");
            let tables: Vec<String> = names.iter().map(table).collect();
            format!(
                "version = 1\n[jail]\nprojects = [\"~/work\"]\n{}",
                tables.concat()
            )
        };
        let same = ["\"~/data/foo\" and \"~/work/foo\" name the same folder"];
        for (names, expected) in [
            (&["~/work/foo"][..], &[][..]),
            (&["~/work/foo", "~/data/foo"], &same),
            // The link in its name keeps a table out of the comparison.
            (
                &["~/work/foo", "~/other/foo"],
                &["\"~/other/foo\" has a link in its name"],
            ),
        ] {
            let files = FakeFiles::default()
                .with("/h/.config/agents-bunker/config.toml", tables(names))
                .with("/h/data/foo/file", "")
                .with_link("/h/work", "/h/data")
                .with_link("/h/other", "/h/data");
            let variable = |name: &str| (name == "HOME").then(|| "/h".into());
            let git = FakeGit::default();
            let context = Context::new(&files, &git, &variable).expect("a context");
            let loaded = load(&context).expect("a configuration");
            let found = tables_with_no_effect(&context, &loaded.config);
            assert_eq!(found, expected, "{names:?}");
            let folder = Project::Folder("/h/data/foo".into());
            let scope = folder.scope(&context, &loaded.config, &loaded.used);
            let values = loaded.values(&scope.expect("a project"));
            assert_eq!(values.variables.len(), usize::from(expected != same));
        }
    }

    /// VERIFIES doctor:config-check-survives-a-broken-file
    #[test]
    fn a_run_that_leaves_out_a_check_says_so() {
        let folder = "/home/user/.config/agents-bunker";
        let ports = "[services.github]\nport = 9999\n[services.jira]\nurl = \"https://a.invalid\"\nport = 9999\n";
        for (config, tool, problems, is_complete) in [
            ("", None, 0, true),
            // Each check ran.
            (ports, None, 1, true),
            // The file does not parse.
            ("[", None, 1, false),
            // A wrong key hides the port.
            (&format!("nope = 1\n{ports}"), None, 1, false),
            ("agents = 1\n", None, 1, false),
            // The file of this name can hold more.
            ("tools = [\"none\"]\n", None, 1, false),
            ("tools = [\"mine\"]\n", Some("nope = 1\n"), 1, false),
        ] {
            let text = format!("version = 1\n{config}");
            let mut files = FakeFiles::default().with(&format!("{folder}/config.toml"), text);
            if let Some(tool) = tool {
                files = files.with(&format!("{folder}/tools/mine.toml"), tool);
            }
            let git = FakeGit::default();
            let variable = |name: &str| (name == "HOME").then(|| "/home/user".into());
            let context = Context::new(&files, &git, &variable).expect("a context");
            let project = Project::find(&context, None, true).expect("a project");
            let report = super::config(&context, &project).expect("a report");
            let report = report.config.expect("a report");
            assert_eq!(
                report.is_complete, is_complete,
                "{config}: {:?}",
                report.problems
            );
            assert!(report.problems.len() >= problems, "{config}");
            assert_eq!(report.problems.is_empty(), problems == 0, "{config}");
        }
    }
}
