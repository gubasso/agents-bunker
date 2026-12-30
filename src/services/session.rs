//! The start of a session in the jail.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::path::{Path, PathBuf};

use crate::adapters::bubblewrap::{Bubblewrap, Cause, End, Failure, Start, Token, Variables};
use crate::adapters::git::is_own;
use crate::adapters::secret;
use crate::catalog::check::Agent;
use crate::catalog::entries::{Catalog, Kind};
use crate::catalog::types::{AgentFile, ClientFile};
use crate::config::types::{Processes, SecretSource};
use crate::config::values::{Scope, Values};
use crate::context::{Context, JAIL, folder_of};
use crate::domain::commondir::{OWN, line_against};
use crate::domain::key::printable;
use crate::domain::layout::{
    Argument, Entry, Host, Node, Open, Refusal, Role, behind_links, broken_link, layout,
    link_below, places, real, real_place,
};
use crate::domain::lines::{List, SKIPPED};
use crate::domain::socket;
use crate::domain::text::{PathText, VariableName};
use crate::error::AppError;
use crate::output;
use crate::services::folders::{DATA, Folders, covers, host_logins, own, put_line};
use crate::services::lists::{Lists, Named, Places, is_project, place, projects_of, variable_of};
use crate::services::load::{Loaded, load};
use crate::services::project::Project;

/// The setting of the kernel that lets a command type into its terminal.
const TERMINAL_SETTING: &str = "/proc/sys/dev/tty/legacy_tiocsti";

/// The oldest `bwrap` that follows no planted link while it builds the jail.
const OLDEST: [u32; 3] = [0, 12, 0];

/// The folders of the system that each session reads.
const SYSTEM: [&str; 11] = [
    "/usr",
    "/etc",
    "/var",
    "/sys",
    "/opt",
    "/nix",
    "/bin",
    "/sbin",
    "/lib",
    "/lib64",
    "/run/current-system",
];

/// The state folder of the program. It holds the tokens and the empty file.
const STATE: &str = "$XDG_STATE_HOME/agents-bunker";

/// The parts of the git folder that a session reads.
const GIT: [&str; 5] = ["config", "ignore", "attributes", "hooks", "allowed_signers"];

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
    paths.notes.iter().for_each(|note| output::note(note));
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
        loaded.agree(Some(name))?;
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

/// The name of the agent file for a command. Among several files for it, the one
/// with the name of the command counts.
/// SATISFIES agents:profile-is-chosen-by-name-or-command
fn agent_of(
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
struct Agents<'a> {
    /// The agent of the command.
    started: Option<Agent<'a>>,
    /// Each agent of the configuration.
    listed: Vec<Agent<'a>>,
    /// The name of each one that gets a login token from a variable.
    with_token: BTreeSet<&'a str>,
}

impl<'a> Agents<'a> {
    fn new(loaded: &'a Loaded, started: Option<&'a str>) -> Self {
        let listed = loaded.config.agents.iter();
        Self {
            started: started.map(|name| loaded.used.agent(name)),
            listed: listed.map(|name| loaded.used.agent(name)).collect(),
            with_token: BTreeSet::new(),
        }
    }

