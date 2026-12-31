//! The start of a session in the jail.

mod agents;
#[cfg(test)]
mod fake;
mod paths;

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use self::agents::{Agents, agent_of};
use self::paths::Paths;
use crate::adapters::bubblewrap::{Bubblewrap, Cause, End, Failure, Start, Variables};
use crate::catalog::check::Agent;
use crate::catalog::types::AgentFile;
use crate::config::types::Processes;
use crate::config::values::{Scope, Values};
use crate::context::{Context, JAIL, folder_of};
use crate::domain::key::printable;
use crate::domain::layout::{Argument, Node, Open, Refusal, Role, behind_links, layout, real};
use crate::domain::socket;
use crate::domain::text::VariableName;
use crate::error::AppError;
use crate::services::folders::{DATA, Folders, own};
use crate::services::lists::{is_project, place, projects_of, variable_of};
use crate::services::load::{Loaded, load};
use crate::services::project::Project;
use crate::{gateway, output};

/// The setting of the kernel that lets a command type into its terminal.
const TERMINAL_SETTING: &str = "/proc/sys/dev/tty/legacy_tiocsti";

/// The oldest `bwrap` that follows no planted link while it builds the jail.
const OLDEST: [u32; 3] = [0, 12, 0];

/// The state folder of the program. It holds the tokens and the empty file.
pub const STATE: &str = "$XDG_STATE_HOME/agents-bunker";

/// Runs a command in a new jail, and returns its status.
///
/// `program` is this program, and `variables` are those of the caller.
pub fn start(
    context: &Context<'_>,
    bubblewrap: &dyn Bubblewrap,
    program: Option<PathBuf>,
    variables: Variables,
    profile: Option<&str>,
    command: &[OsString],
) -> Result<u8, AppError> {
    if !has_home(context) {
        return Err(no_home());
    }
    let (loaded, started) = load_with_agent(context, profile, command)?;
    let mut agents = Agents::new(&loaded, started.as_deref());
    works(bubblewrap.version().as_deref())?;
    let folder = context.files.real_folder(Path::new("."));
    let folder =
        folder.map_err(|why| cannot_start(format!("the current folder is gone: {why}")))?;

    let forwards_size = needs_new_session(context);
    let project = project(context, &loaded, &folder)?;
    let main = match &project {
        Scope::Folder(found) => Path::new(&found.path),
        Scope::General | Scope::Name(_) => &folder,
    };
    let values = loaded.values(&project);
    agents.find_tokens(context, &loaded, &values);
    // A command can wait for the user, so each place that a session can change is found later.
    let of_source = agents.read_source(context, &loaded)?;
    let closed = own_folders(context, &loaded)?;
    let hidden = hidden_folders(context, loaded.used.every_agent.values())?;
    let folders = Folders::new(context, &loaded, &values, agents.all(), &hidden, &closed)?;
    let [data, state] = closed;
    let of_agents = agents.all();
    let of_agents = of_agents.map(|it| folders.variable(context.variable, it));
    let of_agents: Vec<_> = of_agents.collect();
    let own = of_agents.iter().map(|variable| Context {
        variable,
        ..context.clone()
    });
    let own: Vec<_> = own.collect();
    let mut paths = Paths::new(context, &own, &loaded, &agents, &folders, main, program)?;
    // SATISFIES agents:agent-uses-no-server-outside
    let of_used = hidden_folders(context, loaded.used.agents.values())?;
    for path in &hidden {
        // A folder of the sessions can stand at this place.
        let place = end_of(context, path);
        if !folders.places.contains_key(&place) {
            let in_use = of_used.iter().any(|it| end_of(context, it) == place);
            paths.add(path, Role::Closed { in_use });
        }
    }
    let node = |path: &Path| context.files.node(&folders.real(path));
    let mut new = Vec::new();
    let entries = paths.all(&folder, &mut new)?;
    let token = agents.started.as_ref().and_then(Agent::token_env);
    let mut variables = variables_of(&loaded, &values, variables, token);
    // An empty login variable of the command counts as not set.
    let of_agent = agents.variables(&values, &folders).into_iter();
    let of_agent = of_agent.filter(|(name, value)| !value.is_empty() || name.to_str() != token);
    variables.extend(of_agent);
    add_git_settings(&loaded, &mut variables);
    let token = agents.take_token(&mut variables, of_source);
    // The mark comes last, so no file changes it.
    // SATISFIES jail:two-marks-prove-the-jail
    variables.insert(JAIL.into(), "1".into());
    let layout = layout(&entries, &folder, forwards_size, variables.len(), &node);
    let mut layout = match (layout, paths.lists.wrong.take()) {
        (Err(why @ Refusal::ChangeableLink { .. }), _) | (Err(why), None) => {
            return Err(paths.refused(why));
        }
        (_, Some(wrong)) => return Err(wrong),
        (Ok(layout), None) => layout,
    };
    layout.create.extend(new);
    for argument in &mut layout.arguments {
        if let Argument::Open(path) = argument {
            *path = folders.real(path);
        }
    }
    let of_git = layout.git.iter_mut().map(|(path, _)| path);
    for path in layout.create.iter_mut().map(|(path, _)| path).chain(of_git) {
        // The last name stays: a folder of the sessions needs an entry to mount on.
        if let (Some(above), Some(name)) = (path.parent(), path.file_name()) {
            *path = folders.real(above).join(name);
        }
    }
    let empty = state.join("empty");
    let of_program = [(data, Node::Folder), (empty.clone(), Node::File)];
    layout.create.extend(of_program);
    print_notes(context, &loaded, &paths.notes);
    let command = &agents.command(own.first().unwrap_or(context), command)?;
    let start = Start {
        layout: &layout,
        variables: &variables,
        command,
        token: token.as_ref(),
        empty: &empty,
        forwards_size,
        opens_signals: values.processes() == Processes::Manage,
    };
    match bubblewrap.run(&start).map_err(failed)? {
        End::Status(status) => return Ok(status),
        End::OpenSignals => return Err(open_signals()),
        End::NotStarted => {}
    }
    Err(match bubblewrap.explain(&start).map_err(failed)? {
        Cause::NoCommand => no_command(command, false),
        Cause::NotExecutable => no_command(command, true),
        // SATISFIES program:an-error-names-its-next-step
        Cause::Unknown => AppError::Jail {
            message: "a path changed during the start, or the jail does not show the \
                interpreter of the command"
                .to_owned(),
            next: "run the command again, or show its interpreter with `jail.show`".to_owned(),
        },
        Cause::NoJail(why) => cannot_start(printable(&why)),
    })
}

