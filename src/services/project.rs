//! Finds the project whose values count for a command.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::adapters::git::NoGit;
use crate::catalog::check::InUse;
use crate::config::types::Config;
use crate::config::values::{Folder, Scope};
use crate::context::Context;
use crate::domain::key::{printable, quoted};
use crate::domain::layout::real_place;
use crate::domain::project::is_name;
use crate::error::AppError;

/// The project that the caller names, before the configuration is read.
pub enum Project {
    General,
    Name(String),
    /// The real path of a folder.
    Folder(PathBuf),
}

impl Project {
    /// Takes the value of `--project`, or the current folder.
    /// SATISFIES config:context-comes-from-the-folder
    pub fn find(
        context: &Context<'_>,
        named: Option<&str>,
        is_general: bool,
    ) -> Result<Self, AppError> {
        if is_general {
            return Ok(Self::General);
        }
        let named = named.unwrap_or(".");
        let wrong = |message: String| AppError::Usage {
            message,
            next: "name a folder that exists, or a repository such as `acme/foo`".to_owned(),
        };
        if !named.starts_with(['/', '~', '.']) {
            // The value can hold a login, so the message does not repeat it.
            if !is_name(named) {
                return Err(wrong("the value of `--project` holds a `:`".to_owned()));
            }
            return Ok(Self::Name(named.to_owned()));
        }
        let folder = context.path(named);
        let folder = folder.and_then(|path| context.files.real_folder(&path).ok());
        let folder = folder
            .ok_or_else(|| wrong(format!("the folder {} does not exist", printable(named))))?;
        Ok(Self::Folder(folder))
    }

    /// Finds the project of a folder, and looks it up in the configuration.
    pub fn scope(
        &self,
        context: &Context<'_>,
        config: &Config,
        used: &InUse,
    ) -> Result<Scope, AppError> {
        let folder = match self {
            Self::General => return Ok(Scope::General),
            Self::Name(name) => return Ok(Scope::Name(name.clone())),
            Self::Folder(folder) => folder,
        };
        let projects = folders(context, config);
        let found = context.git.repository(folder, &projects);
        let found = found.map_err(|NoGit| AppError::NoProgram("git"))?;
        let (path, origin) = found.map_or_else(
            || (folder.clone(), None),
            |found| (found.main, found.origin),
        );
        let is_here = |table: &&String| is_folder(context, table, &path, &projects);
        let mut tables: Vec<_> = config.projects.keys().filter(is_here).cloned().collect();
        // No table wins over another one for the same folder.
        if tables.len() > 1 {
            tables.clear();
        }
        let path = path.to_string_lossy().into_owned();
        let folder = Folder::new(path, tables, origin.as_deref(), config, used);
        Ok(Scope::Folder(folder))
    }
}

/// The folders of `jail.projects`.
fn folders(context: &Context<'_>, config: &Config) -> Vec<PathBuf> {
    let projects = config.jail.projects.iter();
    let projects = projects.filter_map(|path| context.path(path.as_str()));
    projects.collect()
}

/// Each table `projects."<folder>"` that has no effect, with the reason.
/// SATISFIES config:context-comes-from-the-folder
/// SATISFIES jail:links-stay-links
pub fn tables_with_no_effect(context: &Context<'_>, config: &Config) -> Vec<String> {
    let projects = folders(context, config);
    let mut found = Vec::new();
    let mut tables: BTreeMap<PathBuf, Vec<String>> = BTreeMap::new();
    for table in config.projects.keys() {
        let Some(path) = context.path(table) else {
            continue;
        };
        match real_place(&path, &projects, &|path| context.files.node(path)) {
            Some(place) => tables.entry(place).or_default().push(quoted(table)),
            None => found.push(format!("{} has a link in its name", quoted(table))),
        }
    }
    let same = tables.values().filter(|names| names.len() > 1);
    found.extend(same.map(|names| format!("{} name the same folder", names.join(" and "))));
    found
}