    /// Each agent, the one of the command first.
    fn all(&self) -> impl Iterator<Item = &Agent<'a>> {
        self.started.iter().chain(&self.listed)
    }

    /// Finds each agent that gets a login token from the caller or from a file in use.
    /// SATISFIES agents:token-variable-is-handed-over
    fn find_tokens(&mut self, context: &Context<'_>, loaded: &Loaded, values: &Values) {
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
    fn command(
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
    fn variables(&self, values: &Values, folders: &Folders) -> Variables {
        let is_set = |name: &str| name == JAIL || values.of_variable(name).next().is_some();
        let own = self.started.iter().flat_map(Agent::env);
        let own = own.map(|(name, value)| (name.into(), value.into()));
        own.chain(folders.variables.clone())
            .filter(|(name, _): &(OsString, OsString)| !name.to_str().is_some_and(is_set))
            .collect()
    }

    /// Reads the login token of the command from its key, where no variable gives one.
    /// SATISFIES tokens:agent-login-has-a-source
    fn read_source(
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
    fn take_token(&self, variables: &mut Variables, of_source: Option<OsString>) -> Option<Token> {
        let started = self.started.as_ref()?;
        let value = variables.remove(&OsString::from(started.token_env()?));
        let value = value.filter(|it| !it.is_empty()).or(of_source)?;
        let variable = started.pipe_env().filter(|name| *name != JAIL)?.to_owned();
        Some(Token { variable, value })
    }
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
    for name in removed.chain(tokens).chain(socket::VARIABLES) {
        variables.remove(&OsString::from(name));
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

/// What a session writes because of its start folder.
#[derive(Default)]
struct WriteSet {
    /// The start folder and the places of its repository.
    places: Vec<PathBuf>,
    /// The folder around the main checkout, which takes new entries.
    beside: Option<PathBuf>,
    /// Each entry of that folder that stays read-only.
    closed: Vec<PathBuf>,
    notes: Vec<String>,
}

impl WriteSet {
    fn entries(&self) -> impl Iterator<Item = Entry> {
        let entry = |role: Role| {
            move |path: &PathBuf| Entry {
                path: path.clone(),
                role: role.clone(),
            }
        };
        let open = self.places.iter().chain(&self.beside);
        let open = open.map(entry(Role::Writable));
        open.chain(self.closed.iter().map(entry(Role::ReadOnly)))
    }
}

/// The path of each entry of a folder.
pub fn joined(folder: &Path, entries: Vec<(OsString, bool)>) -> Vec<(PathBuf, bool)> {
    let entries = entries.into_iter();
    let entries = entries.map(|(name, is_folder)| (folder.join(name), is_folder));
    entries.collect()
}

/// Tells whether a place is the entry of a linked worktree in its git folder.
fn is_entry(place: &Path, host: &Host<'_>) -> bool {
    let is_listed = place.parent().is_some_and(|it| it.ends_with("worktrees"));
    is_listed && host(&place.join("gitdir")) != Node::Missing
}

/// The other way out for a login file whose agent file names a variable for a token.
const TOKEN: &str = ", or use a login token and delete the login file";

/// What each line of `write` counts for, where a link must stay as it is.
const COUNTS: &str = "A line of write with a wildcard counts for the whole folder before it, and \
    one with no folder in front for each folder that matches.";

/// Each path that the default layout, the configuration, and the agents name.
struct Paths<'a> {
    context: &'a Context<'a>,
    entries: Vec<Entry>,
    named: Vec<Named>,
    folders: &'a Folders,
    /// Each file with a secret, the agent file or the service that hides it, and in
    /// `text` a way out that only this one has.
    hiding: Vec<Named>,
    /// The real place of each login file of the host.
    logins: BTreeSet<PathBuf>,
    /// What the user must know about these paths.
    notes: Vec<String>,
    /// Each line of the lists.
    lists: Places,
    /// The folders of `jail.projects`.
    projects: Vec<PathBuf>,
    /// The configuration sets `jail.projects`.
    has_projects: bool,
    /// Each file and folder of a main checkout that the session only reads.
    guarded: Vec<String>,
}

impl<'a> Paths<'a> {
    fn new(
        context: &'a Context<'a>,
        own: &'a [Context<'a>],
        loaded: &Loaded,
        agents: &Agents<'_>,
        folders: &'a Folders,
        main: &Path,
        program: Option<PathBuf>,
    ) -> Result<Self, AppError> {
        let mut paths = Self {
            context,
            entries: Vec::new(),
            named: Vec::new(),
            hiding: Vec::new(),
            logins: host_logins(context, loaded),
            folders,
            notes: Vec::new(),
            lists: Places::default(),
            projects: Vec::new(),
            has_projects: loaded.document.line(&["jail", "projects"]).is_some(),
            guarded: Vec::new(),
        };
        // SATISFIES agents:agent-project-files-are-protected
        let of_agents = loaded.used.every_agent.values();
        let guarded = of_agents.flat_map(|file| &file.protected_project_files);
        let guarded = guarded.chain(&loaded.config.jail.protected_project_files);
        paths.guarded = guarded.map(|name| name.as_str().to_owned()).collect();
        paths.defaults(program);
        paths.configuration(loaded);
        paths.sockets();
        paths.lists(loaded)?;
        for (name, service) in &loaded.config.services {
            let owner = format!("`services.{}`", printable(name));
            for text in service.secret_files() {
                if let Some(path) = place(context, text)? {
                    paths.conceal(&owner, path, "");
                }
            }
        }
        for (name, source) in &loaded.config.logins {
            if let SecretSource::File(text) = source
                && let Some(path) = place(context, text.as_str())?
            {
                paths.conceal(&format!("`logins.{}`", printable(name)), path, "");
            }
        }
        let mut clients = Vec::new();
        // Each agent has its own context, because its keys stand for a folder.
        for (agent, own) in agents.all().zip(own) {
            paths.context = own;
            let mut hidden = Vec::new();
            for (number, (_, file)) in agent.files().rev().enumerate() {
                let places = hidden_folders(context, [file])?.into_iter();
                hidden.extend(places.map(|path| (number, end_of(context, &path))));
            }
            // A folder of the sessions can stand at this place.
            hidden.retain(|(_, place)| !folders.places.contains_key(place));
            let lists = agent.files().rev().map(|(name, file)| {
                let name = format!("`agents/{}`", printable(name));
                (Some(name), &*file.show, &*file.write)
            });
            // The lines of a file that another one in use extends stand in the rules of that one.
            // An own file with the name of the shipped one that it extends is no other file.
            // SATISFIES agents:agent-file-extends-another
            let mut others = agents.all().filter(|it| it.name() != agent.name());
            if !others.any(|it| it.files().any(|(name, _)| name == agent.name())) {
                paths.lines(&lists.collect::<Vec<_>>(), hidden)?;
            }
            // In one file, the last entry wins, because the one of a shipped file comes first.
            let files = agent.files().map(|(_, file)| file.session_files.iter());
            clients.extend(files.flat_map(Iterator::rev).map(|client| (own, client)));
        }
        // A login with no reason comes again below, with the name of its own file.
        let shown = paths.agents(loaded, agents, own)?;
        paths.context = context;
        // Each session hides the logins of each agent, at the places of the caller.
        // SATISFIES agents:login-is-hidden-where-possible
        for (name, file) in &loaded.used.every_agent {
            let agent = loaded.used.agent(name);
            for login in &file.login.files {
                // A wrong variable stops nothing.
                let path = place(context, login.as_str()).ok().flatten();
                if let Some(path) = path.filter(|it| !shown.contains(&end_of(context, it))) {
                    // SATISFIES tokens:secret-file-is-hidden-in-the-jail
                    let mut lines = paths.lists.named.iter().map(|it| &it.named);
                    let line = lines
                        .find(|it| it.list == "`jail.write`" && path.starts_with(&it.path))
                        .filter(|_| covers(context, &agent, login))
                        .map(|it| printable(&it.text));
                    let way_out = line.map_or_else(String::new, |line| {
                        let put = put_line(loaded, agent.name(), &line);
                        format!(", or take `{line}` out of `jail.write` and {put}")
                    });
                    paths.conceal_login(&agent, path, &way_out);
                }
            }
        }
        // Another session can turn a link on the way, so each place that some session
        // writes counts. A line that shows only a link to the file counts too, and a
        // missing file.
        // SATISFIES tokens:secret-file-is-hidden-in-the-jail
        let open = open_places(context, loaded)?;
        for file in &paths.hiding {
            let (end, _, link) = open.real(&file.path, &|it| context.files.node(it));
            if let Some(link) = link {
                return Err(paths.changeable(file.path.clone(), link));
            }
            if paths.named(&end, paths.all_named()).is_some() {
                return Err(paths.listed(&end));
            }
        }
        // The file of the agent that starts comes first, and wins.
        // SATISFIES agents:agent-file-extends-another
        let of_tools = loaded.listed_tools().flat_map(|file| &file.session_files);
        clients.extend(of_tools.map(|client| (context, client)));
        paths.clients(&clients, main)?;
        paths.note();
        Ok(paths)
    }

    /// What the jail shows at a path of the host.
    fn node(&self, path: &Path) -> Node {
        self.context.files.node(&self.folders.real(path))
    }

    fn behind_links(&self, path: &Path) -> Node {
        behind_links(path, &|it| self.node(it))
    }

    fn add(&mut self, path: impl Into<PathBuf>, role: Role) {
        let path = path.into();
        self.entries.push(Entry { path, role });
    }

    /// SATISFIES jail:layout-has-safe-defaults
    /// SATISFIES tokens:secret-file-is-hidden-in-the-jail
    fn defaults(&mut self, program: Option<PathBuf>) {
        for path in SYSTEM {
            self.add(path, Role::ReadOnly);
        }
        self.add("/etc/resolv.conf", Role::NameServers);
        self.add("/dev", Role::Devices);
        self.add("/proc", Role::Processes);
        self.add("/tmp", Role::Private);
        self.add("/run", Role::Private);
        for name in ["$XDG_RUNTIME_DIR", "~"] {
            let folder = self.context.path(name);
            if let Some(folder) = folder.filter(|folder| folder.is_absolute()) {
                self.add(folder, Role::Private);
            }
        }
        if let Some(program) = program {
            self.add(program, Role::ReadOnly);
        }
        if let Some(file) = self.context.path("~/.gitconfig") {
            self.add(file, Role::Git);
        }
        if let Some(file) = self.context.path("~/.git-credentials") {
            self.add(file, Role::Login);
        }
        let git = self.context.folder.with_file_name("git");
        let parts = self.inside(GIT.iter().map(|name| git.join(name)).collect());
        self.hide(&git, parts, git.join("credentials"), Role::Login);
    }

    /// Keeps a file of the host out of the session. A private folder with only the
    /// visible entries stands in the place of the folder, because a mask over the
    /// one file ends when the host replaces the file. The git folder is always
    /// such a folder. Each other one is, where the session reads it.
    /// SATISFIES jail:layout-has-safe-defaults
    /// SATISFIES tokens:secret-file-is-hidden-in-the-jail
    fn hide(&mut self, folder: &Path, visible: Vec<PathBuf>, file: PathBuf, role: Role) {
        // A refusal names the folder before its parts.
        if role == Role::Login {
            self.add(folder, Role::Sealed);
            self.add(file, role);
            for path in visible {
                self.add(path, Role::Git);
            }
        } else {
            let names = visible.iter().filter_map(|path| path.file_name());
            self.add(folder, Role::Covered(names.map(PathBuf::from).collect()));
            self.add(file, role);
        }
    }

    /// These paths, and each path in the folders of them.
    fn inside(&self, mut open: Vec<PathBuf>) -> Vec<PathBuf> {
        let mut paths = Vec::new();
        while let Some(path) = open.pop() {
            if self.context.files.node(&path) == Node::Folder {
                open.extend(self.beside(&path));
            }
            paths.push(path);
        }
        paths
    }

    /// Each path in a folder.
    fn beside(&self, folder: &Path) -> Vec<PathBuf> {
        let names = self.context.files.names(folder).unwrap_or_default();
        names.into_iter().map(|name| folder.join(name)).collect()
    }

    /// The git folder that the `.git` file of a worktree names, and the common one
    /// of all worktrees. A session that can write one of them can record a change.
    /// SATISFIES tokens:secret-file-is-hidden-in-the-jail
    fn git_folders(&self, folder: &Path) -> Vec<PathBuf> {
        let files = self.context.files;
        let named = |file: PathBuf| {
            // A link on the way to the git folder can be one of the user.
            let file = places(&file, &|it| files.node(it)).pop()?;
            let text = files.line(&file)?;
            let name = text.strip_prefix("gitdir:").map_or(&*text, str::trim_start);
            Some(file.parent()?.join(name))
        };
        let mut above = folder.ancestors().map(|folder| folder.join(".git"));
        let own = above.find(|git| files.node(git) != Node::Missing);
        let own = own.and_then(named);
        let common = own.as_ref().map(|own| own.join("commondir"));
        let common = common.and_then(named);
        common.into_iter().chain(own).collect()
    }

    /// Hides a file at each of its places, or puts a client file at its first one.
    fn cover(&mut self, path: &Path, role: &Role) {
        let mut places = places(path, &|it| self.node(it));
        if *role != Role::Secret {
            places.truncate(1);
        }
        for place in places {
            let folder = place.parent().unwrap_or(&place).to_owned();
            let visible = self.beside(&folder);
            if *role == Role::Secret {
                for git in self.git_folders(&folder) {
                    self.add(git, Role::GitOf(place.clone()));
                }
            }
            self.hide(&folder, visible, place, role.clone());
        }
    }

    /// Hides a file with a secret of `owner`, and keeps its other way out.
    fn conceal(&mut self, owner: &str, path: PathBuf, way_out: &str) {
        self.cover(&path, &Role::Secret);
        let (list, text) = (owner.to_owned(), way_out.to_owned());
        self.hiding.push(Named { list, text, path });
    }

    /// Hides a login file of an agent. A missing one stops no start, and it stays
    /// absent where the session only reads its folder.
    /// SATISFIES tokens:secret-file-is-hidden-in-the-jail
    fn conceal_login(&mut self, agent: &Agent<'_>, path: PathBuf, way_out: &str) {
        // A folder of the sessions can stand at this place.
        let on_host = real(&path, false, &|it| self.context.files.node(it)).1;
        if on_host != Node::Missing || real(&path, false, &|it| self.node(it)).1 != Node::Missing {
            let owner = format!("`agents/{}`", printable(agent.name()));
            let token = agent.token_env().map_or("", |_| TOKEN);
            return self.conceal(&owner, path, &format!("{token}{way_out}"));
        }
        let folder = end_of(self.context, path.parent().unwrap_or(&path));
        let names = self.beside(&folder).into_iter();
        let names = names.filter_map(|it| Some(it.file_name()?.into()));
        self.add(folder, Role::Covered(names.collect()));
    }

    /// Shows the client files of each agent and of each tool.
    /// SATISFIES tools:listed-tool-opens-in-each-session
    fn clients(
        &mut self,
        clients: &[(&Context<'_>, &ClientFile)],
        main: &Path,
    ) -> Result<(), AppError> {
        // The text stands inside a string of the client file.
        let main = main.to_string_lossy().replace('\\', r"\\");
        let main = main.replace('"', "\\\"");
        let mut seen = BTreeSet::new();
        for (context, client) in clients {
            let Some(path) = place(context, client.path.as_str())? else {
                continue;
            };
            if seen.insert(end_of(context, &path)) {
                let text = client.content.replace("{main_checkout}", &main);
                self.cover(&path, &Role::Client(text));
            }
        }
        Ok(())
    }

    /// Opens the paths of each agent file in use, and hides or shows its login. Returns the
    /// real place of each login that it shows.
    /// SATISFIES agents:listed-agents-open-in-each-session
    fn agents(
        &mut self,
        loaded: &Loaded,
        agents: &Agents<'_>,
        own: &'a [Context<'a>],
    ) -> Result<BTreeSet<PathBuf>, AppError> {
        let mut shown_logins = BTreeSet::new();
        // SATISFIES agents:token-variable-is-handed-over
        let mut needless = BTreeMap::new();
        // A key counts as a token, also where the session does not read its source.
        let has_token = |name: &str| {
            agents.with_token.contains(name) || loaded.config.logins.contains_key(name)
        };
        let all = agents.all().zip(own);
        for (agent, own) in all.filter(|(it, _)| has_token(it.name())) {
            let logins = agent.login_files();
            for login in logins.filter(|it| !self.folders.is_other(own, agent, it)) {
                let path = place(own, login.as_str())?;
                needless.extend(path.map(|it| (end_of(own, &it), agent.name())));
            }
        }
        for place in &self.folders.paths {
            let end = end_of(self.context, place);
            if needless.keys().any(|it| it.starts_with(&end)) {
                // The session finds an empty folder that it cannot write.
                self.add(place, Role::Unopened);
                self.add(end, Role::Sealed);
            } else {
                self.add(place, Role::Moved);
            }
        }
        for (index, (agent, own)) in agents.all().zip(own).enumerate() {
            self.context = own;
            let is_started = index == 0 && agents.started.is_some();
            let (mut found, mut missing, mut hidden_by) = (false, None, None);
            let owner = format!("`agents/{}`", printable(agent.name()));
            let logins = agent.login_files();
            for login in logins.filter(|it| !self.folders.is_other(own, agent, it)) {
                let Some(path) = place(own, login.as_str())? else {
                    continue;
                };
                // SATISFIES agents:login-is-hidden-where-possible
                let end = end_of(own, &path);
                let is_covered = covers(own, agent, login);
                let of_token = needless.get(&end).filter(|_| is_covered);
                if !is_covered || of_token.is_some() {
                    self.conceal_login(agent, path, "");
                    hidden_by = hidden_by.or(of_token);
                    continue;
                }
                shown_logins.insert(end.clone());
                // SATISFIES jail:links-stay-links
                if let Some(link) = link_below(&path, &self.projects, &|it| self.node(it)) {
                    self.lists.add_behind(&path, &link, &end, List::Write);
                // SATISFIES agents:needed-login-is-an-accepted-risk
                } else if self.behind_links(&path) != Node::Missing {
                    let list = format!("the login of {owner}");
                    let writes = self.folders.around(&end).is_some() || self.opens(&end);
                    let role = if writes {
                        Role::Writable
                    } else {
                        Role::Followed
                    };
                    self.text(&list, login.as_str(), role)?;
                    found = true;
                } else {
                    let end = places(&path, &|it| self.node(it)).pop().unwrap_or(path);
                    let given = self.folders.around(&end).map(|(it, _)| it.to_owned());
                    // A folder of the caller has only its variable.
                    let named = self.folders.variables.values();
                    let mut named = named.map(|it| end_of(own, Path::new(it)));
                    missing = given.or_else(|| named.find(|it| end.starts_with(it)));
                }
            }
            // SATISFIES agents:sessions-have-a-folder-of-their-own
            let is_without = is_started && !found && !has_token(agent.name());
            if let (true, Some(other)) = (is_without, hidden_by) {
                let (name, other) = (printable(agent.name()), printable(other));
                self.notes.push(format!(
                    "the token of the agent {other} hides the login of the agent {name}, so a login \
                     in this session does not stay. Set a token under `logins.{name}`, or take \
                     {other} out of `agents`"
                ));
            } else if let (true, false, Some(folder), Some(reason)) =
                (is_started, found, missing, agent.visible_reason())
            {
                let (reason, folder) = (reason.trim_end_matches('.'), shown(&folder));
                let note = format!("{reason}. The folder of the sessions is {folder}");
                self.notes.push(printable(&note));
            }
        }
        Ok(shown_logins)
    }

    /// Each path that a list or a line names.
    fn all_named(&self) -> impl Iterator<Item = &Named> {
        self.named
            .iter()
            .chain(self.lists.named.iter().map(|it| &it.named))
    }

    /// The first line that opens a file, or a link to it.
    fn named<'n>(
        &self,
        path: &PathBuf,
        lists: impl Iterator<Item = &'n Named>,
    ) -> Option<&'n Named> {
        let host = |it: &Path| self.context.files.node(it);
        let mut lists = lists.filter(|named| !named.text.starts_with('!'));
        lists.find(|named| places(&named.path, &host).contains(path))
    }

    /// SATISFIES jail:read-only-inside-writable
    fn changeable(&self, path: PathBuf, link: PathBuf) -> AppError {
        // The file that names a login comes after an agent that extends it.
        let mut lists = self.all_named().chain(self.hiding.iter().rev());
        let Some(named) = lists.find(|named| named.path == path) else {
            return AppError::ChangeableLink { path, link };
        };
        let real = |path| shown(&end_of(self.context, path));
        let (mark, text) = named
            .text
            .strip_prefix('!')
            .map_or(("", &*named.text), |it| ("!", it));
        let end = if text.ends_with('/') { "/" } else { "" };
        let next = if named.list == "jail.projects" && !self.has_projects {
            format!(
                "write `jail.projects = [\"{}\"]` in the configuration",
                real(&path)
            )
        } else if self.hiding.iter().any(|file| file.path == path) {
            let is_agent = named.list.starts_with("`agents/");
            let copy = if is_agent { "an own agent file " } else { "" };
            format!(
                "write the real place {} in {copy}{}, or move the link to a place that does \
                         not count for this stop. {COUNTS}",
                real(&path),
                named.list
            )
        } else {
            format!(
                "write `{mark}{}{end}` in place of `{}` in {}, or, where a list opens the \
                         folder of the link for writing, open only the parts of it that do not \
                         hold the link",
                real(&path),
                printable(&named.text),
                named.list
            )
        };
        AppError::Refused {
            message: format!(
                "the path {} leads through the link {} to {}, and a command in the \
                         jail can change the link",
                shown(&path),
                shown(&link),
                real(&link)
            ),
            next: format!("make sure that the link leads to the right place, and {next}"),
        }
    }

    /// The refusal of a line that opens the place of a secret file.
    /// SATISFIES tokens:secret-file-is-hidden-in-the-jail
    fn listed(&self, path: &PathBuf) -> AppError {
        let line = self.named(path, self.all_named());
        let list = line.map_or("a list", |line| &line.list);
        let text = line.map_or_else(|| shown(path), |line| printable(&line.text));
        let hides = self.named(path, self.hiding.iter());
        let (given, owner) =
            hides.map_or((path, "an agent file"), |file| (&file.path, &*file.list));
        // Nobody can take a login out of the list of a shipped file.
        let next = if list.starts_with("the login of") {
            "take one of the two agents out of `agents`, and not the one that the session starts"
                .to_owned()
        } else {
            format!("take `{text}` out of {list}")
        };
        AppError::Refused {
            message: format!(
                "{} is a secret file that {owner} hides, and {list} opens it with `{text}`",
                shown(given)
            ),
            next,
        }
    }

    fn refused(&self, why: Refusal) -> AppError {
        match why {
            // SATISFIES jail:read-only-inside-writable
            Refusal::ChangeableLink { path, link } => self.changeable(path, link),
            Refusal::Login { path, folder } => {
                let list = self.named(&path, self.all_named());
                let list = list.map(|named| format!(", and take it out of {}", named.list));
                AppError::Refused {
                    message: format!(
                        "{} is a login file, and a session would see it in the folder {}",
                        shown(&path),
                        shown(&folder)
                    ),
                    next: format!("move it out of this folder{}", list.unwrap_or_default()),
                }
            }
            Refusal::Creatable(kind, path) => AppError::Creatable(kind, path),
            Refusal::ListedSecret(path) => self.listed(&path),
            Refusal::Secret { path, place, what } => {
                let hides = self.named(&path, self.hiding.iter());
                let (given, owner, way_out) = hides.map_or((&path, "an agent file", ""), |file| {
                    (&file.path, &*file.list, &*file.text)
                });
                let is_login = owner.starts_with("`agents/");
                let example = if is_login && what == "repository" {
                    ", for example with a real folder at the place of the link, and link only the \
                     other files in it"
                } else {
                    ""
                };
                AppError::Refused {
                    message: format!(
                        "the secret file {} of {owner} is at {}, and a session can write in its \
                         {what} {}",
                        shown(given),
                        shown(&path),
                        shown(&place)
                    ),
                    next: format!("move the file out of this {what}{example}{way_out}"),
                }
            }
            Refusal::Client { path, folder } => AppError::Refused {
                message: format!(
                    "the jail has its own file at {}, and a session can write in the folder {}",
                    shown(&path),
                    shown(&folder)
                ),
                next: "take the folder out of the list that makes it writable".to_owned(),
            },
            Refusal::NoFolder(folder) => AppError::Jail {
                message: format!(
                    "the jail has its own file in the folder {}, which does not exist",
                    shown(&folder)
                ),
                next: "create the folder".to_owned(),
            },
            // SATISFIES jail:user-extends-the-layout
            Refusal::TooMany(closed, variables, most) => AppError::Refused {
                message: format!(
                    "the session hides or protects too many files and folders ({closed}) \
                     beside its variables ({variables})"
                ),
                next: "hide a folder in place of its files, use a narrower line of `write`, \
                       or set fewer variables"
                    .to_owned()
                    + &most.map_or_else(String::new, |(folder, count)| {
                        format!(
                            ". {} holds the most of them ({count}), so you can also delete or \
                             move what does not belong there",
                            shown(&folder)
                        )
                    }),
            },
            Refusal::BrokenLink { path, link, place } => AppError::Jail {
                message: format!(
                    "the way to the writable path {} has the link {}, which leads to {}, and \
                     nothing is there",
                    shown(&path),
                    shown(&link),
                    shown(&place)
                ),
                next: "create what the link leads to, or correct the link".to_owned(),
            },
            Refusal::Missing(path) => {
                let named = self.all_named().find(|named| named.path == path);
                let variable = named.and_then(|named| variable_of(self.context, &named.text));
                let of_variable = variable
                    .map(|(name, value)| format!(" (the variable {name} holds {})", shown(&value)));
                let is_folder = named.is_some_and(|named| named.text.ends_with('/'));
                let kind = if is_folder { "folder" } else { "file" };
                AppError::Jail {
                    message: format!(
                        "the writable {kind} {} does not exist{}",
                        shown(&path),
                        of_variable.unwrap_or_default()
                    ),
                    next: "run `agents-bunker setup --yes`, or take it out of its list".to_owned(),
                }
            }
        }
    }

    /// The next session trusts each file of a catalog folder, so a folder with no
    /// file is closed too.
    /// SATISFIES config:configuration-is-read-only-in-the-jail
    fn configuration(&mut self, loaded: &Loaded) {
        let folder = &self.context.folder;
        self.add(folder.clone(), Role::ConfigurationFolder);
        for kind in Kind::ALL {
            self.add(folder.join(kind.name()), Role::ConfigurationFolder);
        }
        let mut places = vec![self.context.file.clone()];
        let of_user = loaded.catalog.iter().filter(|(.., entry)| entry.of_user);
        places.extend(of_user.map(|(.., entry)| PathBuf::from(entry.origin())));
        for place in places {
            self.add(place, Role::Configuration);
        }
    }

    /// Hides each socket of the host, also inside an open folder.
    /// SATISFIES jail:host-sockets-are-closed
    fn sockets(&mut self) {
        for path in socket::paths(&|name| (self.context.variable)(name)) {
            self.add(path, Role::Hidden);
        }
    }

    /// Closes the folders of the program, and adds each list.
    /// SATISFIES tokens:secret-file-is-hidden-in-the-jail
    /// SATISFIES agents:sessions-have-a-folder-of-their-own
    fn lists(&mut self, loaded: &Loaded) -> Result<(), AppError> {
        for text in [STATE, DATA] {
            let (free, is_created) = (Vec::new(), true);
            self.text("the program", text, Role::Masked { free, is_created })?;
        }
        let jail = &loaded.config.jail;
        self.folders("jail.projects", &jail.projects, &Role::Projects)?;
        self.folders("jail.protected", &jail.protected, &Role::Protected)?;
        self.projects = projects_of(self.context, jail)?;
        // A session can lead such a folder to another place, so the start stops.
        // SATISFIES jail:read-only-inside-writable
        for path in &self.projects {
            if let Some(link) = link_below(path, &self.projects, &|it| self.node(it)) {
                return Err(self.changeable(path.clone(), link));
            }
        }
        self.lines(&[(None, &jail.show, &jail.write)], Vec::new())?;
        for (name, file) in &loaded.used.tools {
            let name = format!("`tools/{}`", printable(name));
            self.lines(&[(Some(name), &file.show, &file.write)], Vec::new())?;
        }
        Ok(())
    }

    /// Adds the lines of a file.
    fn lines(
        &mut self,
        lists: &[Lists<'_>],
        hidden: Vec<(usize, PathBuf)>,
    ) -> Result<(), AppError> {
        let (files, folders) = (self.context.files, self.folders);
        let node = |path: &Path| files.node(&folders.real(path));
        let list_of = |folder: &Path| {
            let entries = files.entries(&folders.real(folder))?;
            Ok(joined(folder, entries))
        };
        self.lists
            .add(self.context, lists, hidden, &self.projects, &node, &list_of)
    }

    /// Names what the lines close in another way than the user can expect.
    /// SATISFIES jail:user-extends-the-layout
    fn note(&mut self) {
        let mut notes = self.lists.notes(&|path| self.node(path));
        let unseen = self.lists.files.iter().flat_map(|file| &file.unseen);
        // The session sees no part of a folder that another file hides.
        let is_shown = |path: &Path| path.parent().is_some_and(|above| !self.lists.hides(above));
        let unseen = unseen.filter(|(folder, _)| is_shown(folder));
        let unseen: BTreeMap<_, _> = unseen.map(|(folder, why)| (folder, why)).collect();
        if let Some((first, why)) = unseen.first_key_value() {
            notes.push(format!(
                "the program closes {} folders whole, because it cannot see all of their content. \
                 The first one is {} ({why}). Give yourself the rights to list and to enter them, \
                 and start again",
                unseen.len(),
                shown(first)
            ));
        }
        self.notes.extend(notes);
    }

    /// The paths of the program and those of the lists, for a session that starts in
    /// this folder. What the program hides or protects wins over each line. `new`
    /// gets each path that the program creates and the session only reads.
    /// SATISFIES jail:missing-path-is-handled-by-its-kind
    /// SATISFIES jail:user-extends-the-layout
    fn all(
        &mut self,
        start: &Path,
        new: &mut Vec<(PathBuf, Node)>,
    ) -> Result<Vec<Entry>, AppError> {
        self.judge_start(start)?;
        let node = |path: &Path| self.node(path);
        let end = |entry: &Entry| real(&entry.path, true, &node).0;
        let stays = |entry: &&Entry| {
            let is_shown = matches!(
                entry.role,
                Role::ReadOnly
                    | Role::Followed
                    | Role::Writable
                    | Role::Moved
                    | Role::Protected
                    | Role::Projects
                    | Role::Configuration
                    | Role::ConfigurationFolder
                    | Role::Git
                    | Role::NameServers
                    | Role::Sealed
            );
            !is_shown || !self.lists.hides(&end(entry))
        };
        let mut entries: Vec<Entry> = self.entries.iter().filter(stays).cloned().collect();
        let own = [
            &self.context.folder,
            &self.context.folder.with_file_name("git"),
        ];
        let mut kept: BTreeSet<PathBuf> = own.map(|it| real(it, true, &node).0).into();
        let protected = self.entries.iter().filter(|it| it.role == Role::Protected);
        kept.extend(protected.map(&end));
        let mut set = self.write_set(start, &kept);
        // An agent file opens a login that no agent can hide.
        let logins = entries.iter_mut().filter(|it| it.role == Role::Writable);
        logins
            .filter(|it| self.is_kept(&end(it), &kept))
            .for_each(|it| it.role = Role::Followed);
        let is_secret = |entry: &&Entry| matches!(entry.role, Role::Secret | Role::Login);
        let secrets = self.entries.iter().filter(is_secret).map(&end).collect();
        let writes = |role: &Role| matches!(role, Role::Writable | Role::State(_));
        // SATISFIES agents:token-variable-is-handed-over
        let is_empty = |place: &Path| {
            let is_own = |it: &Entry| self.folders.places.contains_key(&it.path);
            let mut empty = self.entries.iter().filter(|it| it.role == Role::Sealed);
            empty.any(|it| is_own(it) && place.starts_with(&it.path))
        };
        for mut entry in self.lists.entries(&secrets, &node) {
            let (place, found) = real(&entry.path, true, &node);
            let is_missing = found == Node::Missing;
            // SATISFIES agents:needed-login-is-an-accepted-risk
            let is_login = is_missing && writes(&entry.role) && self.logins.contains(&place);
            if is_login || is_empty(&place) {
                continue;
            }
            let is_open = match entry.role {
                // A path that is needed and missing stops the start, also here.
                Role::Writable => !is_missing,
                Role::State(_) => !is_missing || broken_link(&entry.path, &node).is_none(),
                _ => false,
            };
            if is_open && self.is_kept(&place, &kept) {
                if let (Role::State(kind), true) = (entry.role, is_missing) {
                    new.push((place, kind));
                }
                entry.role = Role::Followed;
            }
            entries.push(entry);
        }
        // SATISFIES write-set:patterns-open-more-folders
        let is_open = |it: &PathBuf| self.opens(it) && self.is_free(it, &kept);
        let of_projects = entries.iter_mut().filter(|it| it.role == Role::Projects);
        of_projects
            .filter(|it| set.beside.as_ref() == Some(&end(it)) || is_open(&end(it)))
            .for_each(|it| it.role = Role::Writable);
        // A guarded path comes last, so each other reason to close it counts first.
        let projects = self.projects.iter().map(|it| end_of(self.context, it));
        let projects: Vec<PathBuf> = projects.collect();
        let is_project =
            |it: &PathBuf| projects.iter().any(|top| it.starts_with(top)) && self.opens(it);
        let is_open = |it: &&Entry| matches!(it.role, Role::Writable | Role::State(_));
        let open = entries.iter().filter(is_open);
        let open = open.map(&end).filter(is_project);
        // Inside a checkout, only a line opens a nested repository.
        let top = set.places.iter().filter(|it| start.starts_with(it)).min();
        let open = open.chain(top.filter(|it| *it == start).cloned());
        let checkouts = self.checkouts(open.collect(), &set.places, &kept);
        entries.extend(set.entries());
        entries.extend(self.guards(checkouts, &set.places, &mut set.notes)?);
        for text in [STATE, DATA] {
            let own = place(self.context, text)?.unwrap_or_default();
            let own = real(&own, true, &node).0;
            let stays = |end: &Path| {
                !end.starts_with(&own) || end == own || self.folders.around(end).is_some()
            };
            new.retain(|(path, _)| stays(path));
            entries.retain(|entry| stays(&end(entry)));
        }
        self.notes.extend(set.notes);
        // SATISFIES jail:links-stay-links
        let behind = self.lists.behind.iter().filter(|(place, list, _)| {
            let is_in = |it: &PathBuf| place.starts_with(it);
            let writes = self.opens(place) || set.places.iter().any(is_in);
            match list {
                List::Write => !(writes && self.is_free(place, &kept)),
                List::Show => !self.shows(place) && !SYSTEM.iter().any(|it| place.starts_with(it)),
            }
        });
        let behind: Vec<String> = behind.map(|(.., note)| note.clone()).collect();
        self.notes.extend(behind);
        Ok(entries)
    }

    /// Tells whether one of the folders `kept` keeps a place read-only. A place of the
    /// program itself below such a folder is the exception, so the closest one decides.
    /// SATISFIES jail:read-only-inside-writable
    fn is_kept(&self, place: &Path, kept: &BTreeSet<PathBuf>) -> bool {
        let is_own = |it: &Path| self.folders.places.contains_key(it);
        let mut above = place.ancestors();
        let above = above.find(|it| kept.contains(*it) || is_own(it));
        above.is_some_and(|it| kept.contains(it))
    }

    /// Tells whether no line and no folder of `kept` closes a place.
    fn is_free(&self, place: &Path, kept: &BTreeSet<PathBuf>) -> bool {
        let decision = self.lists.decide(place);
        let is_hidden = matches!(decision.role, Some(Role::Masked { .. }));
        !(decision.is_closed || is_hidden || self.is_kept(place, kept))
    }

    /// Tells whether a line opens a real place for writing.
    fn opens(&self, place: &Path) -> bool {
        self.lists.decide(place).role == Some(Role::Writable)
    }

    /// Tells whether a real place is strictly inside the projects.
    /// SATISFIES write-set:git-folders-stay-inside-the-projects
    fn is_in_projects(&self, place: &Path) -> bool {
        let projects = self.projects.iter().map(|it| end_of(self.context, it));
        let mut around = projects.filter(|it| place.starts_with(it)).peekable();
        around.peek().is_some() && around.all(|it| it != place)
    }

    /// Tells whether the projects or a line show a place.
    fn shows(&self, place: &Path) -> bool {
        let mut projects = self.projects.iter().map(|it| end_of(self.context, it));
        match self.lists.decide(place).role {
            Some(Role::Masked { .. }) => false,
            Some(Role::Shown | Role::ReadOnly | Role::Writable) => true,
            _ => projects.any(|it| place.starts_with(it)),
        }
    }

    /// Refuses a start in a folder that neither the projects nor a list shows.
    /// SATISFIES write-set:start-folder-is-inside-the-projects
    fn judge_start(&self, start: &Path) -> Result<(), AppError> {
        if self.shows(start) {
            return Ok(());
        }
        Err(AppError::Jail {
            message: format!(
                "a session does not see its start folder {}, because the folder is outside \
                 `jail.projects` or a `!` line hides it",
                shown(start)
            ),
            next: "start in a folder of the projects, or open this folder in the configuration \
                with `jail.show` or `jail.write`"
                .to_owned(),
        })
    }

    /// The places that this session writes because of its start folder. None of them is
    /// in a folder of `kept`.
    /// SATISFIES write-set:session-writes-its-repository
    /// SATISFIES write-set:session-writes-its-folder
    fn write_set(&self, start: &Path, kept: &BTreeSet<PathBuf>) -> WriteSet {
        let mut set = WriteSet::default();
        if !self.is_in_projects(start) {
            return set;
        }
        let is_free = |place: &Path| self.is_free(place, kept);
        // The start stopped already where the host has no git.
        let repository = self.context.git.repository(start, &self.projects);
        let repository = repository.unwrap_or_default().unwrap_or_default();
        set.places = repository.places;
        set.places.push(start.to_owned());
        set.places
            .retain(|place| self.is_in_projects(place) && is_free(place));
        set.notes.extend(repository.one_sided.map(|(link, place)| {
            format!(
                "{} leads to {}, which does not name it back, so the session can write there only \
                 where a line of `jail.write` opens it. \
                 If you moved a worktree, make sure that this is the right repository, and then \
                 run `git worktree repair` in the worktree",
                shown(&link),
                shown(&place)
            )
        }));

        // SATISFIES write-set:sibling-worktree-can-be-created
        let main = repository.main;
        let is_main = self.node(&main.join(".git")) != Node::Missing && self.is_in_projects(&main);
        let beside = main.parent().filter(|it| is_main && is_free(it));
        // Where the entries are not known, none of them can stay closed.
        let entries = beside.and_then(|it| Some((it, self.context.files.entries(it).ok()?)));
        if let Some((beside, entries)) = entries {
            let paths = joined(beside, entries).into_iter().map(|(path, _)| path);
            let is_closed = |path: &PathBuf| {
                let is_link = matches!(self.node(path), Node::Link(_));
                !(is_link || self.opens(path) || set.places.contains(path))
            };
            set.closed = paths.filter(is_closed).collect();
            set.beside = Some(beside.to_owned());
        }
        set
    }

    /// These places, and each first checkout or bare repository with a linked worktree
    /// below an open folder.
    /// The session cannot write in a closed folder, so the search skips it.
    /// SATISFIES write-set:git-hooks-stay-protected
    fn checkouts(
        &self,
        mut open: Vec<PathBuf>,
        places: &[PathBuf],
        kept: &BTreeSet<PathBuf>,
    ) -> BTreeSet<PathBuf> {
        // An open `.git` belongs to the checkout around it.
        let git = open.iter().filter(|it| it.ends_with(".git"));
        let git = git.filter_map(|it| it.parent()).map(Path::to_owned);
        let mut found: BTreeSet<PathBuf> = places.iter().cloned().chain(git).collect();
        let mut seen = BTreeSet::new();
        while let Some(folder) = open.pop() {
            if !seen.insert(folder.clone()) || !self.is_free(&folder, kept) {
                continue;
            }
            let mut entries = self.context.files.entries(&folder).unwrap_or_default();
            let holds = |it: &str| entries.iter().any(|(name, _)| name == it);
            if holds(".git") || holds("HEAD") && holds("worktrees") {
                found.insert(folder.clone());
                // The other projects are in a folder of the projects, also where it is a
                // repository itself.
                if self.is_in_projects(&folder) {
                    continue;
                }
            }
            entries.retain(|(name, is_folder)| *is_folder && !SKIPPED.iter().any(|it| name == it));
            open.extend(joined(&folder, entries).into_iter().map(|(path, _)| path));
        }
        found
    }

    /// The hooks, the configuration, and the listed files of these checkouts. `notes` gets
    /// each one that a link leads away, and one line on each repository with no protected
    /// `commondir`. It names the one of the start folder, which is in `places`, first.
    /// SATISFIES write-set:git-hooks-stay-protected
    /// SATISFIES write-set:protected-files-join-the-guard
    fn guards(
        &self,
        checkouts: BTreeSet<PathBuf>,
        places: &[PathBuf],
        notes: &mut Vec<String>,
    ) -> Result<Vec<Entry>, AppError> {
        let node = |path: &Path| self.node(path);
        let (mut paths, mut entries, mut open) = (BTreeSet::new(), Vec::new(), BTreeMap::new());
        for top in checkouts {
            let link = top.join(".git");
            let git = match node(&link) {
                Node::File => {
                    let text = self.context.files.line(&link);
                    let name = text.as_deref().and_then(|it| it.strip_prefix("gitdir:"));
                    let place = name.map(|it| top.join(it.trim_start()));
                    place.and_then(|it| real_place(&it, &self.projects, &node))
                }
                Node::Missing => {
                    let is_bare = ["HEAD", "worktrees"].map(|it| node(&top.join(it)));
                    (!is_bare.contains(&Node::Missing)).then(|| top.clone())
                }
                _ => Some(link.clone()),
            };
            let entry = git.as_deref().filter(|it| is_entry(it, &node));
            // Git could not remove a linked worktree with a closed file.
            if entry.is_none() && node(&link) != Node::Missing {
                let listed = self.guarded.iter();
                paths.extend(listed.map(|name| (top.join(name), false, None)));
            }
            let git = entry
                .and_then(|it| it.ancestors().nth(2))
                .or(git.as_deref());
            if let Some(git) = git.filter(|it| node(it) != Node::Missing) {
                paths.extend([
                    (git.join("hooks"), true, None),
                    (git.join("config"), false, None),
                    (git.join("config.worktree"), true, Some("")),
                ]);
                if real(git, false, &node) == (git.to_owned(), Node::Folder) {
                    let (config, common) = (git.join("config"), git.join("commondir"));
                    let content = |it: &Path| self.context.files.content(&self.folders.real(it));
                    let found = content(&config).map(|text| line_against(&text));
                    let config = shown(&config);
                    // No value of the line, because an address can hold a token.
                    let cause = |(_, number): (bool, usize)| {
                        format!(
                            "line {number} of {config} has a key `worktree`, a `bare` that is not \
                             plainly `false`, an include, a `]` in a name, a text behind a header, \
                             a last backslash, or no form of git"
                        )
                    };
                    let unread = || Some(format!("the program cannot read {config}"));
                    let why = found.map_or_else(unread, |found| found.map(cause));
                    let is_there = node(&common) != Node::Missing;
                    if is_there && (why.is_some() || !is_own(|| content(&common))) {
                        let message = format!("{} can mislead git", shown(&common));
                        let nothing = why.map(|why| format!("none: {why}. Change it on the host"));
                        let then = nothing.as_deref().unwrap_or("the right one");
                        let next = format!("delete it. The next start creates {then}");
                        return Err(AppError::Refused { message, next });
                    }
                    // The rule protects no git folder of a submodule.
                    let mut above = git.ancestors().filter(|it| it.ends_with("modules"));
                    let is_inner = above.any(|it| node(&it.with_file_name("HEAD")) == Node::File);
                    let is_silent = is_inner || found.flatten().is_some_and(|it| it.0);
                    let key = (!places.contains(&top), common.clone());
                    match why {
                        None => drop(paths.insert((common, true, Some(OWN)))),
                        Some(why) if !is_silent => drop(open.insert(key, why)),
                        Some(_) => {}
                    }
                    let (path, role) = (git.to_owned(), Role::GitFolder);
                    entries.push(Entry { path, role });
                }
            }
        }
        if let Some(((_, common), why)) = open.first_key_value() {
            let (common, others) = (shown(common), open.len() - 1);
            notes.push(format!(
                "a session can create {common} and mislead git on the host, because {why}. The \
                 number of other such repositories is {others}"
            ));
        }
        for (path, is_created, text) in paths {
            let (end, found) = real(&path, false, &node);
            if end != path || matches!(found, Node::Link(_)) {
                notes.push(format!(
                    "the path {} has a symbolic link in it, so the session can change what \
                     stands there",
                    shown(&path)
                ));
            } else if is_created || found != Node::Missing {
                let role = Role::Guarded(text);
                entries.push(Entry { path, role });
            }
        }
        Ok(entries)
    }

    /// Adds a path of a list. A variable that is not set adds nothing.
    fn text(&mut self, list: &str, text: &str, role: Role) -> Result<Option<PathBuf>, AppError> {
        let path = place(self.context, text)?;
        if let Some(path) = &path {
            self.named.push(Named {
                list: list.to_owned(),
                text: text.to_owned(),
                path: path.clone(),
            });
            self.add(path.clone(), role);
        }
        Ok(path)
    }

    /// Adds a list that names folders only. A missing one stops the start, except
    /// where the program can create it.
    /// SATISFIES jail:failed-start-runs-nothing
    /// SATISFIES jail:read-only-inside-writable
    fn folders(&mut self, key: &str, list: &[PathText], role: &Role) -> Result<(), AppError> {
        for text in list {
            let Some(path) = self.text(key, text.as_str(), role.clone())? else {
                continue;
            };
            let node = |path: &Path| self.behind_links(path);
            let is_blocked = || path.ancestors().any(|it| node(it) == Node::File);
            if node(&path) != Node::Folder && (*role == Role::Projects || is_blocked()) {
                return Err(AppError::Jail {
                    message: format!("`{key}` names {}, which is no folder", shown(&path)),
                    next: format!("put a folder there, or change `{key}`"),
                });
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::io;
    use std::os::unix::fs::{PermissionsExt as _, symlink};

    use proptest::prelude::*;

    use super::*;
    use crate::adapters::files::fake::FakeFiles;
    use crate::adapters::files::{Files, HostFiles};
    use crate::adapters::git::fake::FakeGit;
    use crate::adapters::git::{Git, HostGit, NoGit, Repository};
    use crate::domain::layout::{Argument, Layout};
    use crate::domain::lines::Line;
    use crate::services::folders::login_file;

    /// What a start gave to `bwrap`.
    #[derive(Default)]
    struct Given {
        create: Vec<PathBuf>,
        arguments: Vec<String>,
        variables: Variables,
        command: Vec<OsString>,
        token: Option<(String, OsString)>,
        forwards_size: bool,
        opens_signals: bool,
    }

    /// A `bwrap` that starts nothing.
    struct FakeBubblewrap {
        end: End,
        cause: Cause,
        given: RefCell<Given>,
    }

    impl FakeBubblewrap {
        fn new(end: End, cause: Cause) -> Self {
            Self {
                end,
                cause,
                given: RefCell::default(),
            }
        }
    }

    impl Bubblewrap for FakeBubblewrap {
        fn version(&self) -> Option<String> {
            Some("bubblewrap 0.13.1\n".to_owned())
        }

        fn run(&self, start: &Start<'_>) -> Result<End, Failure> {
            let arguments = start
                .layout
                .arguments
                .iter()
                .map(|argument| match argument {
                    Argument::Text(text) => text.to_string_lossy().into_owned(),
                    Argument::Open(path) => format!("fd:{}", path.display()),
                    Argument::Data(text) => format!("data:{text}"),
                    Argument::Empty => "empty".to_owned(),
                });
            self.given.replace(Given {
                // Each start makes sure of its own empty file.
                create: start
                    .layout
                    .create
                    .iter()
                    .map(|(path, _)| path.clone())
                    .filter(|path| path != start.empty)
                    .collect(),
                arguments: arguments.collect(),
                variables: start.variables.clone(),
                command: start.command.to_vec(),
                token: start
                    .token
                    .map(|token| (token.variable.clone(), token.value.clone())),
                forwards_size: start.forwards_size,
                opens_signals: start.opens_signals,
            });
            Ok(self.end)
        }

        fn explain(&self, _: &Start<'_>) -> Result<Cause, Failure> {
            Ok(self.cause.clone())
        }
    }

    const FOLDER: &str = "/h/.config/agents-bunker";
    const FOO: &str = "/h/Projects/foo";

    fn user(config: &str) -> FakeFiles {
        let config = format!("version = 1\n{config}");
        let files = FakeFiles::default().with(&format!("{FOLDER}/config.toml"), config);
        let files = files.with("/h/Projects/foo/file", "");
        files.with("/h/Projects/bar/file", "")
    }

    /// Files with this start folder.
    struct From<'a>(&'a dyn Files, PathBuf);

    impl Files for From<'_> {
        fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
            self.0.read(path)
        }
        fn line(&self, path: &Path) -> Option<String> {
            self.0.line(path)
        }
        fn content(&self, path: &Path) -> Option<Vec<u8>> {
            self.0.content(path)
        }
        fn names(&self, folder: &Path) -> io::Result<Vec<OsString>> {
            self.0.names(folder)
        }
        fn entries(&self, folder: &Path) -> io::Result<Vec<(OsString, bool)>> {
            self.0.entries(folder)
        }
        fn is_missing(&self, path: &Path) -> bool {
            self.0.is_missing(path)
        }
        fn real_folder(&self, path: &Path) -> io::Result<PathBuf> {
            if path == Path::new(".") {
                return Ok(self.1.clone());
            }
            self.0.real_folder(path)
        }
        fn node(&self, path: &Path) -> Node {
            self.0.node(path)
        }
    }

    /// Starts a command for a caller with these variables, in the repository
    /// whose main checkout is `main`.
    fn start_in(files: &dyn Files, main: &str, caller: &[(&str, &str)]) -> Result<Given, AppError> {
        start_command(files, main, caller, None, &["true"])
    }

    /// Starts this command, with the agent file that `profile` names.
    fn start_command(
        files: &dyn Files,
        main: &str,
        caller: &[(&str, &str)],
        profile: Option<&str>,
        command: &[&str],
    ) -> Result<Given, AppError> {
        let git = FakeGit(Some(Repository {
            main: main.into(),
            places: vec![main.into()],
            ..Repository::default()
        }));
        let caller = std::iter::once(&("HOME", "/h")).chain(caller);
        let caller: Variables = caller
            .map(|&(name, value)| (name.into(), value.into()))
            .collect();
        let variable = |name: &str| caller.get(&OsString::from(name)).cloned();
        let context = Context::new(files, &git, &variable)?;
        let bubblewrap = FakeBubblewrap::new(End::Status(0), Cause::NoCommand);
        let command: Vec<OsString> = command.iter().map(Into::into).collect();
        start(
            &context,
            &bubblewrap,
            None,
            caller.clone(),
            profile,
            &command,
        )?;
        Ok(bubblewrap.given.into_inner())
    }

    fn given(files: &FakeFiles, caller: &[(&str, &str)]) -> Given {
        start_in(files, FOO, caller).expect("a start")
    }

    /// Tells whether the arguments hold these ones in a row.
    fn holds(given: &Given, texts: &[&str]) -> bool {
        given.arguments.windows(texts.len()).any(|it| it == texts)
    }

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
                ("GIT_CONFIG_COUNT", "1"),
                ("GIT_CONFIG_KEY_0", "push.default"),
                ("GIT_CONFIG_VALUE_0", "current"),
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

    /// Adds an agent file of the user.
    fn with_agent(files: FakeFiles, name: &str, text: &str) -> FakeFiles {
        let text = format!("version = 1\ndescription = \"made up\"\n{text}");
        files.with(&format!("{FOLDER}/agents/{name}.toml"), text)
    }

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

    /// VERIFIES agents:login-is-hidden-where-possible
    /// VERIFIES agents:needed-login-is-an-accepted-risk
    #[test]
    fn a_login_is_hidden_or_has_a_reason() {
        let file = |reason: &str| {
            format!(
                "command = \"one\"\nshow = [\"~/.one\"]\n\
                 [login]\nfiles = [\"~/.one/login\"]\n{reason}"
            )
        };
        let files = user("")
            .with("/h/.one/login", "planted")
            .with("/h/.one/theme", "");
        let needed = "visible_reason = \"needed\"\n";
        for (reason, write, is_hidden) in [
            ("", "", true),
            (needed, "", false),
            (needed, "write = [\"~/.one/login\"]\n", false),
        ] {
            let text = format!("{write}{}", file(reason));
            let files = with_agent(files.clone(), "one", &text);
            let given = start_command(&files, FOO, &[], None, &["one"]).expect("a start");
            let path = "/h/.one/login";
            let bind = ["--bind-fd", &format!("fd:{path}"), path];
            assert_eq!(holds(&given, &["--tmpfs", "/h/.one"]), is_hidden);
            // The reason alone opens it only for reading.
            assert_eq!(holds(&given, &bind), !write.is_empty());
            let folder = ["--ro-bind-fd", "fd:/h/.one", "/h/.one"];
            assert_eq!(holds(&given, &folder), !is_hidden);
            if is_hidden {
                assert!(!given.arguments.iter().any(|it| it.contains(path)));
                let theme = "/h/.one/theme";
                assert!(holds(
                    &given,
                    &["--ro-bind-fd", &format!("fd:{theme}"), theme]
                ));
            }
        }
        // A session could create or replace the file in a writable folder.
        let writable = file("").replace("show", "write");
        let files = with_agent(files, "one", &writable);
        let why = start_command(&files, FOO, &[], None, &["one"]);
        let why = why.err().expect("an error");
        assert_eq!(why.exit().code(), 78);
        let text = format!("{why} {}", why.next());
        for part in ["/h/.one/login", "move the file out of this folder"] {
            assert!(text.contains(part), "{text}");
        }
        assert!(!text.contains("token"), "{text}");
    }

    /// VERIFIES tokens:secret-file-is-hidden-in-the-jail
    #[test]
    fn a_line_with_a_wildcard_opens_no_login() {
        let file = "command = \"one\"\n[login]\nfiles = [\"~/.one/login\"]\n";
        for list in ["show", "write"] {
            for (line, starts) in [("*", true), ("l*", true), ("login", false)] {
                let config = format!("[jail]\n{list} = [\"~/.one/{line}\"]\n");
                let files = with_agent(user(&config), "one", file)
                    .with("/h/.one/login", "planted")
                    .with("/h/.one/lines", "");
                let given = start_command(&files, FOO, &[], None, &["one"]);
                assert_eq!(given.is_ok(), starts, "{list} {line}");
                let Ok(given) = given else { continue };
                let has = |path: &str| given.arguments.iter().any(|it| it == path);
                assert!(
                    has("/h/.one/lines") && !has("/h/.one/login"),
                    "{list} {line}"
                );
            }
        }
    }

    /// VERIFIES agents:login-is-hidden-where-possible
    #[test]
    fn a_login_behind_a_link_is_hidden_at_both_places() {
        let file = "command = \"one\"\nshow = [\"~/.one/\", \"~/dots/\"]\n\
            [login]\nfiles = [\"~/.one/login\"]\n";
        let files = with_agent(user(""), "one", file)
            .with("/h/.one/theme", "")
            .with_link("/h/.one/login", "/h/dots/login")
            .with("/h/dots/login", "planted")
            .with("/h/dots/other", "");
        let given = start_command(&files, FOO, &[], None, &["one"]).expect("a start");
        for (folder, visible) in [("/h/.one", "/h/.one/theme"), ("/h/dots", "/h/dots/other")] {
            assert!(holds(&given, &["--tmpfs", folder]), "{folder}");
            let bind = ["--ro-bind-fd", &format!("fd:{visible}"), visible];
            assert!(holds(&given, &bind), "{visible}");
        }
        assert!(!given.arguments.iter().any(|it| it.contains("login")));
    }

    /// VERIFIES agents:needed-login-is-an-accepted-risk
    /// VERIFIES jail:missing-path-is-handled-by-its-kind
    #[test]
    fn a_missing_login_is_never_created() {
        let of_user = "[jail]\nwrite = [\"~/.one/login\"]\n";
        for reason in ["", "visible_reason = \"needed\"\n"] {
            // The way to the file is free, or it has a link to nothing.
            for (link, end, code) in [("/h/other", "/h/.one", 0), ("/h/.one", "/h/none", 70)] {
                for (config, command) in [("", "one"), (of_user, "one"), (of_user, "two")] {
                    let file = format!(
                        "command = \"one\"\nwrite = [\"~/.one/login\"]\n\
                         [login]\nfiles = [\"~/.one/login\"]\n{reason}"
                    );
                    let files = with_agent(user(config), "one", &file).with_link(link, end);
                    let case = format!("{reason} {link} {config} {command}");
                    match start_command(&files, FOO, &[], None, &[command]) {
                        Err(why) => assert_eq!(why.exit().code(), code, "{case}"),
                        Ok(given) => {
                            assert_eq!(code, 0, "{case}");
                            let mut created = given.create.iter();
                            assert!(!created.any(|it| it.ends_with("login")), "{case}");
                        }
                    }
                    let variable = |name: &str| (name == "HOME").then(|| "/h".into());
                    let git = FakeGit(None);
                    let context = Context::new(&files, &git, &variable).expect("a context");
                    let missing = crate::services::setup::missing_paths(&context).expect("paths");
                    assert!(missing.values().all(|it| it.fault.is_some()), "{case}");
                }
            }
        }
    }

    /// VERIFIES agents:login-is-hidden-where-possible
    #[test]
    fn a_reason_covers_only_the_login_of_the_sessions() {
        let file = |login: &str| {
            format!(
                "{TOOL}login = {{ files = [\"~/.one/login\", {login:?}], visible_reason = \"needed\" }}\n"
            )
        };
        for (login, is_open) in [("$TOOL_HOME/auth", false), ("~/.one/second", true)] {
            let home = Home::new("agents = [\"tool\"]\n", &[("tool", &file(login))]);
            home.write(".one/login", "planted");
            let path = home.text(".one/login");
            for command in ["tool", "other"] {
                let given = home.start(&[], command).expect("a start");
                let bind = ["--ro-bind-fd", &format!("fd:{path}"), &path];
                assert_eq!(holds(&given, &bind), is_open, "{login} {command}");
                assert_eq!(given.arguments.contains(&path), is_open);
            }
        }
    }

    /// VERIFIES jail:links-stay-links
    #[test]
    fn a_visible_login_opens_nothing_behind_a_link_of_a_neighbor() {
        for (login, is_open) in [
            ("~/Projects/bar/login", false),
            ("~/Projects/bar/link/login", false),
            ("~/.chain/login", false),
            // No session can change this link.
            ("~/.away/login", true),
        ] {
            let file = format!(
                "command = \"one\"\n[login]\nfiles = [{login:?}]\nvisible_reason = \"needed\"\n"
            );
            let files = with_agent(user(""), "one", &file)
                .with("/h/private/login", "planted")
                .with_link("/h/Projects/bar/login", "/h/private/login")
                .with_link("/h/Projects/bar/link", "/h/private")
                .with_link("/h/.chain", "/h/Projects/bar/link")
                .with_link("/h/.away", "/h/private");
            let given = start_command(&files, FOO, &[], None, &["one"]).expect("a start");
            let bind = ["--ro-bind-fd", "fd:/h/private/login", "/h/private/login"];
            assert_eq!(holds(&given, &bind), is_open, "{login}");
            let is_named = given.arguments.iter().any(|it| it.contains("private"));
            assert_eq!(is_named, is_open, "{login}");
        }
    }

    /// VERIFIES agents:login-is-hidden-where-possible
    /// VERIFIES tokens:secret-file-is-hidden-in-the-jail
    #[test]
    fn the_message_names_the_list_that_opens_a_login() {
        let hides = "command = \"one\"\n[login]\nfiles = [\"~/.one/login\"]\n";
        let shows = "command = \"two\"\n[login]\nfiles = [\"~/.one/login\"]\n\
            visible_reason = \"needed\"\n";
        let opens = "command = \"two\"\nwrite = [\"~/.one/login\"]\n";
        let of_user = "[jail]\nwrite = [\"~/.one/login\"]\n";
        let of_two = "`write` of `agents/two`";
        for (config, other, list, way_out) in [
            (
                "",
                shows,
                "the login of `agents/two`",
                "one of the two agents out of `agents`",
            ),
            ("", opens, of_two, of_two),
            (
                of_user,
                "command = \"two\"\n",
                "`jail.write`",
                "`jail.write`",
            ),
        ] {
            let config = format!("agents = [\"two\"]\n{config}");
            let files = user(&config).with("/h/.one/login", "planted");
            let files = with_agent(with_agent(files, "one", hides), "two", other);
            let why = start_command(&files, FOO, &[], None, &["one"]);
            let why = why.err().expect("an error");
            assert_eq!(why.exit().code(), 78);
            for part in ["/h/.one/login", "`agents/one` hides", list] {
                assert!(why.to_string().contains(part), "{why}");
            }
            assert!(why.next().contains(way_out), "{}", why.next());
        }

        // The way out for a wrapper is the wrapper itself in `agents`, and the file that
        // it extends where a link counts.
        let wrapper = "extends = \"one\"\ncommand = \"mine\"\n";
        let files = user("agents = [\"two\"]\n").with("/h/.one/login", "planted");
        let files = with_agent(with_agent(files, "one", hides), "mine", wrapper);
        let files = with_agent(files, "two", shows);
        let why = start_command(&files, FOO, &[], None, &["mine"]);
        let why = why.err().expect("an error").to_string();
        assert!(why.contains("`agents/mine` hides"), "{why}");
        let files = user("[jail]\nwrite = [\"~/work/\"]\n")
            .with("/h/private/login", "planted")
            .with("/h/work/other", "")
            .with_link("/h/work/way", "/h/private")
            .with_link("/h/.one", "/h/work/way");
        let files = with_agent(with_agent(files, "one", hides), "mine", wrapper);
        let why = start_command(&files, FOO, &[], None, &["mine"]);
        let why = why.err().expect("an error");
        let copy = "/h/private/login in an own agent file `agents/one`";
        assert!(why.next().contains(copy), "{}", why.next());

        // The file with the reason extends the one that hides the login.
        let shows = "extends = \"one\"\ncommand = \"two\"\nlogin.visible_reason = \"needed\"\n";
        let files = user("agents = [\"one\"]\n").with("/h/.one/login", "planted");
        let files = with_agent(with_agent(files, "one", hides), "two", shows);
        let why = start_command(&files, FOO, &[], None, &["two"]);
        let why = why.err().expect("an error");
        assert!(why.to_string().contains("of `agents/two`"), "{why}");
        assert!(why.to_string().contains("`agents/one` hides"), "{why}");

        // The login of git has a message of its own.
        for (mark, names) in [("", true), ("!", false)] {
            let config = format!("[jail]\nshow = [\"{mark}~/.git-credentials\"]\n");
            let files = user(&config)
                .with("/h/dots/login", "planted")
                .with_link("/h/.git-credentials", "/h/dots/login");
            let files = with_agent(files, "two", "command = \"two\"\nshow = [\"~/dots\"]\n");
            let why = start_command(&files, FOO, &[], None, &["two"]);
            let why = why.err().expect("an error");
            assert!(why.next().starts_with("move it out of this folder"));
            assert_eq!(why.next().contains("`jail.show`"), names);
        }
    }

    /// VERIFIES tokens:secret-file-is-hidden-in-the-jail
    #[test]
    fn a_login_counts_for_the_repository_of_its_worktree() {
        // Two linked worktrees and one submodule of the repository `r`.
        let mut files = user("").with("/h/r/.git/config", "");
        for name in ["w1", "w2"] {
            let own = format!("/h/r/.git/worktrees/{name}");
            files = files
                .with(&format!("/h/{name}/.git"), format!("gitdir: {own}\n"))
                .with(&format!("/h/{name}/closed/file"), "")
                .with(&format!("{own}/commondir"), "../..\n");
        }
        let files = files
            .with("/h/r/sub/.git", "gitdir: ../.git/modules/sub\n")
            .with("/h/r/.git/modules/sub/config", "");
        for (login, writable, repository) in [
            ("w1/login", "\"~/r\"", Some("/h/r/.git")),
            ("r/login", "\"~/w2\", \"~/r/.git\"", Some("/h/r")),
            ("w1/login", "\"~/w2\", \"~/r/.git\"", Some("/h/r/.git")),
            ("r/sub/login", "\"~/r/.git\"", Some("/h/r/.git/modules/sub")),
            ("w2/login", "\"~/w2\"", Some("/h/w2")),
            // No commit of a session reaches the repository.
            ("w2/closed/login", "\"~/w2\"", None),
            ("w1/login", "\"~/w2\"", None),
            ("r/login", "\"~/w2\"", None),
        ] {
            let file = format!(
                "command = \"one\"\nwrite = [{writable}, \"!~/w2/closed\"]\n\
                 [login]\nfiles = [\"~/{login}\"]\n"
            );
            let files = files.clone().with(&format!("/h/{login}"), "");
            let files = with_agent(files, "one", &file);
            let result = start_command(&files, FOO, &[], None, &["one"]);
            let case = format!("{login} with {writable}");
            let Some(repository) = repository else {
                assert!(result.is_ok(), "{case}: {:?}", result.err());
                continue;
            };
            let why = result.err().unwrap_or_else(|| panic!("{case}"));
            assert_eq!(why.exit().code(), 78, "{case}");
            let end = format!("in its repository {repository}");
            assert!(why.to_string().ends_with(&end), "{case}: {why}");
        }
    }

    /// A session can put a pipe there, and a read of it waits for ever.
    /// VERIFIES tokens:secret-file-is-hidden-in-the-jail
    #[test]
    fn a_pipe_in_the_place_of_a_git_file_does_not_stop_the_start() {
        let file = "command = \"one\"\n[login]\nfiles = [\"~/w/login\"]\n";
        for (pipe, text) in [(".git", None), ("entry/commondir", Some("gitdir: entry\n"))] {
            let home = Home::new("", &[("one", file)]);
            for inside in ["w/login", "w/entry/HEAD"] {
                home.write(inside, "");
            }
            if let Some(text) = text {
                home.write("w/.git", text);
            }
            let pipe = home.path("w").join(pipe);
            rustix::fs::mkfifoat(rustix::fs::CWD, &pipe, rustix::fs::Mode::RUSR).expect("a pipe");
            home.start(&[], "one").expect("a start");
        }
    }

    /// VERIFIES tokens:secret-file-is-hidden-in-the-jail
    /// VERIFIES jail:links-stay-links
    #[test]
    fn a_link_of_a_session_hides_no_repository() {
        // The link stands in the git folder that a session can write.
        let files = user("")
            .with("/h/w/.git", "gitdir: /h/r/.git/worktrees/w\n")
            .with("/h/r/.git/config", "")
            .with("/h/w/login", "")
            .with_link("/h/r/.git/worktrees", "/h/other");
        let file = "command = \"one\"\nwrite = [\"~/r/.git\"]\n\
            [login]\nfiles = [\"~/w/login\"]\n";
        let files = with_agent(files, "one", file);
        let why = start_command(&files, FOO, &[], None, &["one"]);
        let why = why.err().expect("an error");
        assert_eq!(why.exit().code(), 78);
        assert!(why.to_string().contains("/h/r/.git/worktrees"), "{why}");
    }

    const TOOL: &str = "command = \"tool\"\nshow = [\"$TOOL_HOME/closed\"]\n\
        session.folders = { TOOL_HOME = \"own\" }\n";

    /// A made-up home folder on the host, with these agent files of the user.
    struct Home(tempfile::TempDir);

    impl Home {
        fn new(config: &str, agents: &[(&str, &str)]) -> Self {
            let home = Self(tempfile::tempdir().expect("a folder"));
            let settings = ".config/agents-bunker";
            home.write(
                &format!("{settings}/config.toml"),
                &format!("version = 1\n{config}"),
            );
            home.write("Projects/foo/file", "");
            for (name, text) in agents {
                let text = format!("version = 1\ndescription = \"made up\"\n{text}");
                home.write(&format!("{settings}/agents/{name}.toml"), &text);
            }
            home
        }

        fn path(&self, inside: &str) -> PathBuf {
            let root = self.0.path().canonicalize().expect("a real folder");
            root.join(inside)
        }

        fn text(&self, inside: &str) -> String {
            self.path(inside).to_str().expect("a text").to_owned()
        }

        fn write(&self, inside: &str, text: &str) {
            let path = self.path(inside);
            std::fs::create_dir_all(path.parent().expect("a folder")).expect("a folder");
            std::fs::write(path, text).expect("a file");
        }

        fn start(&self, caller: &[(&str, &str)], command: &str) -> Result<Given, AppError> {
            let home = self.text("");
            let mut all = vec![("HOME", home.trim_end_matches('/'))];
            all.extend(caller);
            let files = From(&HostFiles, self.path("Projects/foo"));
            start_command(&files, FOO, &all, None, &[command])
        }
    }

    const CLIENTS: &str = ".local/share/agents-bunker/clients";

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

    /// VERIFIES agents:agent-file-extends-another
    #[test]
    fn the_closest_client_file_wins_at_each_way_to_its_place() {
        for (own, other) in [("a", "b"), ("b", "a")] {
            for path in ["~/.one/client", "~/way/client"] {
                let entry = |path: &str, text: &str| {
                    format!("session_files = [{{ path = {path:?}, content = {text:?} }}]\n")
                };
                let one = format!("command = \"one\"\n{}", entry("~/.one/client", other));
                let mine = format!(
                    "extends = \"one\"\ncommand = \"mine\"\n{}",
                    entry(path, own)
                );
                let files = user("")
                    .with("/h/.one/other", "")
                    .with_link("/h/way", "/h/.one");
                let files = with_agent(with_agent(files, "one", &one), "mine", &mine);
                let given = start_command(&files, FOO, &[], None, &["mine"]).expect("a start");
                let has = |text: &str| given.arguments.iter().any(|it| it == text);
                assert!(
                    has(&format!("data:{own}")) && !has(&format!("data:{other}")),
                    "{:?}",
                    given.arguments
                );
            }
        }
    }

    /// VERIFIES agents:agent-uses-no-server-outside
    #[test]
    fn a_hidden_folder_opens_only_for_its_agent() {
        let file = "command = \"tool\"\nshow = [\"~/.tool/open\"]\n\
            hidden_folders = [\"~/.tool\", \"~/w/new/deep\", \"$UNSET/a\"]\n";
        let config = "[jail]\nshow = [\"~/.tool\"]\nwrite = [\"~/w\"]\n";
        let home = Home::new(config, &[("tool", file)]);
        home.write(".tool/open/file", "");
        home.write("w/file", "");
        let (tool, new) = (home.text(".tool"), home.text("w/new/deep"));
        for (command, opens) in [("tool", true), ("other", false)] {
            let given = home.start(&[], command).expect("a start");
            let open = format!("{tool}/open");
            let bind = ["--ro-bind-fd", &format!("fd:{open}"), &open];
            assert_eq!(holds(&given, &bind), opens, "{command}");
            assert!(!given.arguments.contains(&format!("fd:{tool}")));
            assert!(holds(&given, &["--tmpfs", &new]), "{command}");
            assert!(given.create.contains(&home.path("w/new/deep")));
        }
        // A file with no command serves only others, and its folders count too.
        let base = "version = 1\nhidden_folders = [\"~/w/base\"]\n";
        home.write(".config/agents-bunker/agents/base.toml", base);
        home.write("w/base/login", "");
        let given = home.start(&[], "other").expect("a start");
        assert!(holds(&given, &["--tmpfs", &home.text("w/base")]));
        // With no list for a folder above, nothing stands there.
        let home = Home::new("", &[("tool", file)]);
        home.write(".tool/file", "");
        let given = home.start(&[], "other").expect("a start");
        assert!(!given.arguments.contains(&home.text(".tool")));
        // No list opens the data folder of the program, and each start creates it.
        assert_eq!(given.create, [home.path(".local/share/agents-bunker")]);
    }

    /// VERIFIES agents:agent-uses-no-server-outside
    #[test]
    fn no_variable_names_a_hidden_folder() {
        let file = format!("hidden_folders = [\"~/.tool\"]\n{TOOL}");
        let config = "[jail]\nwrite = [\"$TOOL_HOME\"]\n";
        let home = Home::new(config, &[("tool", &file)]);
        home.write(".tool/inside/closed", "");
        home.write("free/closed", "");
        symlink(home.path(".tool/inside"), home.path("link")).expect("a link");
        for (folder, starts) in [
            (".tool", false),
            (".tool/inside", false),
            ("link", false),
            ("free", true),
        ] {
            let given = home.start(&[("TOOL_HOME", &home.text(folder))], "tool");
            let code = given.map_or_else(|why| why.exit().code(), |_| 0);
            assert_eq!(code, if starts { 0 } else { 78 }, "{folder}");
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

    /// The last mount at a path or above it.
    fn mount<'g>(given: &'g Given, path: &str) -> Option<&'g str> {
        let options = ["--bind-fd", "--ro-bind-fd", "--ro-bind", "--tmpfs"];
        let place = |at: usize| {
            let count = if given.arguments[at] == "--tmpfs" {
                1
            } else {
                2
            };
            &given.arguments[at + count]
        };
        let mut mounts = (0..given.arguments.len()).rev();
        let last = mounts.find(|at| {
            let is_mount = options.contains(&&*given.arguments[*at]);
            is_mount && Path::new(path).starts_with(place(*at))
        });
        last.map(|at| &*given.arguments[at])
    }

    fn line() -> impl Strategy<Value = String> {
        let name = prop::sample::select(vec![
            ".config",
            "git",
            "credentials",
            "agents-bunker",
            ".local",
            "state",
            "share",
            ".one",
            "login",
            ".two",
            "w",
            "closed",
            "sock",
            "file",
            "*",
            "**",
            "*.toml",
            ".g*",
        ]);
        let start = prop::sample::select(vec!["~/", "/h/", "!~/", "!", "**/", ""]);
        let names = prop::collection::vec(name, 1..4);
        (start, names, prop::sample::select(vec!["", "/"]))
            .prop_map(|(start, names, end)| format!("{start}{}{end}", names.join("/")))
            .prop_filter("no line", |line| Line::read(line).is_ok())
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(100))]
        /// VERIFIES jail:user-extends-the-layout
        #[test]
        fn no_line_opens_what_the_program_closes(
            show in prop::collection::vec(line(), 0..4),
            mut write in prop::collection::vec(line(), 0..3),
        ) {
            write.insert(0, "~/.config/agents-bunker/new/".to_owned());
            let one = "command = \"one\"\nshow = [\"~/.one\"]\nlogin = { files = [\"~/.one/login\"] }\n";
            let two = "command = \"two\"\nhidden_folders = [\"~/.two\"]\n";
            let config = format!(
                "agents = [\"one\"]\n[jail]\nprotected = [\"~/w/closed\"]\nshow = {show:?}\nwrite = {write:?}\n"
            );
            let files = with_agent(with_agent(user(&config), "one", one), "two", two);
            let closed = [
                "/h/.config/git/credentials",
                "/h/.git-credentials",
                "/h/.local/state/agents-bunker/token",
                "/h/.local/share/agents-bunker/clients/one/login",
                "/h/.one/login",
                "/h/.two/file",
                "/h/w/sock",
            ];
            let new = format!("{FOLDER}/new/file");
            let protected = [&format!("{FOLDER}/config.toml"), &new, "/h/w/closed/file", "/h/.gitconfig"];
            let files = closed.iter().chain(&protected[1..]).fold(files, |files, path| files.with(path, ""));
            let files = files.with("/h/.one/file", "").with("/h/w/file", "");
            // A refused start opens nothing.
            if let Ok(given) = start_in(&files, FOO, &[("SSH_AUTH_SOCK", "/h/w/sock")]) {
                for path in closed {
                    let mount = mount(&given, path);
                    prop_assert!(!matches!(mount, Some("--bind-fd" | "--ro-bind-fd")), "{path}: {:?}", given.arguments);
                }
                for path in protected {
                    prop_assert_ne!(mount(&given, path), Some("--bind-fd"), "{}: {:?}", path, given.arguments);
                }
            }
        }
    }

    /// VERIFIES jail:read-only-inside-writable
    #[test]
    fn no_line_opens_a_part_of_a_protected_folder() {
        for (show, write) in [
            ("'**/f'", ""),
            ("'**/sub/'", ""),
            ("'~/w/hooks/sub/*'", ""),
            ("", "'~/w/**/f'"),
            ("", "'**/sub/'"),
            ("", "'~/w/hooks/sub/f'"),
        ] {
            let config = format!(
                "agents = ['one']\n[jail]\nprotected = ['~/w/hooks/']\nshow = [{show}]\n\
                 write = ['~/w/', {write}]\n"
            );
            // The agent needs its login, which the session can otherwise write.
            let one = "command = 'one'\n\
                login = { files = ['~/w/hooks/login', '~/w/login'], visible_reason = 'needed' }\n";
            let files = with_agent(user(&config), "one", one)
                .with("/h/w/hooks/login", "")
                .with("/h/w/login", "")
                .with("/h/w/hooks/sub/f", "")
                .with("/h/w/sub/f", "");
            let given = start_in(&files, FOO, &[]).expect("a start");
            let place = |path| mount(&given, path);
            for (path, option) in [
                ("/h/w/hooks/sub/f", "--ro-bind-fd"),
                ("/h/w/hooks/login", "--ro-bind-fd"),
                ("/h/w/sub/f", "--bind-fd"),
                ("/h/w/login", "--bind-fd"),
            ] {
                assert_eq!(place(path), Some(option), "{config} {path}");
            }
        }
    }

    /// VERIFIES jail:read-only-inside-writable
    /// VERIFIES jail:missing-path-is-handled-by-its-kind
    #[test]
    fn a_missing_path_in_a_protected_folder_is_created_and_closed() {
        let config = "agents = ['one']\n[jail]\nprotected = ['~/w/hooks/']\n";
        // The state folder of the program stays as it is, also in a protected folder.
        let one = "command = 'one'\nwrite = ['~/w/hooks/sub/', '~/w/hooks/f', \
            '~/w/hooks/agents-bunker/token']\n";
        for (there, parts) in [
            ("/h/w/file", &["hooks", "hooks/sub", "hooks/f"][..]),
            ("/h/w/hooks/file", &["hooks/sub", "hooks/f"]),
        ] {
            let start = |write: &str| {
                let files = user(&format!("{config}write = ['~/w/', {write}]\n"));
                let files = with_agent(files.with(there, ""), "one", one);
                start_in(&files, FOO, &[("XDG_STATE_HOME", "/h/w/hooks")])
            };
            let given = start("'~/w/**/f'").expect("a start");
            for part in parts {
                let path = PathBuf::from(format!("/h/w/{part}"));
                assert!(given.create.contains(&path), "{part}: {:?}", given.create);
            }
            assert!(!given.create.iter().any(|it| it.ends_with("token")));
            for path in ["/h/w/hooks/sub/new", "/h/w/hooks/f"] {
                assert_eq!(mount(&given, path), Some("--ro-bind-fd"), "{path}");
            }
            // A missing path of `jail.write` stops the start in each place.
            let why = start("'~/w/hooks/f'").err().expect("an error");
            assert_eq!(why.exit().code(), 70);
        }
    }

    /// VERIFIES jail:read-only-inside-writable
    /// VERIFIES agents:sessions-have-a-folder-of-their-own
    #[test]
    fn a_folder_of_the_sessions_stays_writable_below_a_protected_one() {
        let own = format!("{CLIENTS}/placed/data");
        for (protected, option) in [
            (".local/share", "--bind-fd"),
            (&own, "--ro-bind-fd"),
            (&format!("{own}/in"), "--ro-bind-fd"),
        ] {
            for (agent, write, show) in [
                ("'$PLACED/in/'", "", ""),
                ("", "'**/in/'", ""),
                ("", "", "'**/in/'"),
                ("'$PLACED/in/new/', '$PLACED/in/f'", "", ""),
            ] {
                let file = format!(
                    "command = 'placed'\nwrite = [{agent}]\n\
                     session.folders = {{ PLACED = 'data' }}\n"
                );
                let config = format!(
                    "[jail]\nprotected = ['~/{protected}/']\nwrite = ['~/.local/', {write}]\n\
                     show = [{show}]\n"
                );
                let home = Home::new(&config, &[("placed", &file)]);
                home.write(&format!("{own}/in/file"), "");
                let given = home.start(&[], "placed").expect("a start");
                let lines = (protected, agent, write, show);
                for name in ["file", "new", "f"] {
                    let path = format!("{own}/in/{name}");
                    assert_eq!(mount(&given, &home.text(&path)), Some(option), "{lines:?}");
                    let is_created = agent.contains("new") && name != "file";
                    let found = given.create.contains(&home.path(&path));
                    assert_eq!(found, is_created, "{name} {lines:?}");
                }
            }
        }
    }

    /// VERIFIES agents:sessions-have-a-folder-of-their-own
    #[test]
    fn a_path_shows_the_folder_of_the_sessions() {
        let file = "command = \"placed\"\nsession.folders = { \"$XDG_DATA_HOME/placed\" = \"data\" }\n\
            login = { files = [\"$XDG_DATA_HOME/placed/login\"], visible_reason = \"needed\" }\n";
        let config = "[jail]\nshow = [\"!~/.local/share/placed/secret\"]\n\
            protected = [\"~/.local/share/placed/closed\"]\n";
        let home = Home::new(config, &[("placed", file)]);
        let own = format!("{CLIENTS}/placed/data");
        for file in ["secret", "closed/file", "login"] {
            home.write(&format!("{own}/{file}"), "");
            home.write(&format!(".local/share/placed/{file}"), "of the host");
        }
        let given = home.start(&[], "placed").expect("a start");
        let (own, place) = (home.text(&own), home.text(".local/share/placed"));
        assert!(holds(&given, &["--bind-fd", &format!("fd:{own}"), &place]));
        let closed = [
            "--ro-bind-fd",
            &format!("fd:{own}/closed"),
            &format!("{place}/closed"),
        ];
        assert!(holds(&given, &closed), "{:?}", given.arguments);
        let hidden = ["--ro-bind", "empty", &format!("{place}/secret")];
        assert!(holds(&given, &hidden));
        let of_host = format!("fd:{place}");
        assert!(!given.arguments.iter().any(|it| it.starts_with(&of_host)));
        assert!(!given.variables.values().any(|it| it == own.as_str()));
    }

    /// VERIFIES agents:login-is-hidden-where-possible
    #[test]
    fn a_login_counts_on_the_host_and_in_the_folder_of_the_sessions() {
        let file = "command = \"placed\"\nsession.folders = { \"~/placed\" = \"data\" }\n\
            login.files = [\"~/placed/login\"]\n";
        let start = |prepare: &dyn Fn(&Home)| {
            let home = Home::new("[jail]\nshow = [\"~/keys/\"]\n", &[("placed", file)]);
            home.write("keys/login", "of the host");
            home.write("placed/other", "");
            prepare(&home);
            let given = home.start(&[], "placed");
            let keys = home.text("keys");
            let whole = ["--ro-bind-fd", &format!("fd:{keys}"), &keys];
            let shows = given.map(|given| holds(&given, &whole));
            shows.map_err(|why| why.exit().code())
        };
        assert_eq!(start(&|_| {}), Ok(true));
        let own = |home: &Home| home.write(&format!("{CLIENTS}/placed/data/login"), "");
        assert_eq!(start(&own), Err(78));
        // The list does not open the login of the host behind the link.
        let host = |home: &Home| {
            symlink(home.path("keys/login"), home.path("placed/login")).expect("a link");
        };
        assert_ne!(start(&host), Ok(true));
    }

    /// VERIFIES agents:sessions-have-a-folder-of-their-own
    /// VERIFIES jail:missing-path-is-handled-by-its-kind
    #[test]
    fn a_missing_folder_comes_into_the_folder_of_the_sessions() {
        let own = |inside: &str| format!("{CLIENTS}/tool/own{inside}");
        for (key, place, list, created) in [
            // The jail shows no other part of the folder of the host.
            (
                "~/w/tool",
                "~/w/tool",
                "",
                vec![own("/closed"), own("/run")],
            ),
            (
                "TOOL_HOME",
                "$TOOL_HOME",
                "",
                vec![own("/closed"), own("/run")],
            ),
            // A folder of the host around the place needs an entry to mount on.
            (
                "~/w/tool",
                "~/w/tool",
                "show = [\"~/w\"]\n",
                vec!["w/tool".to_owned(), own("/closed"), own("/run")],
            ),
        ] {
            let file = format!(
                "command = \"tool\"\nsession.folders = {{ {key:?} = \"own\" }}\n\
                 show = [\"!{place}/run/\"]\n"
            );
            let protected = if key == place {
                place.to_owned()
            } else {
                format!("~/{}", own(""))
            };
            let config = format!("[jail]\n{list}protected = [\"{protected}/closed\"]\n");
            let home = Home::new(&config, &[("tool", &file)]);
            home.write("w/file", "");
            let given = home.start(&[], "tool").expect("a start");
            let mut found = given.create;
            found.sort();
            let mut expected: Vec<_> = created.iter().map(|it| home.path(it)).collect();
            expected.push(home.path(".local/share/agents-bunker"));
            expected.sort();
            assert_eq!(found, expected, "{key} {list}");
        }
    }

    /// VERIFIES jail:read-only-inside-writable
    #[test]
    fn the_message_names_the_line_of_a_link() {
        for (config, list) in [
            (
                "projects = [\"~/Projects\", \"~/x/ext/deep\"]\nwrite = [\"~/x\"]\n",
                "jail.projects",
            ),
            ("write = [\"~/x\", \"~/x/ext/deep\"]\n", "`jail.write`"),
        ] {
            let home = Home::new(&format!("[jail]\n{config}"), &[]);
            home.write("private/deep/file", "");
            home.write("x/file", "");
            symlink(home.path("private"), home.path("x/ext")).expect("a link");
            let why = home.start(&[], "true").err().expect("an error");
            assert_eq!(why.exit().code(), 78);
            let link = format!(
                "the link {} to {},",
                home.text("x/ext"),
                home.text("private")
            );
            assert!(why.to_string().contains(&link), "{why}");
            let write = format!(
                "write `{}` in place of `~/x/ext/deep` in {list}",
                home.text("private/deep")
            );
            assert!(why.next().contains(&write), "{}", why.next());
        }
    }

    /// VERIFIES agents:sessions-have-a-folder-of-their-own
    #[test]
    fn a_folder_inside_another_one_is_shown() {
        let file = "command = \"tool\"\n\
            session.folders = { \"~/tool\" = \"outer\", \"~/tool/deep/cache\" = \"inner\" }\n\
            login = { files = [\"~/tool/deep/cache/auth\"], visible_reason = \"needed\" }\n";
        let home = Home::new("", &[("tool", file)]);
        let inner = format!("{CLIENTS}/tool/inner");
        home.write(&format!("{inner}/auth"), "");
        let given = home.start(&[], "tool").expect("a start");
        for (name, place) in [("outer", "tool"), ("inner", "tool/deep/cache")] {
            let own = format!("fd:{}", home.text(&format!("{CLIENTS}/tool/{name}")));
            assert!(holds(&given, &["--bind-fd", &own, &home.text(place)]));
        }
        // The jail mounts the inner folder on an entry in the outer one.
        let entry = home.path(&format!("{CLIENTS}/tool/outer/deep/cache"));
        assert_eq!(
            given.create,
            [entry, home.path(".local/share/agents-bunker")]
        );

        let variable = |name: &str| (name == "HOME").then(|| home.path("").into());
        let context = Context::new(&HostFiles, &FakeGit(None), &variable).expect("a context");
        let (loaded, _) = load_with_agent(&context, None, &["tool".into()]).expect("a file");
        let agent = loaded.used.agent("tool");
        let login = login_file(&context, &agent, "~/tool/deep/cache/auth");
        assert_eq!(login, Some(home.path(&format!("{inner}/auth"))));
    }

    /// The first writable place around it does not take the folder in.
    /// VERIFIES agents:sessions-have-a-folder-of-their-own
    #[test]
    fn a_folder_wins_over_an_open_folder_around_it() {
        let file =
            "command = \"placed\"\nsession.folders = { \"$XDG_DATA_HOME/placed\" = \"data\" }\n";
        for list in ["write", "show"] {
            let config = format!("[jail]\n{list} = [\"~/.local/share\"]\n");
            let home = Home::new(&config, &[("placed", file)]);
            home.write(".local/share/placed/login", "of the host");
            let given = home.start(&[], "placed").expect("a start");
            let own = format!("fd:{}", home.text(&format!("{CLIENTS}/placed/data")));
            let place = home.text(".local/share/placed");
            assert!(holds(&given, &["--bind-fd", &own, &place]), "{list}");
        }
    }

    /// VERIFIES agents:sessions-have-a-folder-of-their-own
    /// VERIFIES jail:user-extends-the-layout
    #[test]
    fn the_variable_changes_no_path_of_the_configuration() {
        // The caller did not set the variable, so its path adds nothing.
        let config = "[jail]\nshow = [\"$TOOL_HOME/x\"]\n";
        let home = Home::new(config, &[("tool", TOOL)]);
        home.write(&format!("{CLIENTS}/tool/own/x"), "");
        let given = home.start(&[], "tool").expect("a start");
        assert!(!given.arguments.iter().any(|it| it.ends_with("/own/x")));

        // The agent file sets a variable that the configuration uses too.
        let config = "[jail]\nshow = [\"~/.local/share\", \"!$XDG_DATA_HOME/private\"]\n";
        let file = "command = \"tool\"\nsession.folders = { XDG_DATA_HOME = \"own\" }\n";
        let home = Home::new(config, &[("tool", file)]);
        home.write(".local/share/private", "planted");
        let given = home.start(&[], "tool").expect("a start");
        let private = home.text(".local/share/private");
        assert!(holds(&given, &["--ro-bind", "empty", &private]));
    }

    /// VERIFIES agents:sessions-have-a-folder-of-their-own
    /// VERIFIES jail:links-stay-links
    /// VERIFIES jail:variables-can-name-folders
    #[test]
    fn the_place_of_a_folder_is_judged_as_each_path() {
        let file = |place: &str| {
            format!("command = \"tool\"\nsession.folders = {{ {place:?} = \"own\" }}\n")
        };
        for (place, value, code) in [
            ("~/w/tool", None, Some(78)),
            ("~/w/other", None, None),
            ("$SOME/tool", Some("relative"), Some(78)),
            ("$SOME/tool", None, None),
        ] {
            let config = "[jail]\nwrite = [\"~/w\"]\n";
            let home = Home::new(config, &[("tool", &file(place))]);
            home.write("w/file", "");
            home.write("near/file", "");
            symlink(home.path("near"), home.path("w/tool")).expect("a link");
            let caller: Vec<_> = value.map(|value| ("SOME", value)).into_iter().collect();
            let result = home.start(&caller, "tool");
            let found = result.err().map(|why| why.exit().code());
            assert_eq!(found, code, "{place} {value:?}");
        }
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

    /// VERIFIES agents:sessions-have-a-folder-of-their-own
    /// VERIFIES tokens:secret-file-is-hidden-in-the-jail
    #[test]
    fn a_line_for_a_folder_of_the_caller_has_its_file() {
        let wrapper = "extends = \"codex\"\ncommand = \"mine\"\n";
        let host = "command = \"host\"\nlogin.files = [\"~/x/host\"]\n";
        let home = Home::new("", &[("mine", wrapper), ("host", host)]);
        home.write("x/auth.json", "");
        let caller = home.text("x");
        let next = |home: &Home, command: &str| {
            let why = home.start(&[("CODEX_HOME", &caller)], command).err();
            why.expect("an error").next().to_string()
        };
        let line = "put `write = [\"$CODEX_HOME/\"]` into your own file `agents";
        for (command, file) in [
            ("mine", "mine.toml`"),
            ("codex", "codex.toml` with `extends = \"codex\"`"),
        ] {
            let text = next(&home, command);
            assert!(text.ends_with(&format!("{line}/{file}")), "{text}");
        }
        let config = "version = 1\n[jail]\nwrite = [\"~/x/\", \"$CODEX_HOME/\"]\n";
        home.write(".config/agents-bunker/config.toml", config);
        let text = next(&home, "other");
        assert!(
            text.contains("take `~/x/` out of `jail.write` and put"),
            "{text}"
        );
        assert!(text.contains("`agents/codex.toml` with `extends"), "{text}");
        // The agent file gives no reason, so the line helps nobody.
        std::fs::rename(home.path("x/auth.json"), home.path("x/host")).expect("a move");
        let text = next(&home, "other");
        assert!(
            text.contains("move the file") && !text.contains("take `"),
            "{text}"
        );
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

    /// VERIFIES agents:token-variable-is-handed-over
    #[test]
    fn a_token_closes_no_folder_of_the_caller() {
        let login = "login = { files = [\"$TOOL_HOME/auth\"], visible_reason = \"needed\", \
            token_env = \"TOKEN\", pipe_env = \"PIPE\" }\n";
        let file = format!("{TOOL}write = [\"$TOOL_HOME/\"]\n{login}");
        let home = Home::new("", &[("tool", &file)]);
        home.write("x/state", "");
        let caller = home.text("x");
        let variables = [("TOOL_HOME", &*caller), ("TOKEN", "made-up")];
        let given = home.start(&variables, "tool").expect("a start");
        let folder = home.path("x").display().to_string();
        assert!(holds(
            &given,
            &["--bind-fd", &format!("fd:{folder}"), &folder]
        ));
        let given = home.start(&variables[1..], "tool").expect("a start");
        let folder = home.path(CLIENTS).join("tool/own").display().to_string();
        assert!(!holds(
            &given,
            &["--bind-fd", &format!("fd:{folder}"), &folder]
        ));
        home.write("x/auth", "");
        let why = home.start(&variables, "tool").err().expect("an error");
        assert_eq!(why.exit().code(), 78);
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

    /// The notes of a start.
    fn notes_of(home: &Home, caller: Option<&str>, command: &str) -> Vec<String> {
        let variable = |name: &str| match name {
            "HOME" => Some(home.path("").into()),
            "TOOL_HOME" => caller.map(Into::into),
            _ => None,
        };
        let context = Context::new(&HostFiles, &FakeGit(None), &variable).expect("a context");
        let (loaded, started) = load_with_agent(&context, None, &[command.into()]).expect("a file");
        let agents = Agents::new(&loaded, started.as_deref());
        let values = loaded.values(&Scope::General);
        let folders = Folders::new(&context, &loaded, &values, agents.all(), &[], &[]);
        let folders = folders.expect("the folders");
        let own = |name: &str| folders.variables.get(&OsString::from(name)).cloned();
        let variable = |name: &str| own(name).or_else(|| (context.variable)(name));
        let own = [Context {
            variable: &variable,
            ..context.clone()
        }];
        let main = Path::new(FOO);
        let paths = Paths::new(&context, &own, &loaded, &agents, &folders, main, None);
        paths.expect("the paths").notes
    }

    /// VERIFIES agents:sessions-have-a-folder-of-their-own
    /// VERIFIES program:no-name-controls-the-terminal
    #[test]
    fn a_missing_login_in_the_folder_is_named() {
        let login = "login.files = [\"$TOOL_HOME/deep/auth\"]\n\
            login.visible_reason = \"needed\\u001b\"\n";
        let file = format!("{TOOL}{login}");
        let home = Home::new("agents = [\"tool\"]\n", &[("tool", &file)]);
        let own = format!("{CLIENTS}/tool/own");
        let notes = |command: &str| notes_of(&home, None, command);
        let expected = format!(
            "needed\\u001b. The folder of the sessions is {}",
            home.text(&own)
        );
        assert_eq!(notes("tool"), [expected]);
        assert_eq!(notes("other"), [""; 0]);
        home.write(&format!("{own}/deep/auth"), "");
        assert_eq!(notes("tool"), [""; 0]);

        let file = "command = \"placed\"\nsession.folders = { \"~/placed\" = \"data\" }\n";
        let home = Home::new("[jail]\nshow = [\"!~/placed/x\"]\n", &[("placed", file)]);
        home.write(&format!("{CLIENTS}/placed/data/x"), "");
        assert_eq!(notes_of(&home, None, "placed"), [""; 0]);
    }

    /// VERIFIES agents:sessions-have-a-folder-of-their-own
    #[test]
    fn a_folder_of_the_caller_keeps_its_login() {
        let file = format!(
            "{TOOL}write = [\"$TOOL_HOME/\"]\nlogin.files = [\"$TOOL_HOME/auth\"]\n\
             login.visible_reason = \"needed\"\n"
        );
        let home = Home::new("", &[("tool", &file)]);
        home.write("free/file", "");
        symlink(home.path("free"), home.path("link")).expect("a link");
        let free = home.text("free");
        for caller in [free.clone(), home.text("link")] {
            let note = format!("needed. The folder of the sessions is {free}");
            assert_eq!(notes_of(&home, Some(&caller), "tool"), [note], "{caller}");
        }
        home.write("free/auth", "");
        for caller in [free.clone(), home.text("link")] {
            assert_eq!(notes_of(&home, Some(&caller), "tool"), [""; 0], "{caller}");
            let given = home.start(&[("TOOL_HOME", &caller)], "tool");
            let given = given.expect("a start");
            assert!(holds(&given, &["--bind-fd", &format!("fd:{free}"), &free]));
            for path in [format!("{free}/auth"), format!("{caller}/auth")] {
                let bind = format!("fd:{path}");
                assert!(!holds(&given, &["--ro-bind-fd", &bind, &path]), "{path}");
            }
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

    /// VERIFIES agents:listed-agents-open-in-each-session
    #[test]
    fn the_client_file_of_the_started_agent_wins() {
        let file = |name: &str| {
            format!(
                "command = {name:?}\n[[session_files]]\npath = \"~/.a.json\"\ncontent = {name:?}\n"
            )
        };
        let files = with_agent(user("agents = [\"one\", \"two\"]\n"), "one", &file("one"));
        let files = with_agent(files, "two", &file("two"));
        for (command, content) in [("one", "one"), ("two", "two"), ("other", "one")] {
            let given = start_command(&files, FOO, &[], None, &[command]).expect("a start");
            let data = given.arguments.iter().filter(|it| it.starts_with("data:"));
            let data: Vec<_> = data.collect();
            assert_eq!(data, [&format!("data:{content}")], "{command}");
        }
    }

    /// VERIFIES agents:agent-file-holds-only-its-own-needs
    #[test]
    fn a_client_file_names_the_main_checkout() {
        let file = "command = \"one\"\n[[session_files]]\npath = \"~/.one.json\"\n\
            content = \"trusts {main_checkout}\"\n";
        let files = with_agent(user(""), "one", file).with("/h/Projects/b\"r/file", "");
        let given = start_command(&files, "/h/Projects/b\"r", &[], None, &["one"]);
        let given = given.expect("a start");
        let data = r#"data:trusts /h/Projects/b\"r"#;
        assert!(
            given
                .arguments
                .windows(2)
                .any(|it| it == [data, "/h/.one.json"]),
            "{:?}",
            given.arguments
        );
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

    /// VERIFIES jail:layout-has-safe-defaults
    #[test]
    fn the_default_layout_shows_its_paths_only() {
        let files = user("")
            .with("/usr/bin/sh", "")
            .with("/run/current-system/sw", "")
            .with("/run/other", "")
            .with("/h/.gitconfig", "")
            .with("/h/.config/git/config", "")
            .with("/h/.config/git/credentials", "")
            .with("/h/.local/state/agents-bunker/token", "")
            .with("/h/.ssh/id", "");
        let given = given(&files, &[("XDG_RUNTIME_DIR", "/run/user/1")]);

        for path in [
            "/usr",
            "/run/current-system",
            "/h/.gitconfig",
            "/h/.config/git/config",
            FOLDER,
        ] {
            assert!(
                holds(&given, &["--ro-bind-fd", &format!("fd:{path}"), path]),
                "{path}"
            );
        }
        for path in [
            "/tmp",
            "/run",
            "/run/user/1",
            "/h",
            "/h/.config/git",
            "/h/.local/state/agents-bunker",
        ] {
            assert!(holds(&given, &["--tmpfs", path]), "{path}");
        }
        for text in ["credentials", "token", ".ssh", "other"] {
            let is_named = given.arguments.iter().any(|it| it.contains(text));
            assert!(!is_named, "{text}: {:?}", given.arguments);
        }
    }

    /// The layout for a session in the folder `start` of a real home folder.
    fn on_the_host(home: &Path, start: &Path) -> Result<Layout, Refusal> {
        laid_out(&HostFiles, &FakeGit(None), home, start).0
    }

    /// The layout for a session in the folder `start`, and what the user must know.
    fn laid_out(
        files: &dyn Files,
        git: &dyn Git,
        home: &Path,
        start: &Path,
    ) -> (Result<Layout, Refusal>, Vec<String>) {
        let variable = |name: &str| (name == "HOME").then(|| home.into());
        let context = Context::new(files, git, &variable).expect("a context");
        let loaded = load(&context).expect("a valid configuration");
        let agents = Agents::new(&loaded, None);
        let folders = Folders::default();
        let own = vec![context.clone(); agents.all().count()];
        let main = Path::new(FOO);
        let paths = Paths::new(&context, &own, &loaded, &agents, &folders, main, None);
        let mut paths = paths.expect("the paths");
        let node = |path: &Path| context.files.node(path);
        let entries = paths.all(start, &mut Vec::new()).expect("the paths");
        (layout(&entries, start, false, 0, &node), paths.notes)
    }

    /// The option of the closest bind mount around a path.
    fn bound<'l>(layout: &'l Layout, path: &str) -> Option<&'l str> {
        let binds = layout.arguments.windows(3).filter_map(|it| match it {
            [
                Argument::Text(option),
                Argument::Open(_),
                Argument::Text(place),
            ] => Path::new(path)
                .starts_with(place)
                .then_some((place.len(), option.to_str()?)),
            _ => None,
        });
        Some(binds.max_by_key(|(depth, _)| *depth)?.1)
    }

    /// VERIFIES write-set:git-hooks-stay-protected
    #[test]
    fn each_main_checkout_keeps_its_hooks() {
        let opens = "[jail]\nwrite = [\"~/Projects/*.ws/\"]\n";
        // The start folder, the other places of its repository, and the git folder.
        for (config, start, places, git) in [
            ("", "target/foo", &[][..], "target/foo/.git"),
            ("", "a@fix", &["a", "a/.git"], "a/.git"),
            ("", "h", &["h/.bare", "h/main"], "h/.bare"),
            ("", "h/main", &["h/.bare"], "h/.bare"),
            (opens, "a", &["a/.git"], "b.ws/deep/er/b/.git"),
            (opens, "a", &["a/.git"], "b.ws/shared.git"),
        ] {
            let inside = |path: &str| format!("/h/Projects/{path}");
            let files = user(config)
                .with(&inside("target/foo/.git/config"), "")
                .with(&inside("a/.git/config"), "")
                .with(&inside("a/.git/worktrees/fix/gitdir"), "")
                .with(&inside("a@fix/.git"), "gitdir: ../a/.git/worktrees/fix")
                .with(&inside("h/.git"), "gitdir: ./.bare")
                .with(&inside("h/.bare/config"), "")
                .with(&inside("h/.bare/worktrees/main/gitdir"), "")
                .with(&inside("h/main/.git"), "gitdir: ../.bare/worktrees/main")
                .with(&inside("b.ws/deep/er/b/.git/config"), "")
                .with(&inside("b.ws/shared.git/HEAD"), "")
                .with(&inside("b.ws/shared.git/config"), "")
                .with(&inside("b.ws/shared.git/worktrees/x/gitdir"), "");
            let repository = Repository {
                main: inside(places.first().unwrap_or(&start)).into(),
                places: places.iter().map(|it| inside(it).into()).collect(),
                ..Repository::default()
            };
            let start = PathBuf::from(inside(start));
            let git_of = FakeGit(Some(repository));
            let (layout, notes) = laid_out(&files, &git_of, Path::new("/h"), &start);
            let layout = layout.expect("a layout");
            for (name, option) in [
                ("hooks/new", "--ro-bind-fd"),
                ("config", "--ro-bind-fd"),
                ("index", "--bind-fd"),
            ] {
                let path = inside(&format!("{git}/{name}"));
                assert_eq!(bound(&layout, &path), Some(option), "{start:?} {path}");
            }
            let hooks = PathBuf::from(inside(&format!("{git}/hooks")));
            let config = PathBuf::from(inside(&format!("{git}/config.worktree")));
            assert!(layout.git.contains(&(hooks, None)), "{start:?}");
            assert!(layout.git.contains(&(config, Some(""))), "{start:?}");
            let folder = Argument::Open(inside(git).into());
            assert!(layout.arguments.contains(&folder), "{start:?}");
            assert!(notes.is_empty(), "{notes:?}");
        }
    }

    /// VERIFIES write-set:git-hooks-stay-protected
    #[test]
    fn a_nested_repository_is_guarded_where_a_line_opens_it() {
        let (inner, below) = ("~/Projects/foo/in/", "~/Projects/foo/sub/");
        let git = "~/Projects/foo/in/.git/";
        // The line, the start, a repository, and whether its hooks are closed.
        for (line, start, repository, is_guarded) in [
            ("", "foo", "foo/in", false),
            ("", "foo/sub", "foo/sub/in", false),
            ("", "foo@fix", "foo/in", false),
            (inner, "foo", "foo/in", true),
            (inner, "foo/sub", "foo/in", true),
            (inner, "foo", "foo/sub/in", false),
            (inner, "foo@fix", "foo/in", true),
            (git, "foo", "foo/in", true),
            (below, "foo", "foo/sub/in", true),
            (below, "foo@fix", "foo/sub/in", true),
            // The start folder is in no repository itself.
            ("", "ws", "ws/deep/b", true),
        ] {
            let inside = |path: &str| format!("/h/Projects/{path}");
            let files = user(&format!("[jail]\nwrite = [\"{line}\"]\n").replace("\"\"", ""))
                .with(&inside("foo/.git/config"), "")
                .with(&inside("foo/.git/worktrees/fix/gitdir"), "")
                .with(&inside("foo@fix/.git"), "gitdir: ../foo/.git/worktrees/fix")
                .with(&inside("foo/in/.git/config"), "")
                .with(&inside("foo/sub/in/.git/config"), "")
                .with(&inside("ws/deep/b/.git/config"), "");
            let git = FakeGit(start.starts_with("foo").then(|| {
                Repository {
                    main: inside("foo").into(),
                    places: ["foo", "foo/.git", "foo@fix"]
                        .map(|it| inside(it).into())
                        .into(),
                    ..Repository::default()
                }
            }));
            let start = PathBuf::from(inside(start));
            let (layout, _) = laid_out(&files, &git, Path::new("/h"), &start);
            let layout = layout.expect("a layout");
            let closed = if is_guarded {
                "--ro-bind-fd"
            } else {
                "--bind-fd"
            };
            for (name, option) in [
                ("hooks/new", closed),
                ("config", closed),
                ("index", "--bind-fd"),
            ] {
                let path = inside(&format!("{repository}/.git/{name}"));
                assert_eq!(
                    bound(&layout, &path),
                    Some(option),
                    "{line} {start:?} {path}"
                );
            }
        }
    }

    /// VERIFIES write-set:session-writes-its-repository
    #[test]
    fn a_place_that_names_no_checkout_back_has_a_note() {
        for (write, option) in [("", "--ro-bind-fd"), ("\"~/Projects/bar/\"", "--bind-fd")] {
            let (link, place) = ("/h/Projects/foo/.git", "/h/Projects/bar/.git");
            let files = user(&format!("[jail]\nwrite = [{write}]\n"))
                .with(link, "gitdir: ../bar/.git")
                .with("/h/Projects/bar/.git/config", "");
            let git = FakeGit(Some(Repository {
                main: FOO.into(),
                one_sided: Some((link.into(), place.into())),
                ..Repository::default()
            }));
            let (layout, notes) = laid_out(&files, &git, Path::new("/h"), Path::new(FOO));
            let layout = layout.expect("a layout");
            assert_eq!(bound(&layout, &format!("{place}/index")), Some(option));
            let names = |it: &String| {
                [link, place, "only where a line of `jail.write` opens it"]
                    .iter()
                    .all(|text| it.contains(text))
            };
            assert!(notes.iter().any(names), "{write}: {notes:?}");
        }
    }

    /// VERIFIES write-set:patterns-open-more-folders
    /// VERIFIES write-set:projects-are-read-only
    /// VERIFIES write-set:git-hooks-stay-protected
    #[test]
    fn a_line_opens_the_projects_from_each_start() {
        const RO: &str = "--ro-bind-fd";
        const RW: &str = "--bind-fd";
        for (line, option) in [
            ("\"~/Projects/\"", RW),
            // A line that starts above the projects has no effect in them.
            ("\"~/Projects/\", \"~/\", \"~/**/bar/\"", RW),
            ("\"~/\"", RO),
            ("\"~/*/\"", RO),
            ("\"~/**/bar/\", \"~/Projects/g/\"", RO),
        ] {
            for (start, is_repository) in [
                ("/foo", true),
                ("/g/deep", true),
                ("/notes", false),
                ("", false),
            ] {
                let files = format!(
                    "[jail]\nprojects = [\"~/Projects\", \"~/Projects/sub\"]\n\
                     protected = [\"~/Projects/kept/\"]\n\
                     show = [\"~/Projects/*.md\", \"!~/Projects/hidden/\"]\n\
                     write = [{line}, \"!~/Projects/closed/\"]\n"
                );
                let mut files = user(&files);
                for path in [
                    "/h/.gitconfig",
                    "/h/.config/git/config",
                    // The projects folder can be a repository itself.
                    "/h/Projects/.git/config",
                    "/h/Projects/sub/tool/.git/config",
                    "/h/Projects/foo/.git/config",
                    "/h/Projects/g/deep/.git/config",
                    "/h/Projects/bar/.git/config",
                    "/h/Projects/notes/file",
                    "/h/Projects/kept/file",
                    "/h/Projects/closed/file",
                    "/h/Projects/hidden/file",
                    "/h/Projects/read.md",
                ] {
                    files = files.with(path, "");
                }
                let start = PathBuf::from(format!("/h/Projects{start}"));
                let git = FakeGit(is_repository.then(|| Repository {
                    main: start.clone(),
                    places: vec![start.clone()],
                    ..Repository::default()
                }));
                let (layout, _) = laid_out(&files, &git, Path::new("/h"), &start);
                let layout = layout.expect("a layout");
                for (path, option) in [
                    ("bar/file", option),
                    ("read.md", option),
                    ("bar/.git/index", option),
                    ("sub/tool/file", option),
                    ("sub/tool/.git/config", RO),
                    (".git/index", option),
                    (".git/hooks/new", RO),
                    (".git/config", RO),
                    ("bar/.git/hooks/new", RO),
                    ("bar/.git/config", RO),
                    ("kept/file", RO),
                    ("closed/file", RO),
                ] {
                    let path = format!("/h/Projects/{path}");
                    let found = bound(&layout, &path);
                    assert_eq!(found, Some(option), "{line} {start:?} {path}");
                }
                let hidden = Argument::Text("/h/Projects/hidden".into());
                assert!(layout.arguments.contains(&hidden), "{line} {start:?}");
            }
        }
    }

    /// VERIFIES write-set:git-hooks-stay-protected
    #[test]
    fn a_repository_with_no_protected_commondir_has_one_note() {
        const TOKEN: &str = "made-up-token";
        let other = format!("[core]\n\tbare = true\n[a]\n\tworktree = {TOKEN}\n");
        // The two configurations, and the parts of the note.
        for (a, b, parts) in [
            ("", "[core]\n\tbare = true\n", &[][..]),
            ("", &other, &["/b/.git/config", "line 4 ", "is 0"]),
            (&other, &other, &["/a/.git/config", "line 4 ", "is 1"]),
        ] {
            let files = user("[jail]\nwrite = [\"~/Projects/g/\"]\n")
                .with("/h/Projects/g/a/.git/config", a)
                .with("/h/Projects/g/b/.git/config", b);
            let lay = |files: &FakeFiles| {
                laid_out(files, &FakeGit(None), Path::new("/h"), Path::new(FOO))
            };
            let (layout, notes) = lay(&files);
            let made = layout.expect("a layout").git;
            let is_made = |top: &str| {
                let path = PathBuf::from(format!("/h/Projects/g/{top}/.git/commondir"));
                made.contains(&(path, Some(OWN)))
            };
            assert_eq!([is_made("a"), is_made("b")], [a.is_empty(), false]);
            assert_eq!(notes.len(), usize::from(!parts.is_empty()), "{notes:?}");
            let note = notes.concat();
            assert!(parts.iter().all(|part| note.contains(part)), "{note}");

            // One that is there stops the start, and names the line too.
            let files = files.with("/h/Projects/g/b/.git/commondir", OWN);
            let refused = start_in(&files, FOO, &[]).err().expect("no start");
            let text = format!("{refused} {}", refused.next());
            assert!(text.contains("/b/.git/commondir"), "{text}");
            assert!(text.contains("/b/.git/config"), "{text}");
            // The stop names the second cause of a bare repository too.
            let line = if b == other { "line 4 " } else { "line 2 " };
            assert!(text.contains(line), "{text}");
            assert!(text.contains("Change it on the host"), "{text}");
            assert!(!format!("{note}{text}").contains(TOKEN), "{note} {text}");
        }
    }

    /// VERIFIES write-set:git-hooks-stay-protected
    #[test]
    fn a_start_beside_a_too_large_configuration_keeps_each_protection() {
        const RO: &str = "--ro-bind-fd";
        let home = Home::new("", &[]);
        home.write("Projects/foo/.git/HEAD", "ref: refs/heads/a\n");
        home.write("Projects/foo/.git/objects/a", "");
        home.write("Projects/foo/.git/index", "");
        home.write(
            "Projects/foo/.git/worktrees/fix/gitdir",
            "../../../../foo@fix/.git\n",
        );
        home.write(
            "Projects/foo@fix/.git",
            "gitdir: ../foo/.git/worktrees/fix\n",
        );
        home.write("Projects/foo/inside/a", "");
        home.write("Projects/foo/.git/config", "");
        let path = |name: &str| home.path("Projects").join(name);
        let config = std::fs::File::options()
            .write(true)
            .open(path("foo/.git/config"));
        config.expect("a file").set_len(1 << 40).expect("a size");
        // Elsewhere than in the main checkout, no command can write in the git folder.
        for (start, index) in [("foo", "--bind-fd"), ("foo/inside", RO), ("foo@fix", RO)] {
            let host = home.path("");
            let (layout, notes) = laid_out(&HostFiles, &HostGit, &host, &path(start));
            let layout = layout.expect("a layout");
            for (name, option) in [
                ("hooks/new", RO),
                ("config", RO),
                ("config.worktree", RO),
                ("index", index),
            ] {
                let place = path("foo/.git").join(name);
                let found = bound(&layout, place.to_str().expect("a path"));
                assert_eq!(found, Some(option), "{start} {name}");
            }
            let is_held = layout.arguments.contains(&Argument::Open(path("foo/.git")));
            assert_eq!(is_held, start == "foo", "{start}");
            let is_told = notes.iter().any(|it| it.contains("cannot read"));
            assert_eq!(is_told, start != "foo/inside", "{start}: {notes:?}");
        }
    }

    /// VERIFIES write-set:git-hooks-stay-protected
    #[test]
    fn a_configuration_that_does_not_open_allows_no_commondir() {
        let files = user("[jail]\nwrite = [\"~/Projects/bar/\"]\n")
            .with("/h/Projects/bar/.git/commondir", OWN);
        let refused = start_in(&files, FOO, &[]).err().expect("no start");
        assert_eq!(refused.kind(), "invalid-config");
        let next = "cannot read /h/Projects/bar/.git/config. Change it on the host";
        assert!(refused.next().contains(next), "{}", refused.next());
    }

    /// VERIFIES write-set:git-hooks-stay-protected
    #[test]
    fn the_note_names_the_repository_of_the_start_folder_first() {
        const OTHER: &str = "[core]\n\tworktree = a\n";
        let inside = |path: &str| format!("/h/Projects/{path}");
        // The git folder of the start, and the parts of the note. The program protects
        // the one of a submodule with no promise, so no note names it.
        for (git, parts) in [
            ("z/.git", ["/z/.git/commondir", "is 1"]),
            ("top/.git/modules/z", ["/g/a/.git/commondir", "is 0"]),
        ] {
            let mut files = user("[jail]\nwrite = [\"~/Projects/g/\"]\n")
                .with(&inside("g/a/.git/config"), OTHER)
                .with(&inside("top/.git/HEAD"), "")
                .with(&inside(&format!("{git}/config")), OTHER)
                .with(&inside(&format!("{git}/worktrees/fix/gitdir")), "")
                .with(
                    &inside("z@fix/.git"),
                    format!("gitdir: ../{git}/worktrees/fix"),
                );
            if git != "z/.git" {
                files = files.with(&inside("z/.git"), format!("gitdir: ../{git}"));
            }
            let start = PathBuf::from(inside("z"));
            let git = FakeGit(Some(Repository {
                main: start.clone(),
                places: ["z", git, "z@fix"].map(|it| inside(it).into()).into(),
                ..Repository::default()
            }));
            let (_, notes) = laid_out(&files, &git, Path::new("/h"), &start);
            assert_eq!(notes.len(), 1, "{notes:?}");
            let is_named = parts.iter().all(|part| notes[0].contains(part));
            assert!(is_named, "{notes:?}");
        }
    }

    /// VERIFIES write-set:git-hooks-stay-protected
    /// VERIFIES write-set:protected-files-join-the-guard
    #[test]
    fn a_line_for_a_git_folder_keeps_its_hooks() {
        for top in ["/h/Projects", "/h/Projects/bar"] {
            let config = format!(
                "[jail]\nprotected_project_files = [\".git/own\"]\nwrite = [\"{top}/.git/\"]\n"
            );
            let files = user(&config)
                .with(&format!("{top}/.git/config"), "")
                .with(&format!("{top}/.git/own"), "");
            let start = Path::new(FOO);
            let (layout, _) = laid_out(&files, &FakeGit(None), Path::new("/h"), start);
            let layout = layout.expect("a layout");
            for (name, option) in [
                ("index", "--bind-fd"),
                ("hooks/new", "--ro-bind-fd"),
                ("config", "--ro-bind-fd"),
                ("own", "--ro-bind-fd"),
            ] {
                let path = format!("{top}/.git/{name}");
                assert_eq!(bound(&layout, &path), Some(option), "{path}");
            }
        }
    }

    /// VERIFIES write-set:git-hooks-stay-protected
    /// VERIFIES write-set:protected-files-join-the-guard
    /// VERIFIES write-set:patterns-open-more-folders
    #[test]
    fn a_catalog_file_opens_no_hooks_of_a_neighbor() {
        const RO: &str = "--ro-bind-fd";
        const RW: &str = "--bind-fd";
        for (line, bar, deep) in [
            ("~/Projects/bar/", RW, RO),
            ("~/Projects/g/", RO, RW),
            ("~/Projects/", RW, RW),
            // A line that starts above the projects has no effect in them.
            ("~/", RO, RO),
        ] {
            let config = "tools = [\"mine\"]\n[jail]\nprotected = [\"~/Projects/g/kept/\"]\n\
                          protected_project_files = [\"own\"]\nwrite = [\"!~/Projects/g/closed/\"]\n";
            let tool = format!(
                "version = 1\ndescription = \"A tool\"\nkind = \"tool\"\nwrite = [\"{line}\"]\n"
            );
            let mut files = user(config).with(&format!("{FOLDER}/tools/mine.toml"), tool);
            for path in [
                "/h/.gitconfig",
                "/h/.config/git/config",
                "/h/Projects/bar/.git/config",
                "/h/Projects/bar/own",
                "/h/Projects/g/deep/.git/config",
                "/h/Projects/g/deep/own",
                "/h/Projects/g/kept/file",
                "/h/Projects/g/closed/file",
            ] {
                files = files.with(path, "");
            }
            let (layout, _) = laid_out(&files, &FakeGit(None), Path::new("/h"), Path::new(FOO));
            let layout = layout.expect("a layout");
            for (path, option) in [
                ("bar/file", bar),
                ("bar/.git/index", bar),
                ("bar/.git/hooks/new", RO),
                ("bar/.git/config", RO),
                ("bar/own", RO),
                ("g/deep/file", deep),
                ("g/deep/.git/hooks/new", RO),
                ("g/deep/.git/config", RO),
                ("g/deep/own", RO),
                ("g/kept/file", RO),
                ("g/closed/file", RO),
            ] {
                let found = bound(&layout, &format!("/h/Projects/{path}"));
                assert_eq!(found, Some(option), "{line} {path}");
            }
        }
    }

    /// VERIFIES write-set:patterns-open-more-folders
    /// VERIFIES jail:missing-path-is-handled-by-its-kind
    /// VERIFIES jail:read-only-inside-writable
    #[test]
    fn a_catalog_file_opens_nothing_behind_a_link_of_a_neighbor() {
        let created = "/h/Projects/bar/new";
        for (line, opened) in [
            ("~/Projects/bar/link/", Some(None)),
            ("~/Projects/bar/link/new/", Some(None)),
            ("~/Projects/bar/broken/", Some(None)),
            ("~/Projects/bar/broken/new/", Some(None)),
            // The program still creates a missing path with no link on its way.
            ("~/Projects/bar/new/", Some(Some(created))),
            // A changeable link outside the projects still stops the start.
            ("~/w/link/", None),
        ] {
            for write in ["\"~/w/\"", "\"~/w/\", \"~/Projects/bar/\""] {
                let config = format!("tools = [\"mine\"]\n[jail]\nwrite = [{write}]\n");
                let tool = format!(
                    "version = 1\ndescription = \"A tool\"\nkind = \"tool\"\nwrite = [\"{line}\"]\n"
                );
                let files = user(&config)
                    .with(&format!("{FOLDER}/tools/mine.toml"), tool)
                    .with("/h/w/file", "")
                    .with("/h/target/file", "")
                    .with_link("/h/w/link", "/h/target")
                    .with_link("/h/Projects/bar/link", "/h/target")
                    .with_link("/h/Projects/bar/broken", "/h/none");
                let start = Path::new(FOO);
                let (layout, _) = laid_out(&files, &FakeGit(None), Path::new("/h"), start);
                let Some(opened) = opened else {
                    let refusal = layout.err();
                    let is_link = matches!(refusal, Some(Refusal::ChangeableLink { .. }));
                    assert!(is_link, "{line}: {refusal:?}");
                    continue;
                };
                let layout = layout.unwrap_or_else(|why| panic!("{line} {write}: {why:?}"));
                for path in ["/h/target/file", "/h/target/new/file", "/h/none/file"] {
                    assert_ne!(bound(&layout, path), Some("--bind-fd"), "{line} {path}");
                }
                let is_made = |top: &str| layout.create.iter().any(|(it, _)| it.starts_with(top));
                assert!(
                    !is_made("/h/target") && !is_made("/h/none"),
                    "{line} {write}"
                );
                assert!(opened.is_none_or(is_made), "{line} {write}");
            }
        }
    }

    /// VERIFIES jail:links-stay-links
    /// VERIFIES jail:read-only-inside-writable
    #[test]
    fn a_line_opens_nothing_behind_a_link_of_a_neighbor() {
        const RO: Option<&str> = Some("--ro-bind-fd");
        const RW: Option<&str> = Some("--bind-fd");
        const FILE: &str = "/h/target/config";
        let (neighbor, target) = (
            "write = [\"~/Projects/bar/\"]\n",
            "write = [\"~/target/\"]\n",
        );
        let config = "~/Projects/bar/link/config";
        // The other lines, the list and the line, a place, and its mount. No mount at all
        // is a stop. `~/.tool` leads to `bar`, and `P` stands for the projects.
        for (other, list, line, place, found) in [
            ("", "show", config, FILE, Some(None)),
            ("", "show", "~/Projects/bar/link/c*", FILE, Some(None)),
            ("", "show", "~/Projects/bar/link/", FILE, Some(None)),
            (neighbor, "show", config, "", None),
            // The line still keeps a file read-only.
            (target, "show", config, FILE, Some(RO)),
            (
                "show = [\"~/target/\"]\n",
                "show",
                "!~/Projects/bar/link/config",
                FILE,
                Some(None),
            ),
            // The place of the link counts, and not the start of the line.
            ("", "show", "~/.tool/link/config", FILE, Some(None)),
            (neighbor, "show", "~/.tool/link/config", "", None),
            (target, "show", "~/.tool/link/config", FILE, Some(RO)),
            ("", "write", "~/.tool/link/", FILE, Some(None)),
            (neighbor, "write", "~/.tool/link/", "", None),
            (target, "write", "~/.tool/link/", FILE, Some(RW)),
            ("", "write", "~/.tool/", "P/bar/file", Some(RW)),
            // Outside the projects, the line opens the place.
            ("", "show", "~/w/link/config", FILE, Some(RO)),
        ] {
            // The folder of the projects can be a link itself.
            for (projects, start) in [("/h/Projects", FOO), ("/data", "/data/foo")] {
                let config = format!("tools = [\"mine\"]\n[jail]\n{other}");
                let tool = format!(
                    "version = 1\ndescription = \"A tool\"\nkind = \"tool\"\n{list} = [\"{line}\"]\n"
                );
                let place = &*place.replace('P', projects);
                let mut files = FakeFiles::default()
                    .with(
                        &format!("{FOLDER}/config.toml"),
                        format!("version = 1\n{config}"),
                    )
                    .with(&format!("{FOLDER}/tools/mine.toml"), tool)
                    .with(&format!("{projects}/foo/file"), "")
                    .with(&format!("{projects}/bar/file"), "")
                    .with("/h/target/config", "")
                    .with_link(&format!("{projects}/bar/link"), "/h/target")
                    .with_link("/h/.tool", &format!("{projects}/bar"))
                    .with_link("/h/w/link", "/h/target");
                if projects != "/h/Projects" {
                    files = files.with_link("/h/Projects", projects);
                }
                let git = FakeGit(None);
                let (layout, _) = laid_out(&files, &git, Path::new("/h"), Path::new(start));
                let case = format!("{other} {list} {line} {projects}");
                let Some(found) = found else {
                    let refusal = layout.err();
                    let is_link = matches!(refusal, Some(Refusal::ChangeableLink { .. }));
                    assert!(is_link, "{case}: {refusal:?}");
                    continue;
                };
                let layout = layout.unwrap_or_else(|why| panic!("{case}: {why:?}"));
                let is_hidden = layout.arguments.contains(&Argument::Text(place.into()));
                if line.starts_with('!') {
                    assert!(is_hidden, "{case}");
                } else {
                    assert_eq!(bound(&layout, place), found, "{case}");
                }
            }
        }
    }

    /// VERIFIES jail:read-only-inside-writable
    #[test]
    fn a_projects_folder_behind_a_link_of_another_one_stops_the_start() {
        for (projects, is_wrong) in [
            ("\"~/Projects\", \"~/Projects/bar/ext/deep\"", true),
            ("\"~/Projects/bar/ext/deep\", \"~/Projects\"", true),
            ("\"~/Projects\", \"~/Projects/bar/ext\"", true),
            // Each one goes through the same link.
            (
                "\"~/Projects\", \"~/Projects/bar/ext\", \"~/Projects/bar/ext/deep\"",
                true,
            ),
            ("\"~/Projects\", \"~/Projects/bar\"", false),
            ("\"~/Projects\", \"~/private/deep\"", false),
            // No session can change a link above the first folder.
            ("\"~/link\", \"~/link/bar\"", false),
        ] {
            let home = Home::new(&format!("[jail]\nprojects = [{projects}]\n"), &[]);
            home.write("private/deep/file", "");
            home.write("Projects/bar/file", "");
            symlink(home.path("private"), home.path("Projects/bar/ext")).expect("a link");
            symlink(home.path("Projects"), home.path("link")).expect("a link");
            let why = home.start(&[], "true").err();
            assert_eq!(why.is_some(), is_wrong, "{projects}: {why:?}");
            if let Some(why) = why {
                assert_eq!(why.exit().code(), 78);
                let (link, end) = (home.text("Projects/bar/ext"), home.text("private"));
                assert!(
                    why.to_string()
                        .contains(&format!("the link {link} to {end},")),
                    "{why}"
                );
                assert!(why.next().contains("in jail.projects"), "{}", why.next());
                assert!(
                    why.next().contains(&format!("write `{end}")),
                    "{}",
                    why.next()
                );
            }
        }
    }

    /// VERIFIES write-set:git-hooks-stay-protected
    #[test]
    fn a_link_to_the_hooks_counts_only_where_the_session_writes() {
        let opens = "write = [\"~/Projects/x/\"]\n";
        for (config, start, is_named) in [
            ("", "/h/Projects/x/a", true),
            ("", "/h/Projects", false),
            ("show = [\"~/shown/\"]\n", "/h/shown", false),
            (
                "protected = [\"~/Projects/x/\"]\n",
                "/h/Projects/x/a",
                false,
            ),
            (opens, "/h/Projects/foo", true),
            (
                "write = [\"~/Projects/x/\", \"!~/Projects/x/a/\"]\n",
                "/h/Projects/foo",
                false,
            ),
            (
                "write = [\"~/Projects/x/\"]\nprotected = [\"~/Projects/x/a/\"]\n",
                "/h/Projects/foo",
                false,
            ),
        ] {
            let files = ["/h/Projects/x/a", "/h/shown/a"].iter().fold(
                user(&format!("[jail]\n{config}")),
                |files, top| {
                    let hooks = format!("{top}/.git/hooks");
                    files
                        .with(&format!("{top}/.git/config"), "")
                        .with(&format!("{top}/own/file"), "")
                        .with_link(&hooks, "../own")
                },
            );
            let start = Path::new(start);
            let (layout, notes) = laid_out(&files, &FakeGit(None), Path::new("/h"), start);
            layout.expect("a layout");
            let is_told = notes.iter().any(|note| note.contains("/x/a/.git/hooks"));
            assert_eq!(is_told, is_named, "{config} {start:?}: {notes:?}");
        }
    }

    /// Names of a git folder, a checkout, or an entry, right and wrong ones.
    fn git_name() -> impl Strategy<Value = &'static str> {
        prop::sample::select(vec![
            "ROOT/P/a/.git",
            "ROOT/P/a/.git/worktrees/x",
            "ROOT/P/b/.git/worktrees/x",
            "ROOT/O/a/.git",
            "ROOT/O/a/.git/worktrees/x",
            "ROOT/P/../O/a/.git/worktrees/x",
            "../../O/a/.git/worktrees/x",
            "../a/.git/worktrees/x",
            "ROOT/P/out/a/.git/worktrees/x",
            "ROOT/P/b/.git",
            "ROOT/O/b/.git",
            "../../../../../O/b/.git",
            "../../../../../../P/b/.git",
            "ROOT/P/out/b/.git",
            "ROOT/P",
            "ROOT/O/a",
            "ROOT/P/a",
            "../../../O/a",
        ])
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(200))]
        /// VERIFIES write-set:git-folders-stay-inside-the-projects
        #[test]
        fn no_git_folder_outside_the_projects_becomes_writable(
            links in prop::collection::vec(prop::option::of(git_name()), 4),
            backs in prop::collection::vec(git_name(), 3),
            trees in prop::collection::vec(prop::option::of(git_name()), 3),
            start in prop::sample::select(vec!["P/a", "P/b", "P/b/deep", "P/a/.git"]),
            opens in any::<bool>(),
        ) {
            let folder = tempfile::tempdir().expect("a folder");
            let root = folder.path().canonicalize().expect("a real folder");
            let write = |path: &str, text: &str| {
                let path = root.join(path);
                std::fs::create_dir_all(path.parent().expect("a folder")).expect("a folder");
                std::fs::write(path, text.replace("ROOT", &root.to_string_lossy())).expect("a file");
            };
            let line = if opens { "\"~/O/a/\"" } else { "" };
            write(
                ".config/agents-bunker/config.toml",
                &format!("version = 1\n[jail]\nprojects = [\"~/P\"]\nwrite = [{line}]\n"),
            );
            symlink("../O", { std::fs::create_dir_all(root.join("P")).expect("a folder"); root.join("P/out") })
                .expect("a link");
            // Each checkout has a git folder or a `.git` file.
            for (top, link) in ["P/a", "P/b", "O/a", "O/b"].iter().zip(&links) {
                write(&format!("{top}/deep/file"), "");
                if let Some(name) = link {
                    write(&format!("{top}/.git"), &format!("gitdir: {name}\n"));
                }
            }
            for (index, top) in ["P/a", "P/b", "O/a"].iter().enumerate() {
                if links[index].is_none() {
                    let tree = trees[index].map_or_else(String::new, |it| format!("\tworktree = {it}\n"));
                    write(&format!("{top}/.git/config"), &format!("[core]\n\tbare = false\n{tree}"));
                    write(&format!("{top}/.git/HEAD"), "ref: refs/heads/a\n");
                    write(&format!("{top}/.git/objects/x"), "");
                    write(&format!("{top}/.git/refs/x"), "");
                    write(&format!("{top}/.git/worktrees/x/gitdir"), &format!("{}\n", backs[index]));
                }
            }
            let start = root.join(start);
            prop_assume!(HostFiles.node(&start) == Node::Folder);
            let (layout, _) = laid_out(&HostFiles, &HostGit, &root, &start);
            // A refused start opens nothing.
            let Ok(layout) = layout else { return Ok(()) };
            for it in layout.arguments.windows(2) {
                let [Argument::Text(option), Argument::Open(place)] = it else { continue };
                let is_named = opens && place.starts_with(root.join("O/a"));
                prop_assert!(
                    option != "--bind-fd" || place.starts_with(root.join("P")) || is_named,
                    "{}", place.display()
                );
            }
        }
    }

    /// Tells whether the arguments show a path read-only.
    fn closes(layout: &Layout, path: &Path) -> bool {
        let bind = [
            Argument::Text("--ro-bind-fd".into()),
            Argument::Open(path.to_owned()),
            Argument::Text(path.into()),
        ];
        layout.arguments.windows(3).any(|it| it == bind)
    }

    /// VERIFIES jail:read-only-inside-writable
    #[test]
    fn a_git_file_behind_a_link_is_read_only() {
        for (link, is_folder) in [
            (".gitconfig", false),
            (".config/git", true),
            (".config/git/config", false),
            (".config/git/hooks", true),
            (".config/git/hooks/deep/colors", false),
        ] {
            let folder = tempfile::tempdir().expect("a folder");
            let home = folder.path().canonicalize().expect("a real folder");
            let (link, foo) = (home.join(link), home.join("Projects/foo"));
            let place = foo.join("dots/place");
            std::fs::create_dir_all(link.parent().expect("a folder")).expect("a folder");
            std::fs::create_dir_all(foo.join("dots")).expect("a folder");
            symlink(&place, &link).expect("a link");

            // A command could create the file of a link to nothing.
            assert_eq!(
                on_the_host(&home, &foo),
                Err(Refusal::Creatable(
                    if is_folder { "folder" } else { "file" },
                    link.clone()
                ))
            );
            // No command writes in the folder of another project.
            let bar = home.join("Projects/bar");
            std::fs::create_dir(&bar).expect("a folder");
            on_the_host(&home, &bar).expect("a layout");

            let file = if is_folder {
                std::fs::create_dir(&place).expect("a folder");
                place.join("config")
            } else {
                place.clone()
            };
            std::fs::write(&file, "").expect("a file");
            let layout = on_the_host(&home, &foo).expect("a layout");
            // The folder of git is private, with each file in it.
            let is_closed = closes(&layout, &place) || closes(&layout, &file);
            assert!(is_closed, "{link:?}: {:?}", layout.arguments);
        }
    }

    /// A real home folder with these files, and a session in `Projects/foo`.
    fn session(files: &[(&str, &str)], links: &[(&str, &str)]) -> Result<Layout, Refusal> {
        let folder = tempfile::tempdir().expect("a folder");
        let home = folder.path().canonicalize().expect("a real folder");
        let parent = |path: &Path| {
            std::fs::create_dir_all(path.parent().expect("a folder")).expect("a folder");
        };
        for (link, target) in links {
            parent(&home.join(link));
            symlink(home.join(target), home.join(link)).expect("a link");
        }
        for (file, text) in files.iter().chain(&[("Projects/foo/file", "")]) {
            parent(&home.join(file));
            std::fs::write(home.join(file), text).expect("a file");
        }
        let place = |path: PathBuf| {
            path.strip_prefix(&home)
                .map_or_else(|_| path.clone(), Path::to_owned)
        };
        let layout = on_the_host(&home, &home.join("Projects/foo"));
        let layout = layout.map(|mut layout| {
            for argument in &mut layout.arguments {
                *argument = match argument.clone() {
                    Argument::Text(text) => Argument::Text(place(text.into()).into()),
                    Argument::Open(path) => Argument::Open(place(path)),
                    other => other,
                };
            }
            layout
        });
        layout.map_err(|refusal| match refusal {
            Refusal::Login { path, folder } => Refusal::Login {
                path: place(path),
                folder: place(folder),
            },
            Refusal::Creatable(kind, path) => Refusal::Creatable(kind, place(path)),
            other => other,
        })
    }

    /// Tells whether an argument names a path of the home folder.
    fn names(layout: &Layout, path: &str) -> bool {
        layout.arguments.contains(&Argument::Text(path.into()))
    }

    const LOGIN: &str = ".config/git/credentials";

    /// VERIFIES jail:layout-has-safe-defaults
    #[test]
    fn a_link_of_the_git_login_into_a_visible_folder_stops_the_start() {
        for (link, place, file, stops) in [
            // `foo` is writable, and `bar` is read-only.
            (LOGIN, "Projects/foo/login", true, true),
            (LOGIN, "Projects/foo/login", false, true),
            (LOGIN, "Projects/bar/login", true, true),
            (LOGIN, "Projects/bar/login", false, true),
            (".config/git", "Projects/foo/git/credentials", true, true),
            (".config/git", "Projects/bar/git/credentials", true, true),
            (".config/git", "Projects/bar/git/other", true, false),
            (".config", "Projects/foo/dots/git/credentials", true, true),
            (".config", "Projects/bar/dots/git/credentials", true, true),
            (".config", "Projects/bar/dots/git/other", true, false),
            // The session does not see this folder.
            (LOGIN, "closed/login", true, false),
            (LOGIN, "closed/login", false, false),
            (".config/git", "closed/git/credentials", true, false),
        ] {
            let target = match link {
                LOGIN => place,
                ".config" => place.rsplitn(3, '/').last().expect("a folder"),
                _ => place.rsplit_once('/').expect("a folder").0,
            };
            // The folder of a missing file exists.
            let beside = format!("{}/beside", place.rsplit_once('/').expect("a folder").0);
            let files = [(if file { place } else { &beside }, "planted")];
            let result = session(&files, &[(link, target)]);
            let folder = Path::new(place).parent().expect("a folder").to_owned();
            if stops {
                let path = LOGIN.into();
                assert_eq!(
                    result,
                    Err(Refusal::Login { path, folder }),
                    "{link} {place}"
                );
            } else {
                let layout = result.expect("a layout");
                assert!(
                    !names(&layout, LOGIN) && !names(&layout, place),
                    "{layout:?}"
                );
            }
        }
    }

    /// VERIFIES jail:layout-has-safe-defaults
    #[test]
    fn the_git_login_in_a_folder_that_the_user_opens_stops_the_start() {
        for (key, text, file, stops) in [
            ("show", "~/.config", LOGIN, true),
            ("write", "~/.config", LOGIN, true),
            ("show", "~/.config/git/credentials", LOGIN, true),
            ("show", "~/.config", ".config/git/config", false),
            // The folder stays a private one.
            ("show", "~/.config/git", LOGIN, false),
            ("show", "~/.config/other", LOGIN, false),
        ] {
            let config = format!("version = 1\n[jail]\n{key} = [\"{text}\"]\n");
            let config = (".config/agents-bunker/config.toml", config.as_str());
            let result = session(
                &[config, (file, "planted"), (".config/other/file", "")],
                &[],
            );
            if stops {
                let (path, folder) = (LOGIN.into(), ".config/git".into());
                assert_eq!(result, Err(Refusal::Login { path, folder }), "{key} {text}");
            } else {
                assert!(!names(&result.expect("a layout"), LOGIN), "{key} {text}");
            }
        }
        // To hide the file alone does not help, where the folder is open.
        let config = "version = 1\n[jail]\nshow = [\"!~/Projects/foo/login\"]\n";
        let files = [
            (".config/agents-bunker/config.toml", config),
            ("Projects/foo/login", "planted"),
        ];
        let result = session(&files, &[(LOGIN, "Projects/foo/login")]);
        assert!(matches!(result, Err(Refusal::Login { .. })), "{result:?}");
    }

    /// VERIFIES jail:read-only-inside-writable
    /// VERIFIES jail:links-stay-links
    #[test]
    fn a_visible_git_folder_behind_a_link_is_read_only() {
        // `foo` is writable, and `bar` is read-only.
        for (link, target, git) in [
            (".config/git", "Projects/foo/git", "Projects/foo/git"),
            (".config/git", "Projects/bar/git", "Projects/bar/git"),
            // The root of the repository.
            (".config/git", "Projects/foo", "Projects/foo"),
            (".config", "Projects/foo/dots", "Projects/foo/dots/git"),
            (".config", "Projects/bar/dots", "Projects/bar/dots/git"),
        ] {
            let (config, other) = (format!("{git}/config"), format!("{git}/other"));
            let catalog =
                Kind::ALL.map(|kind| format!(".config/agents-bunker/{}/file", kind.name()));
            let mut files = vec![(config.as_str(), ""), (other.as_str(), "")];
            files.extend(catalog.iter().map(|path| (path.as_str(), "")));
            let layout = session(&files, &[(link, target)]).expect("a layout");
            assert!(names(&layout, link), "{link}: {layout:?}");
            let is_masked = layout
                .arguments
                .windows(2)
                .any(|it| it == [Argument::Text("--tmpfs".into()), Argument::Text(git.into())]);
            assert!(!is_masked && !names(&layout, &other), "{git}: {layout:?}");
            // `Projects` is read-only, so only a folder in `foo` needs a mount.
            let is_inside = git.starts_with("Projects/foo/");
            assert_eq!(closes(&layout, Path::new(git)), is_inside, "{git}");
            let is_open = layout.arguments.windows(2).any(|it| {
                it == [
                    Argument::Text("--bind-fd".into()),
                    Argument::Open(git.into()),
                ]
            });
            assert!(!is_open, "{git}: {layout:?}");
            assert!(layout.create.iter().all(|(path, _)| !path.ends_with("git")));
        }
    }

    /// VERIFIES jail:read-only-inside-writable
    #[test]
    fn a_git_folder_that_leads_to_nothing_stops_where_a_command_can_write() {
        for (place, stops) in [
            ("Projects/foo/dots", true),
            ("Projects/bar/dots", false),
            ("closed/dots", false),
        ] {
            let missing = format!("{place}/none");
            // The configuration of the program is there, and only `git` is not.
            let files = Kind::ALL.map(|kind| format!("{place}/agents-bunker/{}/x", kind.name()));
            let files = files.each_ref().map(|file| (file.as_str(), ""));
            for links in [
                &[(".config/git", missing.as_str())][..],
                &[(".config", place)],
                &[(".config", "between"), ("between", place)],
            ] {
                let result = session(&files, links);
                if stops {
                    let path = ".config/git".into();
                    assert_eq!(result, Err(Refusal::Creatable("folder", path)), "{links:?}");
                } else {
                    let create = result.expect("a layout").create;
                    let is_git = |(path, _): &(PathBuf, Node)| {
                        path.ends_with("git") || path.ends_with("none")
                    };
                    assert!(!create.iter().any(is_git), "{links:?}: {create:?}");
                }
            }
        }
        // An empty folder is enough, and it is read-only.
        let files =
            Kind::ALL.map(|kind| format!("Projects/foo/dots/agents-bunker/{}/x", kind.name()));
        let mut files: Vec<(&str, &str)> = files.iter().map(|file| (file.as_str(), "")).collect();
        files.push(("Projects/foo/dots/git/other", ""));
        let layout = session(&files, &[(".config", "Projects/foo/dots")]).expect("a layout");
        assert!(closes(&layout, Path::new("Projects/foo/dots/git")));
    }

    /// VERIFIES jail:read-only-inside-writable
    #[test]
    fn a_missing_git_path_stops_only_where_the_host_folder_is_writable() {
        for (writable, git, stops) in [
            // The home folder of a usual session is private.
            (None, &[][..], None),
            (Some(".config"), &[], Some(("folder", ".config/git"))),
            (Some(".config"), &[".config/git/config"], None),
            (
                Some(""),
                &[".config/git/config"],
                Some(("file", ".gitconfig")),
            ),
            (Some(""), &[".gitconfig"], Some(("folder", ".config/git"))),
            (Some(""), &[".gitconfig", ".config/git/config"], None),
        ] {
            for is_linked in [false, true] {
                let folder = tempfile::tempdir().expect("a folder");
                let top = folder.path().canonicalize().expect("a real folder");
                let (real, link) = (top.join("var/u"), top.join("home"));
                let foo = real.join("Projects/foo");
                std::fs::create_dir_all(&foo).expect("a folder");
                symlink("var/u", &link).expect("a link");
                let home = if is_linked { &link } else { &real };
                let ab = real.join(".config/agents-bunker");
                for kind in Kind::ALL {
                    std::fs::create_dir_all(ab.join(kind.name())).expect("a folder");
                }
                // A listed path that is itself a link opens nothing.
                let list = writable.map(|path| match path {
                    "" => format!("write = [{real:?}]"),
                    path => format!("write = [{:?}]", home.join(path)),
                });
                let text = format!("version = 1\n[jail]\n{}\n", list.unwrap_or_default());
                std::fs::write(ab.join("config.toml"), text).expect("a file");
                std::fs::create_dir_all(real.join(".local/state/agents-bunker")).expect("a folder");
                for file in git {
                    let file = real.join(file);
                    std::fs::create_dir_all(file.parent().expect("a folder")).expect("a folder");
                    std::fs::write(file, "").expect("a file");
                }
                let result = on_the_host(home, &foo);
                if let Some((kind, path)) = stops {
                    let refusal = Refusal::Creatable(kind, home.join(path));
                    assert_eq!(result, Err(refusal), "{writable:?} {is_linked}");
                } else {
                    let create = result.expect("a layout").create;
                    let is_own = |(path, _): &(PathBuf, Node)| path.ends_with("agents-bunker");
                    assert!(
                        create.iter().all(is_own),
                        "{writable:?} {is_linked}: {create:?}"
                    );
                }
            }
        }
    }

    /// VERIFIES tokens:secret-file-is-hidden-in-the-jail
    #[test]
    fn the_git_login_of_the_home_folder_stays_out_of_each_open_folder() {
        const FILE: &str = ".git-credentials";
        for (target, stops) in [
            ("Projects/foo/login", true),
            ("Projects/bar/login", true),
            ("closed/login", false),
        ] {
            for file in [target, "Projects/bar/beside"] {
                let files = [(file, "planted"), ("Projects/bar/beside", "")];
                let result = session(&files, &[(FILE, target)]);
                if stops {
                    let folder = Path::new(target).parent().expect("a folder").to_owned();
                    let path = FILE.into();
                    assert_eq!(result, Err(Refusal::Login { path, folder }), "{target}");
                } else {
                    let layout = result.expect("a layout");
                    assert!(!names(&layout, FILE) && !names(&layout, target));
                }
            }
        }
        let git = [(".gitconfig", ""), (".config/git/config", "")];
        for (key, file, stops) in [
            ("show", FILE, true),
            ("write", FILE, true),
            ("write", "other", false),
            ("remove_env", FILE, false),
        ] {
            let folder = tempfile::tempdir().expect("a folder");
            let home = folder.path().canonicalize().expect("a real folder");
            // The last case opens nothing, so the home folder is private.
            let value = if key == "remove_env" {
                "NAME"
            } else {
                home.to_str().expect("text")
            };
            let config = format!("version = 1\n[jail]\n{key} = [{value:?}]\n");
            let foo = home.join("Projects/foo");
            let config = (".config/agents-bunker/config.toml", config.as_str());
            for (path, text) in git.into_iter().chain([config, (file, "planted")]) {
                let path = home.join(path);
                std::fs::create_dir_all(path.parent().expect("a folder")).expect("a folder");
                std::fs::write(path, text).expect("a file");
            }
            for kind in Kind::ALL {
                let kind = home.join(".config/agents-bunker").join(kind.name());
                std::fs::create_dir_all(kind).expect("a folder");
            }
            std::fs::create_dir_all(&foo).expect("a folder");
            let result = on_the_host(&home, &foo);
            if stops {
                let (path, folder) = (home.join(FILE), home.clone());
                assert_eq!(result, Err(Refusal::Login { path, folder }), "{key}");
            } else {
                let arguments = result.expect("a layout").arguments;
                let file = Argument::Text(home.join(FILE).into());
                assert!(!arguments.contains(&file), "{key}: {arguments:?}");
            }
        }
    }

    /// VERIFIES jail:layout-has-safe-defaults
    #[test]
    fn the_git_folder_shows_its_five_parts_and_a_listed_file() {
        let config = "version = 1\n[jail]\nshow = [\"~/.config/git/included\"]\n";
        let mut files = vec![(".config/agents-bunker/config.toml", config)];
        let shown = [
            "config",
            "ignore",
            "attributes",
            "allowed_signers",
            "included",
        ];
        let shown = shown.map(|name| format!(".config/git/{name}"));
        files.extend(shown.iter().map(|path| (path.as_str(), "")));
        let absent = [LOGIN, ".config/git/store", ".config/git/more/file"];
        files.extend(absent.map(|path| (path, "planted")));
        files.push((".config/git/hooks/commit-msg", ""));
        let layout = session(&files, &[]).expect("a layout");
        for path in shown
            .iter()
            .map(String::as_str)
            .chain([".config/git/hooks"])
        {
            assert!(closes(&layout, Path::new(path)), "{path}: {layout:?}");
        }
        for path in absent.into_iter().chain([".config/git/more"]) {
            assert!(!names(&layout, path), "{path}: {layout:?}");
        }
    }

    /// VERIFIES config:configuration-is-read-only-in-the-jail
    /// VERIFIES jail:read-only-inside-writable
    #[test]
    fn a_catalog_folder_with_no_file_is_closed() {
        let folder = tempfile::tempdir().expect("a folder");
        let home = folder.path().canonicalize().expect("a real folder");
        let foo = home.join("Projects/foo");
        let configuration = home.join(".config/agents-bunker");
        std::fs::create_dir_all(&configuration).expect("a folder");
        std::fs::write(configuration.join("config.toml"), "version = 1\n").expect("a file");
        for kind in Kind::ALL {
            let real = foo.join("catalog").join(kind.name());
            std::fs::create_dir_all(&real).expect("a folder");
            symlink(&real, configuration.join(kind.name())).expect("a link");
        }
        let layout = on_the_host(&home, &foo).expect("a layout");
        for kind in Kind::ALL {
            let real = foo.join("catalog").join(kind.name());
            assert!(closes(&layout, &real), "{real:?}");
        }
    }

    /// VERIFIES config:project-files-change-nothing
    #[test]
    fn a_file_of_a_project_changes_nothing() {
        let plain = user("").with("/h/Projects/foo/README.md", "");
        let open = "version = 1\n[jail]\nwrite = [\"~/\"]\nenv = { A = \"b\" }\n";
        let planted = user("")
            .with("/h/Projects/foo/README.md", "")
            .with("/h/Projects/foo/config.toml", open)
            .with("/h/Projects/foo/.config/agents-bunker/config.toml", open);
        let [plain, planted] = [plain, planted].map(|files| given(&files, &[]));
        assert_eq!(plain.arguments, planted.arguments);
        assert_eq!(plain.variables, planted.variables);
    }

    /// The paths of the lists join, with those of each listed agent.
    /// VERIFIES jail:user-extends-the-layout
    /// VERIFIES jail:host-sockets-are-closed
    #[test]
    fn each_list_and_each_listed_agent_opens_its_paths() {
        let config = "agents = [\"demo\"]\n[jail]\n\
            show = [\"~/ro\", \"$UNSET/a\", \"!~/rw/key\"]\nwrite = [\"~/rw/\", \"~/log\"]\n";
        let agent = "version = 1\ndescription = \"A demo\"\ncommand = \"demo\"\n\
            show = [\"!~/demo/\", \"~/demo/set\", \"~/demo/old/\"]\n\
            write = [\"~/state\", \"~/demo/old/\"]\nskills = \"~/skills\"\n";
        let mut files = user(config).with(&format!("{FOLDER}/agents/demo.toml"), agent);
        for path in [
            "ro/a",
            "rw/key",
            "log",
            "demo/set",
            "demo/login",
            "state/a",
            "skills/a",
            "ro/s",
        ] {
            files = files.with(&format!("/h/{path}"), "");
        }
        let given = given(&files, &[("SSH_AUTH_SOCK", "/h/ro/s")]);
        for (option, path) in [
            ("--ro-bind-fd", "/h/ro"),
            ("--bind-fd", "/h/rw"),
            ("--bind-fd", "/h/log"),
            ("--ro-bind-fd", "/h/demo/set"),
            ("--bind-fd", "/h/demo/old"),
            ("--bind-fd", "/h/state"),
        ] {
            assert!(
                holds(&given, &[option, &format!("fd:{path}"), path]),
                "{path}"
            );
        }
        for path in ["/h/rw/key", "/h/ro/s"] {
            assert!(holds(&given, &["--ro-bind", "empty", path]), "{path}");
        }
        // The field `skills` opens no path.
        for name in ["login", "skills"] {
            assert!(!given.arguments.iter().any(|it| it.contains(name)));
        }
    }

    /// VERIFIES jail:variables-can-name-folders
    #[test]
    fn a_variable_holds_an_absolute_path() {
        let files = user("[jail]\nshow = [\"$TOOL_DIR/a\"]\n").with("/srv/b", "");
        for (value, passes) in [
            ("/srv", true),
            ("", true),
            ("docs", false),
            ("/srv/../private", false),
        ] {
            let result = start_in(&files, FOO, &[("TOOL_DIR", value)]);
            assert_eq!(result.is_ok(), passes, "{value}");
            let default = user("[jail]\nshow = [\"$XDG_CACHE_HOME/a\"]\n").with("/srv/b", "");
            for name in ["XDG_CACHE_HOME", "XDG_STATE_HOME"] {
                let other = start_in(&default, FOO, &[(name, value)]);
                assert_eq!(other.is_ok(), passes, "{name} {value}");
            }
            if let Err(why) = result {
                assert_eq!(why.exit().code(), 78);
                assert!(why.to_string().contains("TOOL_DIR"), "{why}");
            }
        }
    }

    /// VERIFIES jail:missing-path-is-handled-by-its-kind
    /// VERIFIES jail:links-stay-links
    #[test]
    fn a_read_only_variable_names_a_folder() {
        for text in ["$TOOL_DIR", "$TOOL_DIR/a"] {
            let files = user(&format!("[jail]\nshow = [{text:?}]\n"));
            let files = files.with("/h/tool/a", "").with_link("/h/link", "tool");
            for (value, place) in [
                ("/h/tool", Some("/h/tool")),
                ("/h/link", Some("/h/tool")),
                ("", None),
            ] {
                let given = given(&files, &[("TOOL_DIR", value)]);
                let place = place.map(|place| text.replace("$TOOL_DIR", place));
                let is_open = place.as_ref().is_some_and(|place| {
                    holds(&given, &["--ro-bind-fd", &format!("fd:{place}"), place])
                });
                assert_eq!(is_open, place.is_some(), "{text} {value}");
                let shows_link = holds(&given, &["--symlink", "tool", "/h/link"]);
                assert_eq!(shows_link, value == "/h/link", "{text} {value}");
            }
            for value in ["/h/none", "/h/Projects/file"] {
                let result = start_in(&files, FOO, &[("TOOL_DIR", value)]);
                let why = result.err().expect("an error");
                assert_eq!(why.exit().code(), 70, "{text} {value}");
                let message = why.to_string();
                assert!(
                    message.contains(value) && message.contains("TOOL_DIR"),
                    "{why}"
                );
            }
        }
    }

    /// VERIFIES jail:missing-path-is-handled-by-its-kind
    #[test]
    fn a_default_folder_can_be_missing() {
        let files = user("[jail]\nshow = [\"$XDG_CACHE_HOME\", \"$XDG_DATA_HOME/a\"]\n");
        let files = files.with("/h/.local/share/a", "");
        let given = given(&files, &[]);
        let path = "/h/.local/share/a";
        assert!(holds(
            &given,
            &["--ro-bind-fd", &format!("fd:{path}"), path]
        ));
        let result = start_in(&files, FOO, &[("XDG_CACHE_HOME", "/h/.cache")]);
        assert_eq!(result.err().expect("an error").exit().code(), 70);
    }

    /// VERIFIES jail:missing-path-is-handled-by-its-kind
    #[test]
    fn a_missing_hidden_path_is_named() {
        let files = user("[jail]\nshow = [\"!~/there\", \"!~/none\"]\n").with("/h/there", "");
        let git = FakeGit::default();
        let variable = |name: &str| (name == "HOME").then(|| "/h".into());
        let context = Context::new(&files, &git, &variable).expect("a context");
        let loaded = load(&context).expect("a valid configuration");
        let agents = Agents::new(&loaded, None);
        let folders = Folders::default();
        let own = vec![context.clone(); agents.all().count()];
        let main = Path::new(FOO);
        let paths = Paths::new(&context, &own, &loaded, &agents, &folders, main, None);
        let paths = paths.expect("the paths");
        assert_eq!(
            paths.lists.notes(&|path| files.node(path)),
            ["`jail.show` holds !~/none, which does not exist, so nothing is closed there"]
        );
        let refused = start_in(&user("[jail]\nwrite = [\"~/none\"]\n"), FOO, &[]);
        let refused = refused.err().expect("an error");
        assert_eq!(refused.exit().code(), 70);
        assert!(refused.to_string().contains("/h/none"), "{refused}");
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

    /// VERIFIES jail:failed-start-runs-nothing
    /// VERIFIES jail:read-only-inside-writable
    #[test]
    fn a_list_of_folders_takes_no_file() {
        for (key, path, starts) in [
            ("projects", "~/Projects", true),
            ("projects", "~/link", true),
            ("projects", "~/none", false),
            ("projects", "~/Projects/foo/file", false),
            ("protected", "~/Projects", true),
            // The program creates it.
            ("protected", "~/none", true),
            ("protected", "~/Projects/foo/file", false),
            ("protected", "~/Projects/foo/file/deep", false),
        ] {
            let files = user(&format!("[jail]\n{key} = [{path:?}]"));
            let files = files.with_link("/h/link", "/h/Projects");
            let result = start_in(&files, FOO, &[]);
            if starts {
                result.expect("a start");
            } else {
                let why = result.err().expect("an error");
                assert_eq!(why.exit().code(), 70, "{key} {path}");
                let path = path.replace('~', "/h");
                assert!(why.to_string().contains(&path), "{why}");
                assert!(
                    why.next()
                        .contains(&format!("put a folder there, or change `jail.{key}`")),
                    "{why}"
                );
            }
        }
        // The default folder counts too.
        let files = FakeFiles::default().with(&format!("{FOLDER}/config.toml"), "version = 1\n");
        let why = start_in(&files, FOO, &[]).err().expect("an error");
        assert!(why.to_string().contains("/h/Projects"), "{why}");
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
