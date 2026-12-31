//! The agents of a session, and the token of the one that starts.

use std::collections::BTreeSet;
use std::ffi::OsString;
use std::path::Path;

use super::{end_of, own_folders, shown};
use crate::adapters::bubblewrap::{Token, Variables};
use crate::adapters::secret;
use crate::catalog::check::Agent;
use crate::catalog::entries::{Catalog, Kind};
use crate::config::types::SecretSource;
use crate::config::values::Values;
use crate::context::{Context, JAIL};
use crate::domain::key::printable;
use crate::error::AppError;
use crate::services::folders::Folders;
use crate::services::lists::place;
use crate::services::load::Loaded;

/// The name of the agent file for a command. Among several files for it, the one
/// with the name of the command counts.
/// SATISFIES agents:profile-is-chosen-by-name-or-command
pub(super) fn agent_of(
    catalog: &Catalog,
    profile: Option<&str>,
    command: &[OsString],
) -> Result<Option<String>, AppError> {
    if let Some(name) = profile {
        return match catalog.get(Kind::Agents, name) {
            Some(_) => Ok(Some(name.to_owned())),
            None => Err(AppError::UnknownEntry(printable(&format!("agents/{name}")))),
        };
    }
    let name = command.first().and_then(|name| Path::new(name).file_name());
    let Some(command) = name.and_then(|name| name.to_str()) else {
        return Ok(None);
    };
    let files = catalog.iter().filter(|(kind, name, _)| {
        // A file that names no command is broken. Its own name then counts, so
        // that the start tells the mistake.
        *kind == Kind::Agents && catalog.command_of(name).as_deref().unwrap_or(name) == command
    });
    let names: Vec<&str> = files.map(|(_, name, _)| name).collect();
    match &names[..] {
        [] => Ok(None),
        [name] => Ok(Some((*name).to_owned())),
        _ if names.contains(&command) => Ok(Some(command.to_owned())),
        _ => {
            let files = names
                .iter()
                .map(|name| printable(&format!("agents/{name}")));
            let files: Vec<String> = files.collect();
            Err(AppError::Refused {
                message: format!("the files {} name the same command", files.join(" and ")),
                next: "name one of them with `--profile`".to_owned(),
            })
        }
    }
}

/// The agents whose files are in use.
pub(super) struct Agents<'a> {
    /// The agent of the command.
    pub(super) started: Option<Agent<'a>>,
    /// Each agent of the configuration.
    listed: Vec<Agent<'a>>,
    /// The name of each one that gets a login token from a variable.
    pub(super) with_token: BTreeSet<&'a str>,
}

impl<'a> Agents<'a> {
    pub(super) fn new(loaded: &'a Loaded, started: Option<&'a str>) -> Self {
        let listed = loaded.config.agents.iter();
        Self {
            started: started.map(|name| loaded.used.agent(name)),
            listed: listed.map(|name| loaded.used.agent(name)).collect(),
            with_token: BTreeSet::new(),
        }
    }