/// Prints what the user must know, also that no gateway serves the enabled services.
/// SATISFIES setup:status-names-each-listener
fn print_notes(context: &Context<'_>, loaded: &Loaded, notes: &[String]) {
    for note in notes {
        output::note(note);
    }
    if !loaded.config.services.is_empty() && !gateway::is_running(context) {
        output::note(
            "the gateway does not run, so no service answers; see `agents-bunker doctor network`",
        );
    }
}

/// The message for a wrong home folder, and its next step.
pub const NO_HOME: &str = "the variable HOME names no folder";
pub const SET_HOME: &str = "set HOME to your home folder";

/// Tells whether `HOME` names a folder. A relative path names none.
pub fn has_home(context: &Context<'_>) -> bool {
    let home = context.path("~").filter(|home| home.is_absolute());
    let node = |home: &Path| behind_links(home, &|it| context.files.node(it));
    home.is_some_and(|home| node(&home) == Node::Folder)
}

/// The error for a caller with no home folder.
/// SATISFIES jail:failed-start-runs-nothing
pub fn no_home() -> AppError {
    AppError::Jail {
        message: NO_HOME.to_owned(),
        next: SET_HOME.to_owned(),
    }
}

/// The error for a command that cannot start.
pub fn no_command(command: &[OsString], is_there: bool) -> AppError {
    let name = command.first().map(|name| name.to_string_lossy());
    let name = name.unwrap_or_default().into_owned();
    if is_there {
        AppError::NotExecutable(name)
    } else {
        AppError::NoCommand(name)
    }
}

/// The error for a kernel that cannot keep the signals of a session inside it.
/// SATISFIES jail:failed-start-runs-nothing
fn open_signals() -> AppError {
    AppError::Jail {
        message: "the kernel cannot keep the signals of a session inside it, because it is \
            older than Linux 6.12 or Landlock is off"
            .to_owned(),
        next:
            "use Linux 6.12 or later with Landlock on, or set `jail.processes` to `manage`, and a \
            session can then end your other programs"
                .to_owned(),
    }
}

fn cannot_start(message: String) -> AppError {
    AppError::Jail {
        message,
        next: "make sure that the kernel allows user namespaces and seccomp filters for bwrap, and that the jail shows the current folder".to_owned(),
    }
}

pub fn failed(why: Failure) -> AppError {
    match why {
        Failure::Link(path) => AppError::ChangeableLink {
            link: path.clone(),
            path,
        },
        Failure::Path(path, why) => cannot_start(format!("{} does not open: {why}", shown(&path))),
        Failure::System(why) => cannot_start(why.to_string()),
    }
}

pub fn shown(path: &Path) -> String {
    printable(&path.to_string_lossy())
}

/// Judges the version of `bwrap`.
/// SATISFIES jail:failed-start-runs-nothing
fn works(version: Option<&str>) -> Result<(), AppError> {
    let number = |text: &str| {
        let mut parts = text.trim().split('.').map(str::parse);
        let mut next = || parts.next()?.ok();
        Some([next()?, next()?, next()?])
    };
    let found = version.map(|text| text.trim().trim_start_matches("bubblewrap ").to_owned());
    let is_new = found.as_deref().and_then(number);
    if is_new.is_some_and(|number: [u32; 3]| number >= OLDEST) {
        return Ok(());
    }
    let oldest = OLDEST.map(|part| part.to_string()).join(".");
    let found = found.map_or_else(
        || "none".to_owned(),
        |found| format!("the version {}", printable(&found)),
    );
    Err(AppError::Jail {
        message: format!("it needs `bwrap` {oldest} or later, and the host has {found}"),
        next: format!("install bubblewrap {oldest} or later, and put `bwrap` on the PATH"),
    })
}

/// Tells whether the kernel can serve a command that types into the terminal.
/// A kernel with no such setting serves it.
/// SATISFIES program:terminal-takes-no-input-from-the-jail
fn needs_new_session(context: &Context<'_>) -> bool {
    let setting = context.files.read(Path::new(TERMINAL_SETTING));
    setting.map_or(true, |setting| setting.trim_ascii() != b"0")
}

