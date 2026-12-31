//! Reads the configuration and each catalog file that it uses.

use std::collections::BTreeMap;

use crate::catalog::check::InUse;
use crate::catalog::entries::{Catalog, Kind, read};
use crate::catalog::types::{ServiceFile, ToolFile};
use crate::config::check::check;
use crate::config::types::Config;
use crate::config::values::{Scope, Values, placeholders};
use crate::context::Context;
use crate::domain::document::Document;
use crate::domain::level::{Placeholders, fill};
use crate::domain::lines::Line;
use crate::domain::problem::{Fault, Mistakes, Problem, Quoted};
use crate::domain::text::ListLine;

/// The text of a configuration that sets nothing.
const EMPTY: &str = "version = 1\n";

fn opened<'a>(lines: impl Iterator<Item = &'a ListLine>) -> impl Iterator<Item = Line> {
    let lines = lines.filter_map(|line| Line::read(line.as_str()).ok());
    lines.filter(|line| line.opens)
}

/// A configuration with no mistake.
#[derive(Debug)]
pub struct Loaded {
    pub document: Document,
    pub config: Config,
    pub catalog: Catalog,
    pub used: InUse,
}

impl Loaded {
    /// The agent files whose command is on the host.
    pub fn agents_on_the_host(&self, context: &Context<'_>) -> Vec<String> {
        let agents = self.catalog.iter().filter(|(kind, name, _)| {
            let command = self.catalog.command_of(name);
            *kind == Kind::Agents && command.is_some_and(|name| context.finds_program(&name))
        });
        agents.map(|(_, name, _)| name.to_owned()).collect()
    }

    /// Each line of `write` in the configuration and in each file in use that opens a
    /// path, up to its wildcard.
    pub fn written(&self) -> impl Iterator<Item = Line> {
        let tools = self.used.tools.values().flat_map(|file| &file.write);
        let agents = self.used.agents.values().flat_map(|file| &file.write);
        opened(self.config.jail.write.iter().chain(tools).chain(agents))
    }

    /// The same lines of each agent file and tool file, in use or not.
    pub fn written_by_any(&self) -> impl Iterator<Item = Line> {
        let tools = self.used.every_tool.values().flat_map(|file| &file.write);
        let agents = self.used.every_agent.values().flat_map(|file| &file.write);
        opened(tools.chain(agents))
    }

    /// The file of each tool under `tools`.
    pub fn listed_tools(&self) -> impl Iterator<Item = &ToolFile> {
        let names = self.config.tools.iter();
        names.filter_map(|name| self.used.tools.get(name))
    }

    /// Each service that sets the clients of a session: its name, its file, and the text
    /// of each placeholder there.
    /// SATISFIES services:session-gets-only-enabled-services
    pub fn clients(&self) -> impl Iterator<Item = (&String, &ServiceFile, Placeholders)> {
        let services = self.config.services.iter();
        let services = services.filter(|(_, service)| service.client_settings);
        services.filter_map(|(name, service)| {
            let file = self.used.services.get(service.template(name))?;
            Some((name, file, placeholders(service, file)))
        })
    }

    /// Refuses two different values for one variable in the files of the tools, of the
    /// services, and of the started agent. The same holds for a client file and a git
    /// setting of two services.
    /// SATISFIES jail:configuration-sets-variables
    /// SATISFIES services:one-service-sets-the-client
    pub fn agree(&self, context: &Context<'_>, agent: Option<&str>) -> Result<(), Mistakes> {
        let variable = |(name, value): (&String, _)| ("variable", name.clone(), value);
        let agent = agent.map(|name| {
            let env = self.used.agent(name).env().into_iter();
            (
                vec!["tools"],
                Quoted::entry("agents", name),
                env.map(variable).collect::<Vec<_>>(),
                Vec::new(),
            )
        });
        let tools = self.config.tools.iter().map(|name| {
            let env = self.used.tools[name].env.iter().map(variable).collect();
            (vec!["tools"], Quoted::entry("tools", name), env, Vec::new())
        });
        // Two services with one file can have different addresses.
        let services = self.clients().map(|(name, file, placeholders)| {
            let env = file.session.env.iter().map(variable);
            let files = file.session.files.iter().filter_map(|it| {
                let path = context.path(it.path.as_str())?;
                let path = path.to_string_lossy().into_owned();
                Some(("client file", path, &it.content))
            });
            let git = file.git.config.iter();
            let git = git.map(|(key, value)| ("git setting", git_key(key), value));
            let all = env.chain(files).chain(git).collect();
            let path = vec!["services", name];
            (path, Quoted::service(name), all, placeholders)
        });
        let mut set = BTreeMap::new();
        for (path, file, all, placeholders) in agent.into_iter().chain(tools).chain(services) {
            for (kind, name, value) in all {
                let value = fill(value, &placeholders);
                let given = || (file.clone(), value.clone());
                let (other, first) = set.entry((kind, name.clone())).or_insert_with(given);
                // In one file, the first entry of a client file wins.
                if *first != value && *other != file {
                    let (what, files) = (format!("{kind} `{name}`"), vec![other.clone(), file]);
                    let fault = Fault::TwoValues { what, files };
                    return Err(vec![self.document.problem(&path, fault)].into());
                }
            }
        }
        Ok(())
    }

    /// The values in use for a project.
    pub fn values(&self, scope: &Scope) -> Values {
        Values::new(
            &self.document,
            &self.config,
            &self.catalog,
            &self.used,
            scope,
        )
    }
}

/// Reads the configuration, or returns each mistake in it and in the catalog
/// files that it uses.
pub fn load(context: &Context<'_>) -> Result<Loaded, Mistakes> {
    let document = document(context).map_err(|problem| vec![problem])?;
    let config: Config = document.read()?;
    let catalog = catalog(context).map_err(|problem| vec![problem])?;
    let mut used = check(&document, &config, &catalog)?;
    // A variable that is not set adds nothing, as in a list of paths.
    // SATISFIES tools:listed-tool-opens-in-each-session
    for tool in used.tools.values_mut() {
        tool.env.retain(|_, value| {
            let is_path = value.starts_with("~/") || value.starts_with('$');
            let path = context.path(value).filter(|_| is_path);
            if let Some(path) = &path {
                *value = path.to_string_lossy().into_owned();
            }
            path.is_some() || !is_path
        });
    }
    let loaded = Loaded {
        document,
        config,
        catalog,
        used,
    };
    loaded.agree(context, None)?;
    Ok(loaded)
}