/// Tells whether the name of a table `projects."<folder>"` means a folder.
fn is_folder(context: &Context<'_>, table: &str, folder: &Path, projects: &[PathBuf]) -> bool {
    let path = context.path(table);
    let host = |path: &Path| context.files.node(path);
    let path = path.and_then(|path| real_place(&path, projects, &host));
    path.is_some_and(|path| path == folder)
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;

    use proptest::prelude::*;

    use super::*;
    use crate::adapters::files::fake::FakeFiles;
    use crate::adapters::git::Repository;
    use crate::adapters::git::fake::FakeGit;
    use crate::commands::plain_and_json;
    use crate::error::Exit;
    use crate::services::load::{Loaded, load};

    const FOLDER: &str = "/home/user/.config/agents-bunker";
    /// The lines of the file have the numbers that the tests name.
    const CONFIG: &str = r#"version = 1
tools = ["hammer"]
[jail.env]
EDITOR = "vi"
[services.github]
token.command = "pass show github"
allow.merge = false
[services.github.projects."acme/*"]
allow.push = true
[services.github.projects."acme/foo"]
allow.merge = true
[services.work]
url = "https://work.example/git"
client_settings = false
[services.work.projects."Acme/Foo"]
allow.push = true
[projects."~/Projects/foo".env]
EDITOR = "ed"
[projects."$WORK/bar".env]
BAR = "1"
[projects."~/Projects/foo"]
processes = "manage"
"#;
    const WORK: &str = r#"version = 1
description = "A service"
port = 20001
git.addresses = ["{url}/", "git@{host}:"]
test = { method = "GET", path = "/", status = 200 }
actions.push = { default = false, listed_only = true, covers = "A push" }
rules = []
[session.env]
WORK_URL = "{gateway_url}"
"#;
    const HAMMER: &str = r#"version = 1
description = "A tool"
kind = "tool"
env = { EDITOR = "hammer", HAMMER = "{gateway_url}" }
"#;

    fn files(config: &str) -> FakeFiles {
        FakeFiles::default()
            .with(&format!("{FOLDER}/config.toml"), config)
            .with(&format!("{FOLDER}/services/work.toml"), WORK)
            .with(&format!("{FOLDER}/tools/hammer.toml"), HAMMER)
    }

    fn variable(name: &str) -> Option<OsString> {
        match name {
            "HOME" => Some("/home/user".into()),
            "WORK" => Some("/srv/work".into()),
            _ => None,
        }
    }

    /// The plain and the JSON output for a project, with each level.
    fn output(config: &str, git: &FakeGit, named: Option<&str>, general: bool) -> [String; 2] {
        let files = files(config);
        let context = Context::new(&files, git, &variable).expect("a context");
        let loaded = load(&context).expect("a valid configuration");
        output_of(&context, &loaded, named, general)
    }

    fn output_of(
        context: &Context<'_>,
        loaded: &Loaded,
        named: Option<&str>,
        general: bool,
    ) -> [String; 2] {
        let project = Project::find(context, named, general).expect("a project");
        let scope = project
            .scope(context, &loaded.config, &loaded.used)
            .expect("a scope");
        plain_and_json(&scope, &loaded.values(&scope))
    }

    fn clone_of(main: &str, origin: &str) -> FakeGit {
        FakeGit(Some(Repository {
            main: main.into(),
            origin: Some(origin.to_owned()),
            ..Repository::default()
        }))
    }

    /// The lines of a key, each as `<level> <line> <value>`.
    fn places(output: &str, key: &str) -> Vec<String> {
        let lines = output.lines().filter_map(|line| {
            let mut fields = line.split('\t');
            let (level, origin) = (fields.next()?, fields.next()?);
            let value = fields.next()?.strip_prefix(key)?.strip_prefix('=')?;
            let place = origin.rsplit(['/', ':']).next()?;
            Some(format!("{level} {place} {value}"))
        });
        lines.collect()
    }

    /// VERIFIES config:context-comes-from-the-folder
    /// VERIFIES config:most-specific-level-wins
    #[test]
    #[expect(
        clippy::too_many_lines,
        reason = "the table shows each kind of context in one place"
    )]
    fn each_kind_of_context_has_its_values() {
        const FOO: &str = "/home/user/Projects/foo";
        let none = FakeGit::default;
        for (git, named, general, facts, github, work) in [
            // No project.
            (
                none(),
                None,
                true,
                [None; 3],
                ["default false", "user false"],
                "default false",
            ),
            // A repository by its name counts in each service.
            (
                none(),
                Some("acme/foo"),
                false,
                [None, Some("acme/foo"), None],
                ["project true", "project true"],
                "project true",
            ),
            (
                none(),
                Some("acme/bar"),
                false,
                [None, Some("acme/bar"), None],
                ["project true", "user false"],
                "default false",
            ),
            (
                none(),
                Some("other/lib"),
                false,
                [None, Some("other/lib"), None],
                ["default false", "user false"],
                "default false",
            ),
            // A folder counts in the service of its origin only.
            (
                clone_of(FOO, "https://github.com/acme/foo.git"),
                None,
                false,
                [Some(FOO), Some("acme/foo"), Some("github")],
                ["project true", "project true"],
                "default false",
            ),
            (
                clone_of(FOO, "git@github.com:ACME/Foo"),
                Some("~/Projects/foo@fix"),
                false,
                [Some(FOO), Some("ACME/Foo"), Some("github")],
                ["project true", "project true"],
                "default false",
            ),
            // The project of a service stands after its address.
            (
                clone_of(FOO, "https://work.example/git/acme/foo"),
                Some("/a"),
                false,
                [Some(FOO), Some("git/acme/foo"), Some("work")],
                ["default false", "user false"],
                "project true",
            ),
            (
                clone_of(FOO, "https://other.example/acme/foo"),
                Some("./a"),
                false,
                [Some(FOO), Some("acme/foo"), None],
                ["default false", "user false"],
                "default false",
            ),
            // No repository, and one with no origin on a server.
            (
                none(),
                Some(FOO),
                false,
                [Some(FOO), None, None],
                ["default false", "user false"],
                "default false",
            ),
            (
                clone_of(FOO, "/srv/foo.git"),
                None,
                false,
                [Some(FOO), None, None],
                ["default false", "user false"],
                "default false",
            ),
        ] {
            let [plain, json] = output(CONFIG, &git, named, general);
            let in_use = |key: &str| {
                let first = places(&plain, key).into_iter().next().expect("a line");
                let mut words = first.split(' ');
                [words.next(), words.next_back()]
                    .map(Option::unwrap_or_default)
                    .join(" ")
            };
            let names = ["services.github.allow.push", "services.github.allow.merge"];
            assert_eq!(names.map(in_use), github, "{named:?} {facts:?}");
            assert_eq!(
                in_use("services.work.allow.push"),
                work,
                "{named:?} {facts:?}"
            );
            let json: serde_json::Value = serde_json::from_str(&json).expect("an object");
            let found =
                ["project", "repository", "service"].map(|name| json["context"][name].as_str());
            assert_eq!(found, facts);
        }
    }

    /// VERIFIES config:list-shows-values-and-sources
    /// VERIFIES config:get-shows-replaced-values
    #[test]
    fn each_value_has_the_places_that_set_it() {
        let git = clone_of("/home/user/Projects/foo", "https://github.com/acme/foo");
        let [plain, _] = output(CONFIG, &git, None, false);
        for (key, expected) in [
            ("version", &["user 1 1"][..]),
            ("agents", &["default - []"]),
            ("jail.env.EDITOR", &["user 4 \"vi\""]),
            ("jail.env", &[]),
            (
                "jail.processes",
                &["project 22 \"manage\"", "default - \"see\""],
            ),
            ("projects.\"~/Projects/foo\".processes", &[]),
            (
                "services.github.token",
                &["user 6 { command = \"pass show github\" }"],
            ),
            ("services.github.key_created", &["default - <unset>"]),
            ("services.github.template", &["default - \"github\""]),
            (
                "services.github.allow.push",
                &["project 9 true", "default 26 false"],
            ),
            (
                "services.github.allow.merge",
                &["project 11 true", "user 7 false", "default 25 true"],
            ),
            ("services.work.port", &["default 3 20001"]),
            (
                "services.work.client_settings",
                &["user 14 false", "default - true"],
            ),
            ("services.github.projects.\"acme/foo\".allow.merge", &[]),
            (
                "projects.\"~/Projects/foo\".env.EDITOR",
                &["project 18 \"ed\""],
            ),
            ("projects.\"~/Projects/foo\".large_files.tool", &[]),
            ("projects.\"$WORK/bar\".env.BAR", &[]),
            (
                "session.env.EDITOR",
                &[
                    "session 18 \"ed\"",
                    "session 4 \"vi\"",
                    "session 4 \"hammer\"",
                ],
            ),
            // Only a service file has these placeholders.
            ("session.env.HAMMER", &["session 4 \"{gateway_url}\""]),
            ("session.env.WORK_URL", &[]),
            ("session.env.BAR", &[]),
        ] {
            assert_eq!(places(&plain, key), expected, "{key}");
        }

        let git = FakeGit::default();
        let [plain, _] = output(CONFIG, &git, Some("/srv/work/bar"), false);
        assert_eq!(places(&plain, "session.env.BAR"), ["session 20 \"1\""]);
        assert_eq!(places(&plain, "jail.processes"), ["default - \"see\""]);
        assert_eq!(places(&plain, "session.env.EDITOR").len(), 2);

        let config = "version = 1\n[services.work]\nurl = \"https://work.example\"\nport = 20002\nkey_created = 2026-01-31\n";
        let [plain, json] = output(config, &git, None, true);
        assert_eq!(
            places(&plain, "session.env.WORK_URL"),
            ["session 9 \"http://127.0.0.1:20002\""]
        );
        assert_eq!(
            places(&plain, "services.work.key_created"),
            ["user 5 2026-01-31"]
        );
        assert_eq!(places(&plain, "jail.env"), ["default - {}"]);
        assert!(json.contains("\"value\":\"2026-01-31\""), "{json}");
    }

    /// VERIFIES config:context-comes-from-the-folder
    /// VERIFIES program:output-holds-no-secret
    #[test]
    fn an_address_names_no_project() {
        let (files, git) = (FakeFiles::default(), FakeGit::default());
        let variable = |name: &str| (name == "HOME").then(|| "/home/user".into());
        let context = Context::new(&files, &git, &variable).expect("a context");
        for named in ["https://ada:WALNUT@h.example/x", "ada:WALNUT@h.example/x"] {
            let found = Project::find(&context, Some(named), false);
            let error = found.err().expect("an error");
            assert_eq!(error.exit(), Exit::Usage);
            let text = format!("{error} {}", error.next());
            assert!(
                text.contains("`--project`") && !text.contains("WALNUT"),
                "{text}"
            );
        }
    }

    /// The configured folder of the projects is a link, below another link.
    /// VERIFIES jail:links-stay-links
    #[test]
    fn a_table_counts_only_through_the_links_of_the_projects() {
        const FOO: &str = "/disk/P/foo";
        for (table, counts) in [
            (FOO, true),
            ("~/Projects/foo", true),
            ("/data/user/Projects/foo", true),
            ("~/link", false),
            ("~/Projects/bar", false),
            ("~/.d/k/l", false),
        ] {
            let config = format!(
                "version = 1\njail.write = [\"~/.d/k/\"]\n[projects.\"{table}\".env]\nA = \"1\"\n"
            );
            let files = files(&config)
                .with("/disk/P/foo/file", "")
                .with_link("/home", "/data")
                .with_link("/data/user/Projects", "/disk/P")
                .with_link("/data/user/link", "/disk/P/foo")
                .with_link("/data/user/.d/k/l", "/disk/P/foo")
                // A session in `foo` can replace an entry beside it.
                .with_link("/disk/P/bar", "foo");
            let git = clone_of(FOO, "");
            let context = Context::new(&files, &git, &variable).expect("a context");
            let loaded = load(&context).expect("a valid configuration");
            let [plain, _] = output_of(&context, &loaded, None, false);
            let found = places(&plain, "session.env.A");
            assert_eq!(!found.is_empty(), counts, "{table}");
        }
    }

    #[test]
    fn a_missing_file_sets_no_value() {
        let (files, git) = (FakeFiles::default(), FakeGit::default());
        let variable = |name: &str| (name == "HOME").then(|| "/home/user".into());
        let context = Context::new(&files, &git, &variable).expect("a context");
        let loaded = load(&context).expect("a valid configuration");
        let [plain, _] = plain_and_json(&Scope::General, &loaded.values(&Scope::General));
        assert!(
            plain.lines().all(|line| line.starts_with("default\t-\t")),
            "{plain}"
        );
        assert!(plain.contains("\tversion=1\n"), "{plain}");
    }

    /// VERIFIES program:output-holds-no-secret
    #[test]
    fn no_output_holds_the_login_of_an_origin() {
        let (files, git) = (files(CONFIG), FakeGit::default());
        let context = Context::new(&files, &git, &variable).expect("a context");
        // One load serves each case, because only the origin changes.
        let loaded = load(&context).expect("a valid configuration");
        proptest!(|(
            start in "(https://|http://|ssh://|git@|ext::|)",
            before in "[a-z/?#:@.]{0,8}",
            after in "[a-z/?#:.]{0,8}",
            host in "(github.com|work.example)",
            end in "(/|:)acme/foo(.git)?",
        )| {
            let origin = format!("{start}{before}WALNUT{after}@{host}{end}");
            let git = clone_of("/home/user/Projects/foo", &origin);
            let context = Context::new(&files, &git, &variable).expect("a context");
            for text in output_of(&context, &loaded, None, false) {
                prop_assert!(!text.contains("WALNUT"), "{} {}", origin, text);
            }
        });
    }
}