/// The command and the variables of its agent file, for a start inside the jail.
/// SATISFIES jail:run-inside-the-jail-runs-as-is
pub fn inside(
    context: &Context<'_>,
    profile: Option<&str>,
    command: &[OsString],
) -> Result<(Vec<OsString>, Variables), AppError> {
    let (loaded, started) = load_with_agent(context, profile, command)?;
    let agents = Agents::new(&loaded, started.as_deref());
    let folder = context.files.real_folder(Path::new("."));
    let folder =
        folder.map_err(|why| cannot_start(format!("the current folder is gone: {why}")))?;
    let project = project(context, &loaded, &folder)?;
    let values = loaded.values(&project);
    // The jail around this start has the folders already.
    let variables = agents.variables(&values, &Folders::default());
    Ok((agents.command(context, command)?, variables))
}

/// Reads the configuration, and puts the agent file of the command in use.
fn load_with_agent(
    context: &Context<'_>,
    profile: Option<&str>,
    command: &[OsString],
) -> Result<(Loaded, Option<String>), AppError> {
    let mut loaded = load(context)?;
    let started = agent_of(&loaded.catalog, profile, command)?;
    if let Some(name) = &started {
        add_agent(&mut loaded, name)?;
        loaded.agree(context, Some(name))?;
    }
    Ok((loaded, started))
}

/// Puts the file of an agent in use. No list needs to name it, so the check of
/// the configuration can pass and is not the next step.
/// SATISFIES catalog:broken-entry-is-named
pub fn add_agent(loaded: &mut Loaded, name: &str) -> Result<(), AppError> {
    let added = loaded.used.add_agent(&loaded.catalog, name);
    added.map_err(|problems| AppError::Refused {
        message: AppError::InvalidConfig(problems).to_string(),
        next: "correct each error, and run the command again".to_owned(),
    })
}

/// The folders of the host that these agent files hide.
fn hidden_folders<'a>(
    context: &Context<'_>,
    files: impl IntoIterator<Item = &'a AgentFile>,
) -> Result<Vec<PathBuf>, AppError> {
    let texts = files.into_iter().flat_map(|file| &file.hidden_folders);
    let paths = texts.map(|text| place(context, text.as_str()));
    paths.filter_map(Result::transpose).collect()
}

/// The real place of a path, behind each link.
pub fn end_of(context: &Context<'_>, path: &Path) -> PathBuf {
    real(path, true, &|it| context.files.node(it)).0
}

/// Judges the links on the way to the state folder and the data folder of the program,
/// before anything creates one. Returns the real place of each.
/// SATISFIES program:state-folder-is-closed
/// SATISFIES jail:failed-start-runs-nothing
fn own_folders(context: &Context<'_>, loaded: &Loaded) -> Result<[PathBuf; 2], AppError> {
    let open = open_places(context, loaded)?;
    let projects = projects_of(context, &loaded.config.jail)?;
    let host = |path: &Path| context.files.node(path);
    // With only `HOME`, each other folder is at its default place.
    let only_home = |name: &str| (context.variable)(name).filter(|_| name == "HOME");
    let mut places = [PathBuf::new(), PathBuf::new()];
    for (text, own) in [DATA, STATE].into_iter().zip(&mut places) {
        let path = place(context, text)?.unwrap_or_default();
        let (real, node, link) = open.real(&path, &host);
        // SATISFIES jail:links-stay-links
        if let Some((name, folder)) = variable_of(context, text)
            && Some(&folder) != folder_of(&only_home, name).as_ref()
            && (is_project(&path, &projects, &host) || is_project(&real, &projects, &host))
        {
            let (folder, real) = (shown(&folder), shown(&real));
            return Err(AppError::Refused {
                message: format!("{name} is {folder}, a way through a projects folder to {real}"),
                next: format!(
                    "set {name} to a folder outside the projects folders, or unset it for this \
                     command"
                ),
            });
        }
        if let Some(link) = link {
            return Err(AppError::Refused {
                message: AppError::ChangeableLink { path, link }.to_string(),
                next: format!(
                    "find out who made the link. If you made it, end the sessions, stop the \
                     gateway, and move the real folder to the place of the link, so that no copy \
                     stays at the old place. {COUNTS}"
                ),
            });
        }
        if node != Node::Folder && !context.files.is_missing(&path) {
            return Err(AppError::Jail {
                message: format!("the folder {} cannot be created", shown(&path)),
                next: "make sure that each part of the path is a folder that you can enter, and \
                    that no link in it leads to nothing"
                    .to_owned(),
            });
        }
        *own = real;
    }
    Ok(places)
}

/// The project of a folder, as the configuration knows it.
/// SATISFIES program:exit-codes-are-fixed
fn project(context: &Context<'_>, loaded: &Loaded, folder: &Path) -> Result<Scope, AppError> {
    let project = Project::Folder(folder.to_owned());
    let scope = project.scope(context, &loaded.config, &loaded.used);
    scope.map_err(|_| AppError::Jail {
        message: "it needs `git`, and the host has none".to_owned(),
        next: "install git, and put it on the PATH".to_owned(),
    })
}