pub fn catalog(context: &Context<'_>) -> Result<Catalog, Problem> {
    Catalog::load(context.files, &context.folder)
}

fn document(context: &Context<'_>) -> Result<Document, Problem> {
    if !context.file_is_named && context.files.is_missing(&context.file) {
        let origin = context.file.to_string_lossy().into_owned();
        return Ok(Document::of_no_file(origin, EMPTY.to_owned()));
    }
    read(context.files, &context.file)
}

/// A key as git compares it: only the part between the first and the last dot keeps its
/// capitals.
fn git_key(key: &str) -> String {
    let (first, last) = (key.find('.').unwrap_or(0), key.rfind('.').unwrap_or(0));
    let (section, name) = (
        key[..first].to_ascii_lowercase(),
        key[last..].to_ascii_lowercase(),
    );
    format!("{section}{}{name}", &key[first..last])
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use proptest::prelude::*;

    use super::*;
    use crate::adapters::files::HostFiles;
    use crate::adapters::files::fake::FakeFiles;
    use crate::adapters::git::fake::FakeGit;
    use crate::domain::problem::Fault;

    const FOLDER: &str = "/home/user/.config/agents-bunker";
    const FILE: &str = "/home/user/.config/agents-bunker/config.toml";
    /// A service file with no address and no action except `read`.
    const DEMO: &str = "version = 1\ndescription = \"A service\"\nport = 20001\n\
        test = { method = \"GET\", path = \"/\", status = 200 }\n\
        actions.read = { default = true, listed_only = false, covers = \"Each read\" }\n\
        rules = []\n";

    fn load_files(files: &FakeFiles, is_named: bool) -> Result<Loaded, Vec<Problem>> {
        load(&context(files, is_named)).map_err(|mistakes| mistakes.problems)
    }

    fn context(files: &FakeFiles, is_named: bool) -> Context<'_> {
        Context {
            files,
            git: &FakeGit(None),
            variable: &|name| (name == "HOME").then(|| "/home/user".into()),
            folder: PathBuf::from(FOLDER),
            file: PathBuf::from(FILE),
            file_is_named: is_named,
        }
    }

    /// The files of a user with this configuration.
    fn user(config: &str) -> FakeFiles {
        FakeFiles::default().with(FILE, format!("version = 1\n{config}"))
    }

    /// Each mistake as `<file name>:<line> <message>`.
    fn mistakes(files: &FakeFiles) -> Vec<String> {
        let problems = load_files(files, false).err().unwrap_or_default();
        problems
            .iter()
            .map(|problem| {
                let place = problem.place();
                let place = place.strip_prefix(&format!("{FOLDER}/")).unwrap_or(&place);
                format!("{place} {}", problem.message())
            })
            .collect()
    }

    #[test]
    fn a_missing_file_sets_nothing() {
        assert!(load_files(&FakeFiles::default(), false).is_ok());
        assert!(load_files(&FakeFiles::default(), true).is_err());
    }

    /// VERIFIES config:plain-files-on-standard-paths
    #[test]
    fn a_link_to_nothing_is_an_error() {
        for link in [
            "",
            "/config.toml",
            "/services",
            "/checks",
            "/services/work.toml",
        ] {
            let home = tempfile::tempdir().expect("a folder");
            let folder = home.path().join("agents-bunker");
            let place = PathBuf::from(format!("{}{link}", folder.display()));
            std::fs::create_dir_all(place.parent().expect("a folder")).expect("a folder");
            std::os::unix::fs::symlink(home.path().join("nothing"), &place).expect("a link");
            let context = Context {
                files: &HostFiles,
                git: &FakeGit(None),
                variable: &|_| None,
                file: folder.join("config.toml"),
                folder,
                file_is_named: false,
            };
            let problems = load(&context).expect_err("a mistake").problems;
            let named = problems.first().map_or_default(Problem::place);
            assert!(named.starts_with(&*place.to_string_lossy()), "{named}");
        }
    }

    /// VERIFIES config:unknown-key-is-an-error
    /// VERIFIES config:secret-in-the-configuration-is-an-error
    #[test]
    fn each_wrong_key_or_value_is_named() {
        for (config, expected) in [
            ("nope = 1", &["config.toml:2 unknown key `nope`"][..]),
            (
                "[jail]\nprojects = 1\nnope = 1\n[doctor]\nsecret_name = []",
                &[
                    "config.toml:3 the value of `jail.projects` is wrong: it must be a list of paths, folders",
                    "config.toml:4 unknown key `jail.nope`",
                    "config.toml:6 unknown key `doctor.secret_name`",
                ],
            ),
            (
                "[jail]\nshow = [\n\"~/a\",\n\"docs/x\",\n]",
                &[
                    "config.toml:5 the line \"docs/x\" of `jail.show` is wrong: a path needs a start, so write `~/docs/x` for one place, or `**/docs/x` for each depth",
                ],
            ),
            (
                "[services.github]\ntoken = \"abc\"",
                &[
                    "config.toml:3 the value of `services.github.token` is wrong: it must be a secret source, `{ file = \"<path>\" }` or `{ command = \"<command>\" }`",
                ],
            ),
            (
                "[services.github]\ntoken = { value = \"abc\" }\nkey_created = \"abc\"\nport = 80",
                &[
                    "config.toml:3 the value of `services.github.token` is wrong: it must be a secret source, `{ file = \"<path>\" }` or `{ command = \"<command>\" }`",
                    "config.toml:4 the value of `services.github.key_created` is wrong: it must be a date, such as 2026-01-31",
                    "config.toml:5 the value of `services.github.port` is wrong: it must be an integer, 1024 to 65535",
                ],
            ),
            (
                "[services.github.allow]\nmerge = \"abc\"",
                &[
                    "config.toml:3 the value of `services.github.allow.merge` is wrong: it must be a boolean",
                ],
            ),
            (
                "[services.github.allow]\nisues = false",
                &["config.toml:3 unknown key `services.github.allow.isues`"],
            ),
            (
                "[services.github.projects.\"acme/foo\".allow]\nisues = false",
                &["config.toml:3 unknown key `services.github.projects.\"acme/foo\".allow.isues`"],
            ),
            (
                "[jail]\nwrite = [{ path = \"~/a\" }]",
                &[
                    "config.toml:3 the value of `jail.write` is wrong: it must be a line such as `~/a/` or `!*.key`",
                ],
            ),
            (
                "[services]\ngithub = [\"abc\"]",
                &["config.toml:3 the value of `services.github` is wrong: it must be a table"],
            ),
        ] {
            assert_eq!(mistakes(&user(config)), expected, "{config}");
        }
    }

    #[test]
    fn each_value_that_fits_no_other_key_or_file_is_named() {
        for (config, expected) in [
            (
                "tools = [\"uv\", \"no-such-tool\"]",
                &[
                    "config.toml:2 `tools` names the catalog file `tools/no-such-tool`, which does not exist",
                ][..],
            ),
            (
                "[services.work]\ntemplate = \"jira\"",
                &["config.toml:2 the key `services.work.url` is missing"],
            ),
            (
                "[services.box]\ntemplate = \"storage\"",
                &["config.toml:2 the key `services.box.remote` is missing"],
            ),
            (
                "[services.firecrawl]\n[services.firecrawl.projects.\"acme/foo\"]",
                &[
                    "config.toml:3 `services.firecrawl.projects` has no use: the service has no projects",
                ],
            ),
            (
                "[services.nope]",
                &[
                    "config.toml:2 `services.nope` names the catalog file `services/nope`, which does not exist",
                ],
            ),
            (
                "[services.a]\ntemplate = \"github\"\n[services.b]\ntemplate = \"github\"\n[services.c]\ntemplate = \"github\"\nport = 48101",
                &[
                    "config.toml:4 `services.b` is the port of `services.a` too",
                    "config.toml:8 `services.c.port` is the port of `services.b` too",
                ],
            ),
            (
                "[services.github]\ntoken.file = \"~/a\"\nkey = \"~/b\"",
                &[
                    "config.toml:4 `services.github.key` is a second credential beside `token`",
                    "config.toml:4 `services.github.key` has no use: the address of the service is not `ssh://`",
                ],
            ),
            (
                "[services.github]\nrotate = true",
                &[
                    "config.toml:3 `services.github.rotate` has no use: the service file `services/github` has no renewal with the method `rotate`",
                ],
            ),
            (
                "[services.github.settings]\napp_id = 1",
                &["config.toml:3 unknown key `services.github.settings.app_id`"],
            ),
            (
                "[jail.env]\n\"A=B\" = \"abc\"\n[projects.foo.env]\n\"\" = \"abc\"",
                &[
                    "config.toml:3 the last part of `jail.env.\"A=B\"` must be a variable name with no `=`",
                    "config.toml:4 the last part of `projects.\"<folder>\"` must be a path that starts with `~/`, `/`, or a variable such as `$HOME`",
                    "config.toml:5 the last part of `projects.\"<folder>\".env.\"\"` must be a variable name with no `=`",
                ],
            ),
            (
                "[projects.\"https://ada:abc@h.example/x\"]\n[services.github.projects.\"https://ada:abc@h.example/x\"]\n[services.github.projects.\"ada:abc@h.example/x\"]",
                &[
                    "config.toml:2 the last part of `projects.\"<folder>\"` must be a path that starts with `~/`, `/`, or a variable such as `$HOME`",
                    "config.toml:3 the last part of `services.github.projects.\"<project>\"` must be the name of a project, with no `:`",
                    "config.toml:4 the last part of `services.github.projects.\"<project>\"` must be the name of a project, with no `:`",
                ],
            ),
            (
                "[projects.\"https://ada:abc@h.example/x\"]\na = 1\n[services.github.projects.\"ada:abc@h.example/x\"]\nb = 1",
                &[
                    "config.toml:3 unknown key `projects.\"<folder>\".a`",
                    "config.toml:5 unknown key `services.github.projects.\"<project>\".b`",
                ],
            ),
            (
                "[projects.\"~/foo\".large_files]\ntool = \"uv\"\nstorage = \"cloud\"",
                &[
                    "config.toml:3 `projects.\"~/foo\".large_files.tool` names `tools/uv`, which is not of the kind `large-files`",
                    "config.toml:4 `projects.\"~/foo\".large_files.storage` names no storage service",
                ],
            ),
        ] {
            assert_eq!(mistakes(&user(config)), expected, "{config}");
        }
    }

    /// VERIFIES config:migrate-prints-the-current-format
    #[test]
    fn the_text_of_a_valid_file_stays_as_it_is() {
        let text = "# A comment\nversion = 1\ntools = [ 'uv' ]\n";
        let loaded = load_files(&FakeFiles::default().with(FILE, text), false);
        assert_eq!(loaded.expect("a valid configuration").document.text, text);
        let empty = load_files(&FakeFiles::default(), false);
        assert_eq!(empty.expect("a valid configuration").document.text, EMPTY);
    }

    #[test]
    fn a_value_of_another_type_names_its_key_and_the_type() {
        let service = "the value of `services.github.";
        for (config, expected) in [
            ("jail.env = 2026-01-31", "the value of `jail.env` is wrong: it must be a table of strings, variable names and values".to_owned()),
            ("services.github.port = 48101.0", format!("{service}port` is wrong: it must be an integer, 1024 to 65535")),
            ("services.github.port = 99999999999999999999999", format!("{service}port` is wrong: it must be an integer, 1024 to 65535")),
            ("services.github.token = 0xdeadbeefdeadbeefdeadbeef", format!("{service}token` is wrong: it must be a secret source, `{{ file = \"<path>\" }}` or `{{ command = \"<command>\" }}`")),
            ("services.github.key_created = { \"$date\" = \"2026-01-31\" }", format!("{service}key_created` is wrong: it must be a date, such as 2026-01-31")),
            ("services.github.key_created = 2026-01-31T10:00:00Z", format!("{service}key_created` is wrong: it must be a date, such as 2026-01-31")),
            ("services.github.allow = 2026-01-31", format!("{service}allow` is wrong: it must be a table of booleans")),
            ("services.github.settings.a = 1.5", format!("{service}settings.a` is wrong: it must be a string or integer")),
            ("services.github.url = \"https://user:abc@github.example\"", format!("{service}url` is wrong: it must be an `https://`, `http://`, or `ssh://` address with no `?`, no `#`, and no login, except the user of `ssh://`, and a secret comes from `{{ file = \"<path>\" }}` or `{{ command = \"<command>\" }}`")),
            ("services.github.url = \"https://github.example/x?token=abc\"", format!("{service}url` is wrong: it must be an `https://`, `http://`, or `ssh://` address with no `?`, no `#`, and no login, except the user of `ssh://`, and a secret comes from `{{ file = \"<path>\" }}` or `{{ command = \"<command>\" }}`")),
            ("services.github.remote = \":webdav,pass=abc:\"", format!("{service}remote` is wrong: it must be a remote name of the rclone configuration, `:`, and an optional path that does not start with `//`, and a secret comes from `{{ file = \"<path>\" }}` or `{{ command = \"<command>\" }}`")),
            ("services.github.remote = \"https://user:abc@cloud.example/x\"", format!("{service}remote` is wrong: it must be a remote name of the rclone configuration, `:`, and an optional path that does not start with `//`, and a secret comes from `{{ file = \"<path>\" }}` or `{{ command = \"<command>\" }}`")),
        ] {
            assert_eq!(mistakes(&user(config)), [format!("config.toml:2 {expected}")]);
        }
        assert_eq!(
            mistakes(&user("services.github.key_created = 2026-01-31")),
            <[&str; 0]>::default()
        );
        let files = FakeFiles::default().with(FILE, "version = 1.0\n");
        assert_eq!(
            mistakes(&files),
            ["config.toml:1 the value of `version` is wrong: it must be an integer, `1`"]
        );
        let service = DEMO.replace("status = 200", "status = 200.0");
        let files = user("[services.demo]\nurl = \"https://demo.example\"")
            .with(&format!("{FOLDER}/services/demo.toml"), service);
        assert_eq!(
            mistakes(&files),
            ["services/demo.toml:4 the value of `test.status` is wrong: it must be an integer"]
        );
    }

    #[test]
    fn a_catalog_file_that_does_not_read_counts_only_in_use() {
        let home = tempfile::tempdir().expect("a folder");
        let folder = home.path().join("agents-bunker");
        // A folder does not read as a file.
        std::fs::create_dir_all(folder.join("tools/mine.toml")).expect("a folder");
        for (tools, is_valid) in [("[]", true), ("[\"mine\"]", false)] {
            let text = format!("version = 1\ntools = {tools}\n");
            std::fs::write(folder.join("config.toml"), text).expect("a file");
            let context = Context {
                files: &HostFiles,
                git: &FakeGit(None),
                variable: &|_| None,
                file: folder.join("config.toml"),
                folder: folder.clone(),
                file_is_named: false,
            };
            assert_eq!(load(&context).is_ok(), is_valid, "{tools}");
        }
    }

    #[test]
    fn another_format_is_an_error() {
        let files = FakeFiles::default().with(FILE, "version = 2\n");
        assert_eq!(
            mistakes(&files),
            ["config.toml:1 the value of `version` is wrong: it must be an integer, `1`"]
        );
        let files = FakeFiles::default().with(FILE, "tools = []\n");
        assert_eq!(
            mistakes(&files),
            ["config.toml the key `version` is missing"]
        );
    }

    /// VERIFIES tools:listed-tool-opens-in-each-session
    #[test]
    fn a_path_in_a_variable_of_a_tool_is_filled_in() {
        let files = user("tools = [\"a\"]").with(
            &format!("{FOLDER}/tools/a.toml"),
            "version = 1\ndescription = \"A tool\"\nkind = \"tool\"\n\
             env = { A = \"~/a\", B = \"$XDG_CACHE_HOME/b\", C = \"$NOT_SET/c\", D = \"a $B ~/c\" }\n",
        );
        let loaded = load_files(&files, false).expect("a valid configuration");
        let env = loaded.used.tools["a"].env.iter();
        let env: Vec<_> = env.map(|(name, value)| (&**name, &**value)).collect();
        let expected = [
            ("A", "/home/user/a"),
            ("B", "/home/user/.cache/b"),
            ("D", "a $B ~/c"),
        ];
        assert_eq!(env, expected);
    }

    /// VERIFIES jail:configuration-sets-variables
    #[test]
    fn two_values_of_one_variable_name_both_files() {
        // The values count as the session gets them.
        for (one, two, count) in [
            ("same", "same", 0),
            ("same", "other", 1),
            ("~/a", "$HOME/a", 0),
            ("same", "$NOT_SET/a", 0),
        ] {
            let tool = |value: &str| {
                format!(
                    "version = 1\ndescription = \"A tool\"\nkind = \"tool\"\nenv = {{ A = {value:?} }}\n"
                )
            };
            let files = user("tools = [\"one\", \"two\"]")
                .with(&format!("{FOLDER}/tools/one.toml"), tool(one))
                .with(&format!("{FOLDER}/tools/two.toml"), tool(two));
            let message = "config.toml:2 `tools/one` and `tools/two` set the variable `A` to different values";
            assert_eq!(mistakes(&files), vec![message; count]);
        }
    }

    /// VERIFIES jail:configuration-sets-variables
    #[test]
    fn two_services_with_one_file_have_different_addresses() {
        let one = "[services.one]\ntemplate = \"demo\"\nurl = \"http://a\"\n";
        let two = "[services.\"b c\"]\ntemplate = \"demo\"\nurl = \"http://a\"\nport = 20002\n";
        let message = "config.toml:2 `services.\"b c\"` and `services.one` set the variable `A` to different values. A service with `client_settings = false` sets none";
        for (value, more, expected) in [
            ("{gateway_url}", "", vec![message]),
            ("{gateway_host}", "client_settings = false\n", vec![]),
            ("same", "", vec![]),
        ] {
            let file = format!("{DEMO}session.env.A = {value:?}\n");
            let files = user(&format!("{one}{more}{two}"));
            let files = files.with(&format!("{FOLDER}/services/demo.toml"), file);
            assert_eq!(mistakes(&files), expected, "{value}");
        }
    }

    /// VERIFIES services:one-service-sets-the-client
    #[test]
    fn two_services_give_one_value_to_what_they_share() {
        let file = |path: &str, text: &str| {
            format!("session.files = [{{ path = {path:?}, content = {text:?} }}]\n")
        };
        let env = |text: &str| format!("session.env.A = {text:?}\n");
        let git_at = |key: &str, text: &str| format!("git.config.{key:?} = {text:?}\n");
        let git = |text: &str| git_at("a.b", text);
        let (tilde, variable) = ("~/.config/demo/a", "$XDG_CONFIG_HOME/demo/a");
        let at_home = "client file `/home/user/.config/demo/a`";
        let mut wrong = Vec::new();
        // The two files, the value of the variable, and what the services share.
        for (one, two, config, shared) in [
            (env("same"), env("same"), None, None),
            (env("one"), env("two"), None, Some("variable `A`")),
            (git("same"), git("same"), None, None),
            (git("one"), git("two"), None, Some("git setting `a.b`")),
            // Git reads only the middle of a key with its capitals.
            (
                git("one"),
                git_at("A.B", "two"),
                None,
                Some("git setting `a.b`"),
            ),
            (
                git_at("a.X.y.b", "one"),
                git_at("A.X.y.B", "two"),
                None,
                Some("git setting `a.X.y.b`"),
            ),
            (git_at("a.X.b", "one"), git_at("a.x.b", "two"), None, None),
            (file(tilde, "same"), file(tilde, "same"), None, None),
            (file(tilde, "one"), file(tilde, "two"), None, Some(at_home)),
            (
                file(tilde, "one"),
                file("~/.config/demo/b", "two"),
                None,
                None,
            ),
            // The values count as the session gets them.
            (
                file(tilde, "{gateway_host}"),
                file(tilde, "{gateway_host}"),
                None,
                Some(at_home),
            ),
            (
                file(tilde, "one"),
                file(variable, "two"),
                Some("/home/user/.config"),
                Some(at_home),
            ),
            (
                file(tilde, "one"),
                file(variable, "two"),
                None,
                Some(at_home),
            ),
            (
                file(tilde, "one"),
                file(variable, "two"),
                Some("/other"),
                None,
            ),
        ] {
            for more in ["", "client_settings = false\n"] {
                let files = user(&format!(
                    "[services.one]\nurl = \"http://a\"\n{more}\
                     [services.two]\nurl = \"http://a\"\nport = 20002\n"
                ));
                let files = files
                    .with(
                        &format!("{FOLDER}/services/one.toml"),
                        format!("{DEMO}{one}"),
                    )
                    .with(
                        &format!("{FOLDER}/services/two.toml"),
                        format!("{DEMO}{two}"),
                    );
                let context = Context {
                    variable: &|name| match name {
                        "HOME" => Some("/home/user".into()),
                        "XDG_CONFIG_HOME" => config.map(Into::into),
                        _ => None,
                    },
                    ..context(&files, false)
                };
                let found = load(&context).err().map(|it| it.problems[0].message());
                let shared = shared.filter(|_| more.is_empty());
                let expected = shared.map(|shared| {
                    format!(
                        "`services.one` and `services.two` set the {shared} to different \
                         values. A service with `client_settings = false` sets none"
                    )
                });
                if found != expected {
                    wrong.push(format!("{one}{two}{config:?} {more}: {found:?}"));
                }
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }

    #[test]
    fn a_large_files_tool_is_no_listed_tool() {
        let files = user("tools = [\"copy\"]").with(
            &format!("{FOLDER}/tools/copy.toml"),
            "version = 1\ndescription = \"A copy\"\nkind = \"large-files\"\n",
        );
        assert_eq!(
            mistakes(&files),
            ["config.toml:2 `tools` names `tools/copy`, which is not of the kind `tool`"]
        );
    }

    #[test]
    fn a_value_of_the_service_file_is_needed_for_a_renewal_only() {
        let service = format!(
            "{DEMO}url = \"https://demo.example\"\nsettings = [\"app_id\"]\n\
             credential.renew = {{ method = \"rotate\", url = \"https://demo.example\", every = \"7d\", token_field = \"token\" }}\n"
        );
        let path = format!("{FOLDER}/services/demo.toml");
        let with = |config: &str| mistakes(&user(config).with(&path, &*service));
        assert_eq!(
            with("[services.demo]\ntoken.file = \"~/a\""),
            <[&str; 0]>::default()
        );
        assert_eq!(
            with("[services.demo]\nrotate = true"),
            ["config.toml:2 the key `services.demo.settings.app_id` is missing"]
        );
        assert_eq!(
            with("[services.demo]\nrotate = true\nsettings.app_id = 1"),
            <[&str; 0]>::default()
        );
    }

    /// VERIFIES catalog:broken-entry-is-named
    #[test]
    fn a_broken_file_of_the_catalog_counts_only_where_it_is_in_use() {
        let path = format!("{FOLDER}/services/demo.toml");
        let broken = DEMO.replace(
            "rules = []\n",
            "\n[[rules]]\naction = \"read\"\nmethods = [\"GET\"]\npath = \"/**\"\n",
        );
        let unused = user("").with(&path, &*broken);
        assert_eq!(mistakes(&unused), <[&str; 0]>::default());

        let used = user("[services.demo]\nurl = \"https://demo.example\"").with(&path, &*broken);
        assert_eq!(
            mistakes(&used),
            ["services/demo.toml:7 the key `rules.reason` is missing"]
        );
    }

    #[test]
    fn each_mistake_of_a_catalog_file_is_named() {
        let agent = |more: &str| {
            format!("version = 1\ndescription = \"An agent\"\ncommand = \"a\"\n{more}\n")
        };
        for (kind, text, expected) in [
            (
                "agents",
                agent("extends = \"nope\""),
                "agents/a.toml:4 `extends` names the catalog file `agents/nope`, which does not exist",
            ),
            (
                "agents",
                agent("extends = \"a\""),
                "agents/a.toml:4 `extends` leads back to the same file",
            ),
            (
                "agents",
                agent("login.token_env = \"A\""),
                "agents/a.toml:4 the key `login.pipe_env` is missing",
            ),
            (
                "agents",
                agent("session.folders.\"A=B\" = \"home\""),
                "agents/a.toml:4 the last part of `session.folders.\"A=B\"` must be a variable name with no `=`",
            ),
            (
                "agents",
                agent("env.\"A=B\" = \"1\""),
                "agents/a.toml:4 the last part of `env.\"A=B\"` must be a variable name with no `=`",
            ),
            (
                "services",
                format!("{DEMO}session.env.\"A=B\" = \"1\"\n"),
                "services/a.toml:7 the last part of `session.env.\"A=B\"` must be a variable name with no `=`",
            ),
            (
                "services",
                format!("{DEMO}session.env.A = \"{{gateway_socket}}\"\n"),
                "services/a.toml:7 the value of `session.env.A` is wrong: it must be a text with no `{gateway_socket}` and no `{settings.<key>}`, which this version does not fill in, so take it out, or write the value itself",
            ),
            (
                "services",
                format!("{DEMO}[[session.files]]\npath = \"~/a\"\ncontent = \"a {{settings.b}}\"\n"),
                "services/a.toml:9 the value of `session.files.content` is wrong: it must be a text with no `{gateway_socket}` and no `{settings.<key>}`, which this version does not fill in, so take it out, or write the value itself",
            ),
            (
                "tools",
                "version = 1\ndescription = \"A tool\"\nkind = \"tool\"\nenv.\"A=B\" = \"1\"\n"
                    .to_owned(),
                "tools/a.toml:4 the last part of `env.\"A=B\"` must be a variable name with no `=`",
            ),
            (
                "services",
                DEMO.replace(
                    "rules = []\n",
                    "rules = [{ action = \"write\", methods = [\"*\"], path = \"/**\", reason = \"A change\" }]\n",
                ),
                "services/a.toml:6 `rules.action` names no action of the file",
            ),
            (
                "services",
                DEMO.replace(
                    "rules = []\n",
                    "rules = [{ action = \"never\", methods = [\"get\"], path = \"/**\", reason = \"A change\" }]\n",
                ),
                "services/a.toml:6 the value of `rules.methods` is wrong: it must be a list of HTTP methods in capitals, or `[\"*\"]`",
            ),
            (
                "services",
                DEMO.replace(
                    "rules = []\n",
                    "rules = [{ action = \"never\", methods = [], path = \"/**\", reason = \"A change\" }]\n",
                ),
                "services/a.toml:6 the value of `rules.methods` is wrong: it must be a list of HTTP methods in capitals, or `[\"*\"]`",
            ),
            (
                "services",
                DEMO.replace(
                    "rules = []\n",
                    "rules = [{ action = \"never\", methods = [\"\"], path = \"/**\", reason = \"A change\" }]\n",
                ),
                "services/a.toml:6 the value of `rules.methods` is wrong: it must be a list of HTTP methods in capitals, or `[\"*\"]`",
            ),
            (
                "services",
                DEMO.replace(
                    "rules = []\n",
                    "rules = [{ action = \"never\", methods = [\"GET\", \"*\"], path = \"/**\", reason = \"A change\" }]\n",
                ),
                "services/a.toml:6 the value of `rules.methods` is wrong: it must be a list of HTTP methods in capitals, or `[\"*\"]`",
            ),
            (
                "services",
                DEMO.replace(
                    "rules = []\n",
                    "rules = [{ action = \"never\", methods = [\"GET\"], path = \"/{name}\", reason = \"A change\" }]\n",
                ),
                "services/a.toml:6 the value of `rules.path` is wrong: it must be a path pattern that starts with `/`, with no `{` and no `}` except in `{project}` and in `{id}`, where `{project}` can stand only one time",
            ),
            (
                "services",
                DEMO.replace("method = \"GET\"", "method = \"get\""),
                "services/a.toml:4 the value of `test.method` is wrong: it must be an HTTP method in capitals",
            ),
            (
                "services",
                DEMO.replace(
                    "rules = []\n",
                    "rules = [{ action = \"read\", methods = [\"GET\"], path = \"/{id}\", reason = \"A read\", \
                    project = { lookup = { method = \"Get\", path = \"/\", body = \"\", field = \"a\" } } }]\n",
                ),
                "services/a.toml:6 the value of `rules.project.lookup.method` is wrong: it must be an HTTP method in capitals",
            ),
            (
                "services",
                format!("{DEMO}hosts.\"b.example\" = \"/b\"\n"),
                "services/a.toml:7 `hosts` counts only with a socket",
            ),
            (
                "services",
                format!("{DEMO}socket = false\nhosts = {{}}\n"),
                "services/a.toml:8 `hosts` counts only with a socket",
            ),
            (
                "services",
                DEMO.replace(
                    "rules = []\n",
                    "rules = [{ action = \"read\", methods = [\"GET\"], path = \"/**\", reason = \"A read\", headers = {} }]\n",
                ),
                "services/a.toml:6 unknown key `rules.headers`",
            ),
            (
                "services",
                format!("{DEMO}commands.create = \"create\"\n"),
                "services/a.toml:7 `commands.create` names no action of the file",
            ),
        ] {
            let config = match kind {
                "services" => "[services.a]\nurl = \"https://a.example\"".to_owned(),
                kind => format!("{kind} = [\"a\"]"),
            };
            let files = user(&config).with(&format!("{FOLDER}/{kind}/a.toml"), text);
            assert_eq!(mistakes(&files), [expected]);
        }
    }

    /// VERIFIES agents:sessions-have-a-folder-of-their-own
    /// VERIFIES catalog:broken-entry-is-named
    #[test]
    fn a_folder_of_the_sessions_has_a_plain_name() {
        for (value, is_wrong) in [
            ("data", false),
            ("a.b", false),
            ("home/sub", true),
            ("~/a", true),
            ("/a", true),
            ("$A", true),
            ("$", true),
            ("..", true),
            ("../b/data", true),
            (".", true),
            ("", true),
        ] {
            let text = format!(
                "version = 1\ndescription = \"An agent\"\ncommand = \"a\"\nsession.folders.A = {value:?}\n"
            );
            // Nobody uses the file.
            let found = mistakes(&user("").with(&format!("{FOLDER}/agents/a.toml"), text));
            assert_eq!(found.len(), usize::from(is_wrong), "{value}: {found:?}");
            for part in [
                "agents/a.toml:4 the value of `session.folders.A` is wrong",
                "extends the shipped one",
                "set the variable",
                "a line of `write`",
            ] {
                assert!(found.iter().all(|it| it.contains(part)), "{found:?}");
            }
        }
    }

    #[test]
    fn agents_that_extend_each_other_are_an_error() {
        let agent = |other: &str| {
            format!(
                "version = 1\ndescription = \"An agent\"\ncommand = \"a\"\nextends = \"{other}\"\n"
            )
        };
        let files = user("agents = [\"a\"]")
            .with(&format!("{FOLDER}/agents/a.toml"), agent("b"))
            .with(&format!("{FOLDER}/agents/b.toml"), agent("a"));
        assert_eq!(
            mistakes(&files),
            [
                "agents/a.toml:4 `extends` leads back to the same file",
                "agents/b.toml:4 `extends` leads back to the same file",
            ]
        );
    }

    /// VERIFIES agents:agent-file-extends-another
    #[test]
    fn a_required_field_comes_from_either_file() {
        const DESCRIPTION: &str = "description = \"An agent\"\n";
        const COMMAND: &str = "command = \"a\"\n";
        const TOKEN: &str = "login.token_env = \"A\"\n";
        const PIPE: &str = "login.pipe_env = \"B\"\n";
        for (own, other, missing) in [
            ([DESCRIPTION, COMMAND].concat(), String::new(), &[][..]),
            (String::new(), [DESCRIPTION, COMMAND].concat(), &[]),
            (
                COMMAND.to_owned(),
                [DESCRIPTION, TOKEN].concat(),
                &["login.pipe_env"],
            ),
            ([PIPE, COMMAND].concat(), [DESCRIPTION, TOKEN].concat(), &[]),
            ([TOKEN, COMMAND].concat(), [DESCRIPTION, PIPE].concat(), &[]),
            (String::new(), String::new(), &["command", "description"]),
        ] {
            let own = format!("version = 1\nextends = \"b\"\n{own}");
            let files = user("agents = [\"a\"]")
                .with(&format!("{FOLDER}/agents/a.toml"), own)
                .with(
                    &format!("{FOLDER}/agents/b.toml"),
                    format!("version = 1\n{other}"),
                );
            let expected: Vec<_> = missing
                .iter()
                .map(|key| format!("agents/a.toml the key `{key}` is missing"))
                .collect();
            assert_eq!(mistakes(&files), expected, "{other}");
        }
    }

    #[test]
    fn a_configuration_uses_the_files_that_it_names() {
        let files = user(
            "agents = [\"claude\", \"codex\", \"pi\", \"opencode\"]\ntools = [\"cargo\", \"direnv\", \"just\", \"nix\", \"prek\", \"uv\"]\n\
             projects.\"~/a\".large_files.tool = \"git-annex\"\nprojects.\"~/b\".large_files.tool = \"rclone\"\n[services.github]\n[services.web]\ntemplate = \"firecrawl\"\n\
             [services.box]\ntemplate = \"storage\"\nremote = \"cloud:\"\n[services.jira]\nurl = \"https://jira.example\"\n[services.git]\nurl = \"https://git.example\"",
        );
        let loaded = load_files(&files, false).expect("a valid configuration");
        // Each shipped file is in use, so each one is valid.
        for (kind, name, _) in loaded.catalog.iter() {
            assert!(loaded.used.holds(kind, name), "{kind:?} {name}");
        }
        let loaded = load_files(&user(""), false).expect("a valid configuration");
        assert!(!loaded.used.holds(Kind::Tools, "uv"));
        assert!(loaded.used.holds(Kind::Checks, "credentials"));
    }

    /// VERIFIES catalog:every-entry-is-a-readable-file
    #[test]
    fn a_copy_of_each_shipped_file_is_a_valid_file_of_the_user() {
        let mut files = user(
            "agents = [\"claude\"]\ntools = [\"uv\"]\n[services.github]\n[services.firecrawl]\n\
             [services.storage]\nremote = \"cloud:\"\n[services.jira]\nurl = \"https://jira.example\"\n[services.git]\nurl = \"https://git.example\"",
        );
        let shipped = load_files(&files, false).expect("a valid configuration");
        for (kind, name, _) in shipped.catalog.iter() {
            let copy = Catalog::for_a_copy(kind, name).expect("a shipped file");
            files = files.with(&format!("{FOLDER}/{}/{name}.toml", kind.name()), copy);
        }
        let copied = load_files(&files, false).expect("a valid configuration");
        assert!(copied.catalog.iter().all(|(.., entry)| entry.of_user));
        assert_eq!(copied.catalog.changed(), []);
    }

    /// VERIFIES catalog:update-keeps-user-files
    #[test]
    fn a_copy_of_another_shipped_file_warns() {
        let path = format!("{FOLDER}/tools/uv.toml");
        let current = Catalog::for_a_copy(Kind::Tools, "uv").expect("a shipped file");
        let old = current.replacen("shipped_checksum = \"", "shipped_checksum = \"0", 1);
        let own = Catalog::shipped(Kind::Tools, "uv").expect("a shipped file");
        for (text, expected) in [
            (old, &[(Kind::Tools, "uv")][..]),
            // The user changes their copy.
            (current + "env.A = \"1\"\n", &[]),
            (own.text, &[]),
        ] {
            let loaded = load_files(&user("").with(&path, text), false);
            assert_eq!(
                loaded.expect("a valid configuration").catalog.changed(),
                expected
            );
        }
    }

    /// A value that no message can show.
    const PLANTED: &str = "planted-walnut";

    /// The mark of each planted number and date.
    const PLANTED_DIGITS: &str = "7777";

    /// The TOML text of a value of any type, with a planted mark in each part.
    fn value() -> impl Strategy<Value = String> {
        let leaf = prop::sample::select(vec![
            format!("\"{PLANTED}\""),
            format!("\"https://{PLANTED}@host.example\""),
            format!("\":webdav,pass={PLANTED}:\""),
            format!("\"\"\"line\n{PLANTED}\"\"\""),
            "77777777".to_owned(),
            "-77777777".to_owned(),
            "77777777777777777777777777777".to_owned(),
            "-77777777777777777777777777777".to_owned(),
            // The same number as above.
            "0xfb504515e358bd2bd1c71c71".to_owned(),
            "7777.0".to_owned(),
            "7777e99".to_owned(),
            "7777-07-07".to_owned(),
            "7777-07-07T07:07:07Z".to_owned(),
            "true".to_owned(),
        ]);
        leaf.prop_recursive(2, 6, 3, |inner| {
            prop_oneof![
                prop::collection::vec(inner.clone(), 0..3)
                    .prop_map(|list| format!("[{}]", list.join(", "))),
                prop::collection::btree_map("file|command|allow|path|[a-c]", inner, 0..3).prop_map(
                    |table| {
                        let pairs = table.iter().map(|(key, value)| format!("{key} = {value}"));
                        format!("{{ {} }}", pairs.collect::<Vec<_>>().join(", "))
                    }
                ),
            ]
        })
    }

    /// The text of a message with no wrong path of a client file, which it can quote.
    fn text_beside_a_path(key: &str, mut problem: Problem) -> String {
        let is_path = key == "session_files" && problem.key.0.last().is_some_and(|it| it == "path");
        if let (true, Fault::Wrong { value, .. }) = (is_path, &mut problem.fault) {
            *value = None;
        }
        format!("{} {}", problem.message(), problem.next())
    }

    /// VERIFIES config:unknown-key-is-an-error
    #[test]
    fn a_message_quotes_only_the_path_of_a_client_file() {
        let load = |text: String| {
            let files = user("tools = [\"a\"]").with(&format!("{FOLDER}/tools/a.toml"), text);
            load_files(&files, false).expect_err("a mistake")
        };
        let quotes = |problem: &Problem| problem.message().contains(PLANTED);
        let entry = format!("{{ path = \"{PLANTED}\", content = [\"{PLANTED}\"] }}");
        let problems = load(format!("session_files = [{entry}]\n"));
        assert_eq!(problems.iter().filter(|it| quotes(it)).count(), 1);
        for problem in problems {
            assert!(!shows_a_value(&text_beside_a_path(
                "session_files",
                problem
            )));
        }
        // The same names in another key get no quote.
        let problems = load(format!("git_config = [{entry}]\n"));
        assert!(!problems.iter().any(quotes), "{problems:?}");
    }

    fn shows_a_value(text: &str) -> bool {
        text.contains(PLANTED) || text.contains(PLANTED_DIGITS) || text.contains("fb4f")
    }

    /// The keys whose wrong value no message can show.
    fn private_key() -> impl Strategy<Value = &'static str> {
        prop::sample::select(vec![
            "services.github.token",
            "services.github.signing_key",
            "services.github.key",
            "services.github.url",
            "services.github.port",
            "services.github.push_help",
            "services.github.remote",
            "services.github.key_created",
            "services.github.settings",
            "services.github.settings.app_id",
            "services.github.allow",
            "services.github.allow.merge",
            "services.github.nope",
            "services.github",
            "jail.env",
            "jail.env.A",
            "jail.remove_env",
            "projects.\"~/foo\".env.A",
            "version",
            "nope",
        ])
    }

    /// The keys of catalog files whose wrong value no message can show.
    fn catalog_key() -> impl Strategy<Value = (&'static str, &'static str)> {
        prop::sample::select(vec![
            ("services", "version"),
            ("services", "description"),
            ("services", "shipped_checksum"),
            ("services", "port"),
            ("services", "url"),
            ("services", "local_host"),
            ("services", "socket"),
            ("services", "upstreams"),
            ("services", "credential"),
            ("services", "credential.form"),
            ("services", "credential.renew"),
            ("services", "credential.renew.method"),
            ("services", "actions"),
            ("services", "actions.read"),
            ("services", "rules"),
            ("services", "session.env.A"),
            ("services", "test"),
            ("services", "test.status"),
            ("services", "nope"),
            ("tools", "kind"),
            ("tools", "session_files"),
            ("tools", "env.A"),
            ("tools", "git_config"),
            ("agents", "command"),
            ("agents", "args"),
            ("agents", "env"),
            ("agents", "login"),
            ("agents", "login.token_env"),
        ])
    }

    proptest! {
        #[test]
        fn a_message_never_shows_a_private_value(key in private_key(), value in value()) {
            let version = if key == "version" { "" } else { "version = 1\n" };
            let config = format!("{version}{key} = {value}\n");
            let files = FakeFiles::default().with(FILE, config);
            if let Err(problems) = load_files(&files, false) {
                prop_assert!(!problems.is_empty());
                for problem in problems {
                    // The schema names each mistake that `serde` finds.
                    prop_assert_ne!(&problem.fault, &Fault::Refused);
                    let text = format!("{} {} {}", problem.place(), problem.message(), problem.next());
                    prop_assert!(!shows_a_value(&text), "{text}");
                    prop_assert!(!text.contains(char::is_control), "{text}");
                }
            }
        }

        #[test]
        fn a_message_about_a_catalog_file_never_shows_a_private_value((kind, key) in catalog_key(), value in value()) {
            let text = format!("{key} = {value}\n");
            let config = match kind {
                "services" => "[services.a]\nurl = \"https://a.example\"".to_owned(),
                kind => format!("{kind} = [\"a\"]"),
            };
            let files = user(&config).with(&format!("{FOLDER}/{kind}/a.toml"), text);
            // The file lacks its other keys, so it always has a mistake.
            let problems = load_files(&files, false).expect_err("a mistake");
            for problem in problems {
                prop_assert_ne!(&problem.fault, &Fault::Refused);
                let text = text_beside_a_path(key, problem);
                prop_assert!(!shows_a_value(&text), "{text}");
            }
        }

        #[test]
        fn a_broken_text_never_shows_a_value(at in 0..200_usize, junk in "[\\[\\]\"'={},.\n #a\\\\]{1,3}") {
            let mut config = format!(
                "version = 1\n[services.github]\ntoken = \"{PLANTED}\"\nurl = '{PLANTED}'\nsettings = {{ a = \"\"\"{PLANTED}\"\"\" }}\n"
            );
            // A cut through the planted text leaves only a part of it.
            let at = at.min(config.len());
            config.insert_str(at, &junk);
            for problem in load_files(&FakeFiles::default().with(FILE, config), false).err().unwrap_or_default() {
                let text = problem.message() + &problem.next();
                prop_assert!(!text.contains("planted") && !text.contains("walnut"), "{text}");
            }
        }

        #[test]
        fn a_random_file_never_stops_the_program(
            bytes in prop::collection::vec(any::<u8>(), 0..60),
            text in "(version = 1\n)?[a-z.\\[\\]{}=\"', \n0-9-]{0,60}",
        ) {
            for content in [bytes, text.into_bytes()] {
                let _ = load_files(&FakeFiles::default().with(FILE, content.clone()), false);
                let used = user("tools = [\"a\"]").with(&format!("{FOLDER}/tools/a.toml"), content);
                let _ = load_files(&used, false);
            }
        }
    }
}