    /// Each agent, the one of the command first.
    pub(super) fn all(&self) -> impl Iterator<Item = &Agent<'a>> {
        self.started.iter().chain(&self.listed)
    }

    /// Finds each agent that gets a login token from the caller or from a file in use.
    /// SATISFIES agents:token-variable-is-handed-over
    pub(super) fn find_tokens(&mut self, context: &Context<'_>, loaded: &Loaded, values: &Values) {
        let removed = &loaded.config.jail.remove_env;
        let own = self.variables(values, &Folders::default());
        let has_token = |name: &str| {
            let of_caller = (context.variable)(name);
            let of_caller = of_caller.filter(|_| !removed.iter().any(|it| it.as_str() == name));
            let mut all = values
                .of_variable(name)
                .map(OsString::from)
                .chain(own.get(&OsString::from(name)).cloned())
                .chain(of_caller);
            all.any(|it| !it.is_empty())
        };
        let agents = self
            .all()
            .filter(|it| it.token_env().is_some_and(has_token));
        self.with_token = agents.map(Agent::name).collect();
    }

    /// The command with the arguments of its agent file.
    /// SATISFIES agents:arguments-reach-the-command-unchanged
    pub(super) fn command(
        &self,
        context: &Context<'_>,
        command: &[OsString],
    ) -> Result<Vec<OsString>, AppError> {
        let (name, arguments) = command.split_at(command.len().min(1));
        let mut own: Vec<String> = self.started.iter().flat_map(Agent::args).cloned().collect();
        let files = self.started.iter().flat_map(Agent::files);
        let mut wrong = String::new();
        // Another program can read these characters in another way.
        let is_wrong = |it: char| it.is_control() || "\"'\\*?[]{}".contains(it);
        for name in files.flat_map(|(_, file)| file.session.folders.keys()) {
            let folder = context.path(&format!("${name}")).unwrap_or_default();
            let folder = end_of(context, &folder);
            match folder.to_str() {
                Some(path) if path.starts_with('/') && !path.contains(is_wrong) => own
                    .iter_mut()
                    .for_each(|it| *it = it.replace(&format!("{{${name}}}"), path)),
                _ => wrong = format!(" {}", shown(&folder)),
            }
        }
        let mut files = self.started.iter().flat_map(Agent::files);
        if let (true, Some((file, _))) = (own.iter().any(|it| it.contains("{$")), files.next()) {
            return Err(AppError::Refused {
                message: format!(
                    "`args` of agents/{}.toml names no folder of the sessions, or one whose \
                     path{wrong} holds a quote, a control character, or one of `\\*?[]{{}}`",
                    printable(file)
                ),
                next: "correct the name, or set XDG_DATA_HOME to another path".to_owned(),
            });
        }
        let mut all = name.to_vec();
        all.extend(own.into_iter().map(OsString::from));
        all.extend_from_slice(arguments);
        Ok(all)
    }

    /// The variables of the agent file and of the folders of the sessions. The configuration
    /// wins over both, and no file changes the mark of the jail.
    /// SATISFIES jail:two-marks-prove-the-jail
    pub(super) fn variables(&self, values: &Values, folders: &Folders) -> Variables {
        let is_set = |name: &str| name == JAIL || values.of_variable(name).next().is_some();
        let own = self.started.iter().flat_map(Agent::env);
        let own = own.map(|(name, value)| (name.into(), value.into()));
        own.chain(folders.variables.clone())
            .filter(|(name, _): &(OsString, OsString)| !name.to_str().is_some_and(is_set))
            .collect()
    }

    /// Reads the login token of the command from its key, where no variable gives one.
    /// SATISFIES tokens:agent-login-has-a-source
    pub(super) fn read_source(
        &self,
        context: &Context<'_>,
        loaded: &Loaded,
    ) -> Result<Option<OsString>, AppError> {
        let without = |it: &&Agent<'_>| !self.with_token.contains(it.name());
        let Some(agent) = self.started.as_ref().filter(without) else {
            return Ok(None);
        };
        // Where a folder of the program stops the start, no command for a token runs.
        own_folders(context, loaded)?;
        let name = agent.name();
        let (kind, text, found) = match loaded.config.logins.get(name) {
            None => return Ok(None),
            Some(SecretSource::Command(text)) => ("command", &**text, secret::of_command(text)),
            Some(SecretSource::File(text)) => {
                let unset = "a variable in its path is not set or empty";
                let text = text.as_str();
                let path = place(context, text)?;
                let path = path.ok_or_else(|| secret::Failure::Nothing(unset.to_owned()));
                ("file", text, path.and_then(|it| secret::of_file(&it)))
            }
        };
        let (name, text) = (printable(name), printable(text));
        let start = format!("the agent {name} does not start: `logins.{name}` names the {kind}");
        let step = agent.token_step().unwrap_or("read the guide of the agent");
        found.map(Some).map_err(|why| match why {
            secret::Failure::Open(next) => AppError::Refused {
                message: format!("{start} {text}, and another user can read or change it"),
                next,
            },
            secret::Failure::Nothing(why) => AppError::Jail {
                message: format!("{start} {text}, but {why}"),
                next: format!("correct the source, or get a new token: {step}"),
            },
        })
    }

    /// Takes the login token of the command out of the variables, and returns it. The source
    /// counts where the variable has no value.
    /// SATISFIES agents:token-variable-is-handed-over
    pub(super) fn take_token(
        &self,
        variables: &mut Variables,
        of_source: Option<OsString>,
    ) -> Option<Token> {
        let started = self.started.as_ref()?;
        let value = variables.remove(&OsString::from(started.token_env()?));
        let value = value.filter(|it| !it.is_empty()).or(of_source)?;
        let variable = started.pipe_env().filter(|name| *name != JAIL)?.to_owned();
        Some(Token { variable, value })
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;

    use super::*;
    use crate::adapters::files::HostFiles;
    use crate::adapters::git::fake::FakeGit;
    use crate::services::load::load;
    use crate::services::session::fake::{
        CLIENTS, FOLDER, FOO, Home, TOOL, start_command, user, with_agent,
    };
    use crate::services::session::inside;

    /// VERIFIES agents:profile-is-chosen-by-name-or-command
    /// VERIFIES agents:arguments-reach-the-command-unchanged
    #[test]
    fn a_file_is_chosen_by_its_name_or_by_its_command() {
        let file = |command: &str, argument: &str| {
            format!("command = {command:?}\nargs = [{argument:?}]\n")
        };
        // An own folder of the caller, so that no start creates one.
        let caller = [("CLAUDE_SECURESTORAGE_CONFIG_DIR", "/h/login")];
        let files = user("jail.write = [\"~/login/\"]\n").with("/h/login/file", "");
        let files = with_agent(files, "a", &file("one", "-a"));
        let files = with_agent(files, "b", &file("two", "-b"));
        let files = with_agent(files, "c", &file("two", "-c"));
        // The file with the name of the command wins, whoever wrote it.
        let files = with_agent(files, "d", &file("claude", "-d"));
        let files = files.with("/h/.claude/history.jsonl", "");
        let files = with_agent(files, "three", &file("three", "-3"));
        let files = with_agent(files, "e", &file("three", "-e"));
        // This file has the name of a command and names another one.
        let files = with_agent(files, "four", &file("five", "-4"));
        let files = with_agent(files, "f", &file("four", "-f"));
        // This file has the command of the one that it extends.
        let more = "version = 1\nextends = \"a\"\nargs = [\"-m\"]\n".to_owned();
        let files = files.with(&format!("{FOLDER}/agents/more.toml"), more);
        let files = with_agent(files, "one", &file("one", "-1"));
        for (profile, command, expected) in [
            (None, vec!["more"], Ok(vec!["more"])),
            (Some("more"), vec!["one"], Ok(vec!["one", "-a", "-m"])),
            (
                None,
                vec!["one", "--", "-x"],
                Ok(vec!["one", "-1", "--", "-x"]),
            ),
            (None, vec!["/bin/one"], Ok(vec!["/bin/one", "-1"])),
            (None, vec!["other", "one"], Ok(vec!["other", "one"])),
            (None, vec!["claude"], Ok(vec!["claude"])),
            (Some("d"), vec!["claude"], Ok(vec!["claude", "-d"])),
            (None, vec!["three"], Ok(vec!["three", "-3"])),
            (None, vec!["four"], Ok(vec!["four", "-f"])),
            (Some("c"), vec!["two"], Ok(vec!["two", "-c"])),
            (Some("a"), vec!["other"], Ok(vec!["other", "-a"])),
            (None, vec!["two"], Err((78, "--profile"))),
            (Some("none"), vec!["one"], Err((64, "catalog list"))),
        ] {
            match (
                start_command(&files, FOO, &caller, profile, &command),
                expected,
            ) {
                (Ok(given), Ok(expected)) => assert_eq!(given.command, expected),
                (Err(why), Err((code, next))) => {
                    assert_eq!(why.exit().code(), code, "{why}");
                    let names = why.to_string();
                    assert!(code == 64 || names.contains("agents/b and agents/c"));
                    assert!(why.next().contains(next), "{why}");
                }
                (result, _) => panic!("{command:?}: {:?}", result.map(|given| given.command)),
            }
        }
    }

    /// VERIFIES agents:agent-file-extends-another
    #[test]
    fn a_file_adds_to_the_one_that_it_extends() {
        let base = "command = \"base\"\nargs = [\"-1\"]\nenv = { A = \"base\", B = \"base\" }\n";
        let files = with_agent(user("[jail.env]\nC = \"configured\"\n"), "base", base);
        let child = "extends = \"base\"\ncommand = \"child\"\nargs = [\"-2\"]\n\
            env = { B = \"child\", C = \"child\" }\n";
        let files = with_agent(files, "child", child);
        let given = start_command(&files, FOO, &[("A", "caller")], None, &["child", "x"]);
        let given = given.expect("a start");
        assert_eq!(given.command, ["child", "-1", "-2", "x"]);
        for (name, value) in [("A", "base"), ("B", "child"), ("C", "configured")] {
            assert_eq!(given.variables[&OsString::from(name)], value, "{name}");
        }
    }

    /// VERIFIES jail:configuration-sets-variables
    #[test]
    fn an_agent_file_and_a_tool_file_agree_on_each_variable() {
        let tool =
            "version = 1\ndescription = \"A tool\"\nkind = \"tool\"\nenv = { A = \"one\" }\n";
        let files = user("tools = [\"tool\"]\n").with(&format!("{FOLDER}/tools/tool.toml"), tool);
        let files = with_agent(files, "base", "command = \"base\"\nenv = { A = \"two\" }\n");
        // This file corrects the value of the one that it extends.
        let child = "extends = \"base\"\ncommand = \"child\"\nenv = { A = \"one\" }\n";
        let files = with_agent(files, "child", child);
        for command in ["child", "other"] {
            let given = start_command(&files, FOO, &[], None, &[command]).expect("a start");
            assert_eq!(given.variables[&OsString::from("A")], "one", "{command}");
        }
        let why = start_command(&files, FOO, &[], None, &["base"]);
        let why = why
            .map(|given| given.command)
            .expect_err("two values")
            .to_string();
        let text = "`agents/base` and `tools/tool` set the variable `A` to different values";
        assert!(why.contains(text), "{why}");
    }

    /// VERIFIES jail:configuration-sets-variables
    #[test]
    fn an_agent_file_and_a_service_file_agree_on_each_variable() {
        let service = "version = 1\ndescription = \"A service\"\nport = 20001\n\
            url = \"http://127.0.0.1:1\"\nrules = []\nsession.env.A = \"one\"\n\
            test = { method = \"GET\", path = \"/\", status = 200 }\n\
            actions.read = { default = true, listed_only = false, covers = \"Each read\" }\n";
        let agent = "command = \"base\"\nenv = { A = \"two\" }\n";
        let start = |more: &str, command: &str| {
            let files = user(&format!("[services.demo]\n{more}"));
            let files = files.with(&format!("{FOLDER}/services/demo.toml"), service);
            let files = with_agent(files, "base", agent);
            let given = start_command(&files, FOO, &[], None, &[command]);
            given.map(|given| given.variables[&OsString::from("A")].clone())
        };
        let why = start("", "base").expect_err("two values");
        assert_eq!(why.exit().code(), 78);
        let text = "`agents/base` and `services.demo` set the variable `A` to different values";
        assert!(why.to_string().contains(text), "{why}");
        // The file of an agent counts only where the command starts it.
        assert_eq!(start("", "other").expect("a start"), "one");
        let given = start("client_settings = false\n", "base");
        assert_eq!(given.expect("a start"), "two");
    }

    /// VERIFIES jail:two-marks-prove-the-jail
    #[test]
    fn no_agent_file_changes_the_mark_of_the_jail() {
        let file = "command = \"one\"\nenv = { AGENTS_BUNKER_JAIL = \"0\", A = \"1\" }\n";
        let files = with_agent(user(""), "one", file);
        let given = start_command(&files, FOO, &[], None, &["one"]).expect("a start");
        assert_eq!(given.variables[&OsString::from(JAIL)], "1");

        let file = "command = \"tool\"\nsession.folders = { AGENTS_BUNKER_JAIL = \"own\" }\n";
        let given = Home::new("", &[("tool", file)]).start(&[], "tool");
        let given = given.expect("a start");
        assert_eq!(given.variables[&OsString::from(JAIL)], "1");

        for (token, pipe) in [(JAIL, "PIPE"), ("TOKEN", JAIL)] {
            let login = format!("token_env = {token:?}, pipe_env = {pipe:?}");
            let file = format!("command = \"one\"\nlogin = {{ {login} }}\n");
            let files = with_agent(user(""), "one", &file);
            let given = start_command(&files, FOO, &[("TOKEN", "planted")], None, &["one"]);
            let given = given.expect("a start");
            assert_eq!(given.variables[&OsString::from(JAIL)], "1");
            assert!(given.token.is_none_or(|(name, _)| name != JAIL));
        }

        // The command of a start inside the jail keeps the mark too.
        let variable = |name: &str| (name == "HOME").then(|| "/h".into());
        let git = FakeGit::default();
        let context = Context::new(&files, &git, &variable).expect("a context");
        let (_, variables) = inside(&context, None, &["one".into()]).expect("a command");
        assert_eq!(variables, Variables::from([("A".into(), "1".into())]));
    }

    /// VERIFIES agents:listed-agents-open-in-each-session
    #[test]
    fn a_listed_agent_adds_no_argument_and_no_variable() {
        let listed = "command = \"listed\"\nargs = [\"-l\"]\nenv = { L = \"1\" }\n";
        let files = with_agent(user("agents = [\"listed\"]\n"), "listed", listed);
        let started = "command = \"one\"\nargs = [\"-1\"]\nenv = { ONE = \"1\" }\n";
        let files = with_agent(files, "one", started);
        for (command, expected) in [("one", &["one", "-1"][..]), ("other", &["other"])] {
            let given = start_command(&files, FOO, &[], None, &[command]).expect("a start");
            assert_eq!(given.command, expected);
            assert!(!given.variables.contains_key(&OsString::from("L")));
        }
    }

    /// VERIFIES agents:token-variable-is-handed-over
    #[test]
    fn a_token_leaves_the_variables() {
        let login =
            "command = \"one\"\n[login]\ntoken_env = \"ONE_TOKEN\"\npipe_env = \"ONE_PIPE\"\n";
        let files = with_agent(user("agents = [\"one\"]\n"), "one", login);
        let two = "extends = \"one\"\ncommand = \"two\"\n[login]\ntoken_env = \"TWO_TOKEN\"\n";
        let files = with_agent(files, "two", two);
        let pipe = |value: &str| Some(("ONE_PIPE".to_owned(), OsString::from(value)));
        for (command, value, token) in [
            ("one", "planted", pipe("planted")),
            ("one", "", None),
            // A listed agent gets no token, and its variable leaves too.
            ("other", "planted", None),
            // The file takes the name of the pipe from the one that it extends.
            ("two", "planted", pipe("planted")),
        ] {
            let token_env = if command == "two" {
                "TWO_TOKEN"
            } else {
                "ONE_TOKEN"
            };
            let caller = [(token_env, value)];
            let given = start_command(&files, FOO, &caller, None, &[command]);
            let given = given.expect("a start");
            assert_eq!(given.token, token, "{command} {value:?}");
            let name = OsString::from(token_env);
            assert!(!given.variables.contains_key(&name), "{command} {value:?}");
        }

        // An empty value under `env` counts as not set for the command itself only.
        let empty = "ONE_TOKEN = \"\"\n";
        let env = format!("command = \"one\"\nenv = {{ {} }}\n", empty.trim());
        let of_file = login.replace("command = \"one\"\n", &env);
        let of_jail = format!("[jail.env]\n{empty}");
        let of_project = format!("[projects.\"{FOO}\".env]\n{empty}");
        for (config, file, other) in [
            (&*of_jail, login, Some("")),
            (&*of_project, login, Some("")),
            ("", &*of_file, None),
        ] {
            let files = with_agent(user(config), "one", file);
            for (command, token, variable) in
                [("one", pipe("planted"), None), ("other", None, other)]
            {
                let caller = [("ONE_TOKEN", "planted")];
                let given = start_command(&files, FOO, &caller, None, &[command]);
                let given = given.expect("a start");
                assert_eq!(given.token, token, "{command} {config:?}");
                let found = given.variables.get(&OsString::from("ONE_TOKEN"));
                assert_eq!(found, variable.map(OsString::from).as_ref());
            }
        }

        // The value of the caller leaves each other session, and the one of the
        // configuration stays, whether the agent is listed or not.
        let set = "[jail.env]\nONE_TOKEN = \"set\"\n";
        for config in ["", "agents = [\"one\"]\n"] {
            for (command, set, token, variable) in [
                ("other", "", None, None),
                ("other", set, None, Some("set")),
                ("one", set, pipe("set"), None),
            ] {
                let files = with_agent(user(&format!("{config}{set}")), "one", login);
                let caller = [("ONE_TOKEN", "planted")];
                let given = start_command(&files, FOO, &caller, None, &[command]);
                let given = given.expect("a start");
                assert_eq!(given.token, token, "{command} {config:?} {set:?}");
                let found = given.variables.get(&OsString::from("ONE_TOKEN"));
                assert_eq!(found, variable.map(OsString::from).as_ref());
            }
        }
    }

    /// VERIFIES agents:arguments-reach-the-command-unchanged
    #[test]
    fn an_argument_names_the_real_folder_of_the_sessions() {
        let start = |args: &str, disk: &str| {
            let home = Home::new("", &[("tool", &format!("args = [{args}]\n{TOOL}"))]);
            home.write(&format!("{disk}/file"), "");
            std::fs::create_dir(home.path(".local")).expect("a folder");
            symlink(home.path(disk), home.path(".local/share")).expect("a link");
            (home.start(&[], "tool"), home)
        };
        let (given, home) = start("'--deny=\"{$TOOL_HOME}\"', '$TOOL_HOME'", "a, disk");
        let real = home.text("a, disk/agents-bunker/clients/tool/own");
        let expected = [&*format!("--deny=\"{real}\""), "$TOOL_HOME"];
        assert_eq!(given.expect("a start").command[1..], expected);
        for (args, disk) in [
            ("'{$TOOL_HOME}'", "a\"b"),
            ("'{$TOOL_HOME}'", "a*b"),
            ("'{$OTHER}'", "disk"),
            ("'{$TOOL_HOME'", "disk"),
        ] {
            let refused = start(args, disk).0.map(|_| ()).expect_err("no start");
            assert_eq!(refused.exit().code(), 78, "{args} {disk}");
            assert!(refused.to_string().contains("agents/tool.toml"));
        }
        // An argument that names no folder does not care about its path.
        assert!(start("'--quiet'", "a*b").0.is_ok());
    }

    /// VERIFIES agents:agent-file-extends-another
    /// VERIFIES catalog:user-file-replaces-the-shipped-one
    #[test]
    fn a_file_adds_to_the_shipped_one_of_its_name() {
        let own = "extends = \"codex\"\nargs = [\"--mine\"]\nenv = { A = \"1\" }\n\
            write = [\"~/notes/\"]\nhidden_folders = [\"~/keys\"]\n\
            login = { files = [\"~/w/login\"], visible_reason = \"mine\" }\n";
        let wrapper = "extends = \"codex\"\ncommand = \"wrapper\"\n";
        let config =
            "[jail]\nwrite = [\"~/.config/agents-bunker/bin/\"]\nshow = [\"~/w/\", \"~/keys/\"]\n";
        let home = Home::new(config, &[("codex", own), ("wrapper", wrapper)]);
        for file in [".config/agents-bunker/bin/a", "w/login", "w/a", "keys/a"] {
            home.write(file, "");
        }
        for (command, uses) in [("codex", true), ("wrapper", true), ("other", false)] {
            let given = home.start(&[], command).expect("a start");
            let shipped = given
                .command
                .iter()
                .any(|it| *it == "--config=features.shell_snapshot=false");
            let last = given.command.last().is_some_and(|it| *it == "--mine");
            assert_eq!(
                (shipped, last),
                (uses, uses),
                "{command}: {:?}",
                given.command
            );
            let folder = home.text(&format!("{CLIENTS}/codex/data"));
            let variable = given.variables.get(&OsString::from("CODEX_HOME"));
            assert_eq!(variable, uses.then(|| folder.into()).as_ref());
            assert_eq!(given.create.contains(&home.path("notes")), uses);
            // The files of both hide their paths in each session.
            for hidden in ["w/login", "keys/a"] {
                assert!(!given.arguments.contains(&home.text(hidden)), "{command}");
            }
            assert!(given.arguments.contains(&home.text("w/a")), "{command}");
        }
        // Both files are one agent, from whichever of them the program starts.
        let variable = |name: &str| (name == "HOME").then(|| home.path("").into());
        let context = Context::new(&HostFiles, &FakeGit(None), &variable).expect("a context");
        let loaded = load(&context).expect("a configuration");
        for name in ["codex", "codex/"] {
            let agent = loaded.used.agent(name);
            assert_eq!(
                (agent.name(), agent.visible_reason()),
                ("codex", Some("mine"))
            );
        }
    }

    /// VERIFIES catalog:broken-entry-is-named
    #[test]
    fn a_broken_file_of_the_command_is_named() {
        let files = with_agent(user(""), "one", "command = \"one\"\nnope = 1\n");
        let why = start_command(&files, FOO, &[], None, &["one"]);
        let why = why.err().expect("an error");
        assert_eq!((why.exit().code(), why.kind()), (78, "invalid-config"));
        assert!(why.to_string().contains("agents/one.toml:4: "), "{why}");
        assert!(why.next().contains("doctor config"), "{}", why.next());
    }
}