/// The variables of the command.
/// SATISFIES jail:variables-of-the-caller-pass
/// SATISFIES jail:configuration-sets-variables
/// SATISFIES jail:host-sockets-are-closed
fn variables_of(
    loaded: &Loaded,
    values: &Values,
    mut variables: Variables,
    own_token: Option<&str>,
) -> Variables {
    let removed = loaded
        .config
        .jail
        .remove_env
        .iter()
        .map(VariableName::as_str);
    // Only the command itself gets a login token of the caller.
    // SATISFIES agents:token-variable-is-handed-over
    let agents = loaded.used.every_agent.values();
    let tokens = agents.filter_map(|file| Some(file.login.token_env.as_ref()?.as_str()));
    let tokens = tokens.filter(|name| Some(*name) != own_token);
    // A window or a prompt for a login stops an agent, or takes a login into the session.
    let prompts = ["SSH_ASKPASS", "SSH_ASKPASS_REQUIRE", "GIT_ASKPASS"];
    let removed = removed.chain(tokens).chain(socket::VARIABLES);
    for name in removed.chain(prompts) {
        variables.remove(&OsString::from(name));
    }
    for (name, value) in [("GIT_ASKPASS", ""), ("GIT_TERMINAL_PROMPT", "0")] {
        variables.entry(name.into()).or_insert_with(|| value.into());
    }
    for entry in &values.variables {
        let name = entry.key.0.last().map(String::as_str);
        let mut given = entry.places.iter().filter_map(|place| place.value.as_str());
        // Here too, an empty login variable of the command counts as not set.
        let value = given.find(|value| !value.is_empty() || name != own_token);
        if let (Some(name), Some(value)) = (name, value) {
            variables.insert(name.into(), value.into());
        }
    }
    variables
}

/// Puts the git settings of the program and of each tool before those of the caller. For
/// git, the last one with a key wins.
/// SATISFIES services:clones-stay-unchanged
fn add_git_settings(loaded: &Loaded, variables: &mut Variables) {
    let name = |part: &str, number: usize| OsString::from(format!("GIT_CONFIG_{part}_{number}"));
    let count = OsString::from("GIT_CONFIG_COUNT");
    let given = variables
        .get(&count)
        .and_then(|it| it.to_str()?.parse().ok());
    let given = (0..given.unwrap_or(0)).map_while(|number| {
        let of = |part| variables.get(&name(part, number)).cloned();
        Some((of("KEY")?, of("VALUE")?))
    });
    let of_tools = loaded.listed_tools().flat_map(|file| &file.git_config);
    let of_tools = of_tools.map(|(key, value)| (key.into(), value.into()));
    let own = std::iter::once(("push.default".into(), "current".into()));
    let all: Vec<(OsString, OsString)> = own.chain(of_tools).chain(given).collect();
    variables.insert(count, all.len().to_string().into());
    for (number, (key, value)) in all.into_iter().enumerate() {
        variables.insert(name("KEY", number), key);
        variables.insert(name("VALUE", number), value);
    }
}

/// The places in which some session can write: the projects, each path that a line opens
/// for writing, and each folder of the sessions, also of a catalog file that is not in
/// use.
pub fn open_places(context: &Context<'_>, loaded: &Loaded) -> Result<Open, AppError> {
    let projects = loaded.config.jail.projects.iter();
    let projects = projects.map(|text| text.as_str().to_owned());
    let mut places = Vec::new();
    let written = loaded.written().filter(|line| !line.fixed.is_empty());
    for text in projects.chain(written.map(|line| line.fixed)) {
        places.extend(place(context, &text)?);
    }
    // A wrong variable in a file that is not in use stops nothing.
    let any = loaded.written_by_any();
    places.extend(any.filter_map(|line| place(context, &line.fixed).ok().flatten()));
    for (file, agent) in &loaded.used.every_agent {
        let names = agent.session.folders.values();
        places.extend(names.filter_map(|name| own(context, file, name).ok()));
    }
    // A line with no place opens each folder with a name that it matches.
    let names = loaded.written().chain(loaded.written_by_any());
    let names = names.filter(|line| line.fixed.is_empty()).collect();
    Ok(Open::new(&places, names, &|it| context.files.node(it)))
}

/// The path of each entry of a folder.
pub fn joined(folder: &Path, entries: Vec<(OsString, bool)>) -> Vec<(PathBuf, bool)> {
    let entries = entries.into_iter();
    let entries = entries.map(|(name, is_folder)| (folder.join(name), is_folder));
    entries.collect()
}

/// What each line of `write` counts for, where a link must stay as it is.
const COUNTS: &str = "A line of write with a wildcard counts for the whole folder before it, and \
    one with no folder in front for each folder that matches.";

#[cfg(test)]
mod tests {
    use std::os::unix::fs::{PermissionsExt as _, symlink};

    use super::fake::{
        CLIENTS, FOO, FakeBubblewrap, Given, Home, TOOL, given, holds, start_command, start_in,
        user, with_agent,
    };
    use super::*;
    use crate::adapters::git::fake::FakeGit;
    use crate::adapters::git::{Git, NoGit, Repository};

    /// VERIFIES jail:variables-of-the-caller-pass
    /// VERIFIES jail:configuration-sets-variables
    /// VERIFIES jail:host-sockets-are-closed
    #[test]
    fn the_command_gets_the_variables_of_its_lists() {
        let config = "[jail]\nremove_env = [\"MY_KEY\", \"NOT_SET\"]\n\
            env = { BOTH = \"configured\", GENERAL = \"yes\" }\n\
            [projects.\"~/Projects/foo\".env]\nBOTH = \"of foo\"\nTEST_SERVER = \"here\"\n";
        let mut caller = vec![
            ("SESSION_NAME", "blue"),
            ("MY_KEY", "abc"),
            ("BOTH", "caller"),
            ("TEST_SERVER_2", "caller"),
        ];
        caller.extend(socket::VARIABLES.map(|name| (name, "/s")));
        // A linked worktree has the main checkout of its repository.
        for (main, both, test_server) in [
            (FOO, "of foo", Some("here")),
            ("/h/Projects/bar", "configured", None),
        ] {
            let given = start_in(&user(config), main, &caller).expect("a start");
            let mut expected = vec![
                ("AGENTS_BUNKER_JAIL", "1"),
                ("BOTH", both),
                ("GENERAL", "yes"),
                ("GIT_ASKPASS", ""),
                ("GIT_CONFIG_COUNT", "1"),
                ("GIT_CONFIG_KEY_0", "push.default"),
                ("GIT_CONFIG_VALUE_0", "current"),
                ("GIT_TERMINAL_PROMPT", "0"),
                ("HOME", "/h"),
                ("SESSION_NAME", "blue"),
            ];
            expected.extend(test_server.map(|value| ("TEST_SERVER", value)));
            expected.push(("TEST_SERVER_2", "caller"));
            let found = given.variables.iter();
            let found = found.map(|(name, value)| (name.to_str(), value.to_str()));
            let expected = expected
                .iter()
                .map(|&(name, value)| (Some(name), Some(value)));
            assert_eq!(found.collect::<Vec<_>>(), expected.collect::<Vec<_>>());
        }
    }

    /// VERIFIES jail:variables-of-the-caller-pass
    #[test]
    fn a_session_asks_for_no_login() {
        let set = "env = { GIT_ASKPASS = \"/mine\", GIT_TERMINAL_PROMPT = \"1\" }";
        for (config, own, prompt, program) in [
            ("", None, "0", ""),
            ("", Some("1"), "1", ""),
            ("remove_env = [\"GIT_TERMINAL_PROMPT\"]", Some("1"), "0", ""),
            (set, Some("0"), "1", "/mine"),
        ] {
            let mut caller = vec![
                ("SSH_ASKPASS", "/a"),
                ("SSH_ASKPASS_REQUIRE", "force"),
                ("GIT_ASKPASS", "/a"),
            ];
            caller.extend(own.map(|own| ("GIT_TERMINAL_PROMPT", own)));
            let files = user(&format!("[jail]\n{config}\n"));
            let given = start_in(&files, FOO, &caller).expect("a start");
            let value = |name: &str| given.variables.get(&OsString::from(name));
            assert_eq!(value("GIT_TERMINAL_PROMPT"), Some(&prompt.into()));
            assert_eq!(value("GIT_ASKPASS"), Some(&program.into()));
            for name in ["SSH_ASKPASS", "SSH_ASKPASS_REQUIRE"] {
                assert_eq!(value(name), None, "{config}");
            }
        }
        // A catalog file wins too.
        let file = "command = \"tool\"\nenv = { GIT_TERMINAL_PROMPT = \"1\" }\n";
        let files = with_agent(user(""), "tool", file);
        let given = start_command(&files, FOO, &[], None, &["tool"]).expect("a start");
        assert_eq!(given.variables[&OsString::from("GIT_TERMINAL_PROMPT")], "1");
    }

    /// VERIFIES agents:sessions-have-a-folder-of-their-own
    #[test]
    fn a_variable_names_the_folder_of_the_sessions() {
        let wrapper = "extends = \"tool\"\ncommand = \"wrapper\"\n";
        for (config, command) in [
            ("", "tool"),
            ("", "wrapper"),
            ("agents = [\"tool\"]\n", "other"),
        ] {
            let home = Home::new(config, &[("tool", TOOL), ("wrapper", wrapper)]);
            let inside = format!("{CLIENTS}/tool/own");
            let own = home.text(&inside);
            // The second start finds the folder with a file.
            for closes in [false, true] {
                let given = home.start(&[], command).expect("a start");
                assert_eq!(given.variables[&OsString::from("TOOL_HOME")], *own);
                assert!(holds(&given, &["--bind-fd", &format!("fd:{own}"), &own]));
                let closed = format!("{own}/closed");
                let bind = ["--ro-bind-fd", &format!("fd:{closed}"), &closed];
                assert_eq!(holds(&given, &bind), closes, "{command}");
                let found = home.path(&inside).metadata().expect("a folder");
                assert_eq!(found.permissions().mode() & 0o777, 0o700);
                home.write(&format!("{inside}/closed"), "");
            }
        }
    }

    /// VERIFIES catalog:broken-entry-is-named
    #[test]
    fn a_broken_agent_file_stops_each_start() {
        let home = Home::new("", &[("tool", "command = \"tool\"\nwrong = 1\n")]);
        let refused = home.start(&[], "other").map(|_| ()).expect_err("no start");
        assert_eq!(refused.exit().code(), 78);
        assert!(refused.to_string().contains("agents/tool.toml:4: "));
    }

    /// VERIFIES agents:sessions-have-a-folder-of-their-own
    #[test]
    fn no_list_opens_the_data_folder() {
        let config = format!("[jail]\nshow = [\"~/.local/share\", \"~/{CLIENTS}/tool\"]\n");
        let home = Home::new(&config, &[("tool", TOOL)]);
        home.write(&format!("{CLIENTS}/tool/own/login"), "");
        let given = home.start(&[], "other").expect("a start");
        let data = home.text(".local/share/agents-bunker");
        assert!(holds(&given, &["--tmpfs", &data]));
        let inside = format!("fd:{data}");
        assert!(!given.arguments.iter().any(|it| it.starts_with(&inside)));
    }

    /// VERIFIES jail:failed-start-runs-nothing
    /// VERIFIES jail:links-stay-links
    #[test]
    fn a_link_to_nothing_at_a_folder_of_the_program_stops_the_start() {
        const STATE: &str = ".local/state/agents-bunker";
        for (link, stops) in [
            (Some(STATE), true),
            (Some(".local/state"), true),
            (Some(".local/share/agents-bunker"), true),
            (None, false),
        ] {
            let home = Home::new("", &[]);
            if let Some(link) = link {
                let link = home.path(link);
                std::fs::create_dir_all(link.parent().expect("a folder")).expect("a folder");
                symlink(home.path("none"), link).expect("a link");
            }
            let code = home.start(&[], "true").err().map(|why| why.exit().code());
            assert_eq!(code, stops.then_some(70), "{link:?}");
            assert!(!home.path("none").exists(), "{link:?}");
        }
    }

    /// VERIFIES jail:links-stay-links
    #[test]
    fn a_folder_of_the_program_behind_a_changeable_link_stops_the_start() {
        for name in ["XDG_STATE_HOME", "XDG_DATA_HOME"] {
            // Only a session of the other project can change the link.
            let home = Home::new("", &[]);
            std::fs::create_dir(home.path("private")).expect("a folder");
            symlink(home.path("private"), home.path("Projects/link")).expect("a link");
            let folder = home.text("Projects/link/deep");
            let why = home.start(&[(name, &folder)], "true").err().expect(name);
            assert_eq!(why.exit().code(), 78);
            assert!(why.to_string().contains("Projects/link"), "{why}");
            assert!(!home.path("private/deep").exists(), "{name}");
        }
    }

    /// VERIFIES program:state-folder-is-closed
    #[test]
    fn a_missing_folder_of_the_program_is_closed_in_a_writable_one() {
        let home = Home::new("[jail]\nwrite = [\"~/w/\"]\n", &[]);
        home.write("w/file", "");
        let folder = home.text("w/state");
        let given = home.start(&[("XDG_STATE_HOME", &folder)], "true");
        let given = given.expect("a start");
        let own = format!("{folder}/agents-bunker");
        assert!(given.create.contains(&PathBuf::from(&own)));
        assert!(holds(&given, &["--tmpfs", &own]));
        // No command can move the folder around it.
        assert!(holds(
            &given,
            &["--bind-fd", &format!("fd:{folder}"), &folder]
        ));
    }

    /// VERIFIES agents:sessions-have-a-folder-of-their-own
    #[test]
    fn a_folder_of_the_caller_needs_a_list() {
        let line = "write = [\"$TOOL_HOME/\"]\n";
        let of_file = format!("{line}{TOOL}");
        let of_config = format!("[jail]\n{line}");
        for (config, file) in [("", TOOL), ("", &of_file), (&of_config, TOOL)] {
            let home = Home::new(config, &[("tool", file)]);
            home.write("foo/file", "");
            let is_listed = config.contains(line) || file.contains(line);
            for (value, is_folder) in [
                (home.text("foo"), true),
                (String::new(), false),
                ("foo".to_owned(), false),
                (home.text(""), false),
                (home.text("foo/.."), false),
            ] {
                let result = home.start(&[("TOOL_HOME", &value)], "tool");
                if is_listed && is_folder {
                    let given = result.expect("a start");
                    assert_eq!(given.variables[&OsString::from("TOOL_HOME")], *value);
                    assert!(holds(
                        &given,
                        &["--bind-fd", &format!("fd:{value}"), &value]
                    ));
                } else {
                    let why = result.err().unwrap_or_else(|| panic!("{value:?}"));
                    assert_eq!(why.exit().code(), 78);
                    let text = why.to_string();
                    assert!(text.contains("TOOL_HOME"), "{why}");
                    // The check of a list in the configuration can stop the start first.
                    for part in [
                        "is empty",
                        "is relative",
                        "home folder",
                        "no line of `write`",
                    ] {
                        assert!(is_listed || text.contains(part), "{why}");
                    }
                    if is_folder {
                        assert!(why.next().contains(line.trim_end()), "{}", why.next());
                        assert!(why.next().contains("unset"), "{}", why.next());
                        assert!(!format!("{why} {}", why.next()).contains(&value));
                    }
                }
            }
            assert!(!home.path(CLIENTS).exists());
        }
    }

    /// VERIFIES program:state-folder-is-closed
    #[test]
    fn a_folder_of_the_program_is_no_folder_of_the_caller() {
        let file = format!("{TOOL}write = [\"$TOOL_HOME/\"]\n");
        let home = Home::new("", &[("tool", &file)]);
        let state = ".local/state/agents-bunker/tokens";
        home.write(&format!("{state}/x"), "");
        home.write(&format!("{CLIENTS}/tool/own/x"), "");
        symlink(home.path(state), home.path("link")).expect("a link");
        for folder in [".local/share/agents-bunker", CLIENTS, state, "link"] {
            let result = home.start(&[("TOOL_HOME", &home.text(folder))], "tool");
            let why = result.err().unwrap_or_else(|| panic!("{folder}"));
            assert_eq!(why.exit().code(), 78);
            let text = why.to_string();
            assert!(text.contains("TOOL_HOME") && text.contains(&home.text(folder)));
            // No line and no copy of the agent file helps.
            let next = "unset TOOL_HOME, or set it to another folder";
            assert_eq!(why.next(), next);
        }

        // The real place of the data folder counts too, and a value under `env` wins. The
        // same holds for a hidden folder.
        let file = format!("{file}hidden_folders = [\"~/hidden\"]\n");
        for (config, stops) in [("", true), ("[jail.env]\nTOOL_HOME = \"/x\"\n", false)] {
            let home = Home::new(config, &[("tool", &file)]);
            let own = "disk/agents-bunker/clients/tool/own";
            home.write("hidden/x", "");
            home.write(&format!("{own}/x"), "");
            home.write(".local/file", "");
            symlink(home.path("disk"), home.path(".local/share")).expect("a link");
            for folder in [own, &format!("{CLIENTS}/tool/own"), "hidden"] {
                let result = home.start(&[("TOOL_HOME", &home.text(folder))], "tool");
                let code = result.err().map(|why| why.exit().code());
                assert_eq!(code, stops.then_some(78), "{folder} {config}");
            }
        }
    }

    /// VERIFIES jail:links-stay-links
    #[test]
    fn a_default_place_in_a_project_stops_nothing() {
        for (name, place) in [
            ("XDG_DATA_HOME", ".local/share"),
            ("XDG_STATE_HOME", ".local/state"),
        ] {
            let home = Home::new("", &[]);
            home.write("Projects/near/kept/file", "");
            home.write("free/file", "");
            let default = home.path(place);
            std::fs::create_dir_all(default.parent().expect("a folder")).expect("a folder");
            symlink(home.path("Projects/near/kept"), &default).expect("a link");
            let (named, free) = (home.text(place), home.text("free"));
            for caller in [&[][..], &[(name, &*named)], &[(name, &*free)]] {
                let result = home.start(caller, "true");
                assert!(result.is_ok(), "{caller:?} {:?}", result.err());
            }
            // The same place under another name is not the default one.
            symlink(home.path(place), home.path("link")).expect("a link");
            for folder in ["link", "Projects/near/kept"] {
                let result = home.start(&[(name, &home.text(folder))], "true");
                let why = result.err().unwrap_or_else(|| panic!("{folder}"));
                assert_eq!(why.exit().code(), 78);
            }
        }
    }

    /// VERIFIES jail:links-stay-links
    /// VERIFIES tokens:agent-login-has-a-source
    #[test]
    fn a_data_folder_in_a_project_stops_before_the_source() {
        let file = "command = \"tool\"\n\
            login = { token_env = \"TOKEN\", pipe_env = \"PIPE\" }\n";
        let home = Home::new(
            "[logins]\ntool = { file = \"~/missing\" }\n",
            &[("tool", file)],
        );
        let why_of = |caller: &[(&str, &str)]| {
            let why = home.start(caller, "tool").err().expect("an error");
            (why.exit().code(), why.to_string())
        };
        let (code, text) = why_of(&[]);
        assert!(code == 70 && text.contains("logins.tool"), "{text}");
        let project = home.text("Projects/near");
        let (code, text) = why_of(&[("XDG_DATA_HOME", &project)]);
        assert!(code == 78 && text.contains("XDG_DATA_HOME is"), "{text}");
    }

    /// VERIFIES agents:sessions-have-a-folder-of-their-own
    /// VERIFIES jail:links-stay-links
    #[test]
    fn a_link_of_a_session_leads_to_no_new_folder() {
        for (link, stops) in [("w/data", true), ("own/data", false)] {
            let home = Home::new("[jail]\nwrite = [\"~/w\"]\n", &[("tool", TOOL)]);
            for file in ["w/file", "own/file", "there/file"] {
                home.write(file, "");
            }
            symlink(home.path("there"), home.path(link)).expect("a link");
            let result = home.start(&[("XDG_DATA_HOME", &home.text(link))], "tool");
            let there = home.path("there/agents-bunker/clients/tool/own");
            assert_eq!(there.exists(), !stops, "{link}");
            let code = |result: Result<Given, AppError>| result.err().map(|why| why.exit().code());
            assert_eq!(code(result), stops.then_some(78));
            // The same holds where the folder is there already.
            home.write("there/agents-bunker/clients/tool/own/file", "");
            let result = home.start(&[("XDG_DATA_HOME", &home.text(link))], "tool");
            assert_eq!(code(result), stops.then_some(78));
        }
    }

    /// VERIFIES program:terminal-takes-no-input-from-the-jail
    #[test]
    fn the_terminal_session_is_new_where_the_kernel_allows_typing() {
        for (setting, is_new) in [(Some("0\n"), false), (Some("1\n"), true), (None, true)] {
            let mut files = user("");
            if let Some(setting) = setting {
                files = files.with(TERMINAL_SETTING, setting);
            }
            let given = given(&files, &[]);
            assert_eq!(holds(&given, &["--new-session"]), is_new, "{setting:?}");
            assert_eq!(given.forwards_size, is_new, "{setting:?}");
        }
    }

    /// VERIFIES jail:network-and-processes-are-shared
    #[test]
    fn the_value_of_the_project_decides_about_signals() {
        for (jail, project, opens) in [
            (None, None, false),
            (Some("see"), None, false),
            (Some("manage"), None, true),
            (None, Some("manage"), true),
            (Some("manage"), Some("see"), false),
        ] {
            let line = |value: Option<&str>| {
                value.map_or_else(String::new, |value| format!("processes = {value:?}\n"))
            };
            let config = format!(
                "[jail]\n{}[projects.\"~/Projects/foo\"]\n{}",
                line(jail),
                line(project)
            );
            let given = start_in(&user(&config), FOO, &[]).expect("a start");
            assert_eq!(given.opens_signals, opens, "{config}");
        }
    }

    /// VERIFIES jail:run-returns-the-status-of-the-command
    /// VERIFIES jail:failed-start-runs-nothing
    /// VERIFIES program:no-name-controls-the-terminal
    #[test]
    fn each_end_has_its_exit_code() {
        let (files, git) = (user(""), FakeGit::default());
        let variable = |name: &str| (name == "HOME").then(|| "/h".into());
        let context = Context::new(&files, &git, &variable).expect("a context");
        for (end, cause, expected) in [
            (End::Status(3), Cause::NoCommand, 3),
            (End::NotStarted, Cause::NoCommand, 127),
            (End::NotStarted, Cause::NotExecutable, 126),
            (End::NotStarted, Cause::Unknown, 70),
            (
                End::NotStarted,
                Cause::NoJail("no\u{1b}[31m".to_owned()),
                70,
            ),
            (End::OpenSignals, Cause::NoCommand, 70),
        ] {
            let bubblewrap = FakeBubblewrap::new(end, cause);
            let result = start(
                &context,
                &bubblewrap,
                None,
                Variables::new(),
                None,
                &["a".into()],
            );
            if let (End::OpenSignals, Err(why)) = (end, &result) {
                assert!(why.to_string().contains("Linux 6.12"), "{why}");
                assert!(why.next().contains("`manage`"), "{why}");
            }
            let text = result
                .as_ref()
                .map_or_else(ToString::to_string, u8::to_string);
            assert!(!text.contains('\u{1b}'), "{text:?}");
            let code = result.unwrap_or_else(|why| why.exit().code());
            assert_eq!(code, expected);
        }
    }

    /// VERIFIES jail:failed-start-runs-nothing
    /// VERIFIES program:exit-codes-are-fixed
    #[test]
    fn a_host_with_no_git_starts_no_jail() {
        struct Missing;
        impl Git for Missing {
            fn repository(&self, _: &Path, _: &[PathBuf]) -> Result<Option<Repository>, NoGit> {
                Err(NoGit)
            }
        }
        let files = user("");
        let variable = |name: &str| (name == "HOME").then(|| "/h".into());
        let context = Context::new(&files, &Missing, &variable).expect("a context");
        let bubblewrap = FakeBubblewrap::new(End::Status(0), Cause::NoCommand);
        let result = start(
            &context,
            &bubblewrap,
            None,
            Variables::new(),
            None,
            &["a".into()],
        );
        let why = result.expect_err("an error");
        assert_eq!(why.exit().code(), 70);
        assert!(why.to_string().contains("`git`"), "{why}");
    }

    /// VERIFIES jail:failed-start-runs-nothing
    #[test]
    fn a_caller_with_no_home_folder_starts_no_jail() {
        for (home, starts) in [
            (Some("/h"), true),
            (Some("/link"), true),
            (None, false),
            (Some(""), false),
            (Some("h"), false),
            (Some("/none"), false),
            (Some("/h/Projects/foo/file"), false),
        ] {
            let files = user("").with_link("/link", "/h");
            let git = FakeGit::default();
            let variable = |name: &str| match name {
                "HOME" => home.map(Into::into),
                "XDG_CONFIG_HOME" | "XDG_STATE_HOME" => Some("/h/.config".into()),
                _ => None,
            };
            let context = Context::new(&files, &git, &variable).expect("a context");
            let bubblewrap = FakeBubblewrap::new(End::Status(0), Cause::NoCommand);
            let result = start(
                &context,
                &bubblewrap,
                None,
                Variables::new(),
                None,
                &["a".into()],
            );
            let code = result.map_or_else(
                |why| (why.exit().code(), why.to_string()),
                |_| (0, String::new()),
            );
            assert_eq!(code.0, if starts { 0 } else { 70 }, "{home:?}: {code:?}");
            assert_eq!(code.1.contains("HOME"), !starts, "{home:?}: {code:?}");
        }
    }

    /// Runs itself again, because the note goes to the stderr of the process.
    /// VERIFIES setup:status-names-each-listener
    #[test]
    fn only_a_start_on_the_host_looks_for_the_gateway() {
        const AGAIN: &str = "AGAIN";
        let files = user("services.firecrawl = {}\n");
        match std::env::var(AGAIN).as_deref() {
            Ok("host") => {
                given(&files, &[]);
                return;
            }
            Ok(_) => {
                let git = FakeGit::default();
                let variable = |name: &str| (name == "HOME").then(|| "/h".into());
                let context = Context::new(&files, &git, &variable).expect("a context");
                inside(&context, None, &["true".into()]).expect("a command");
                return;
            }
            Err(_) => {}
        }
        let name = "services::session::tests::only_a_start_on_the_host_looks_for_the_gateway";
        for side in ["host", "jail"] {
            let output = std::process::Command::new(std::env::current_exe().expect("the tests"))
                .args(["--exact", name])
                .env(AGAIN, side)
                .output()
                .expect("an end");
            let text = String::from_utf8_lossy(&output.stderr);
            assert!(output.status.success(), "{side}: {text}");
            assert_eq!(
                text.contains("the gateway does not run"),
                side == "host",
                "{text}"
            );
        }
    }

    /// VERIFIES jail:failed-start-runs-nothing
    #[test]
    fn an_old_bwrap_does_not_work() {
        for (version, is_new) in [
            (Some("bubblewrap 0.12.0\n"), true),
            (Some("bubblewrap 0.13.1"), true),
            (Some("bubblewrap 1.0.0"), true),
            (Some("bubblewrap 0.9.0"), false),
            (Some("bubblewrap 0.8.0"), false),
            (Some("something"), false),
            (None, false),
        ] {
            let why = works(version).err().map(|why| why.to_string());
            assert_eq!(why.is_none(), is_new, "{version:?}");
            assert!(why.is_none_or(|why| why.contains("`bwrap` 0.12.0 or later")));
        }
    }
}
