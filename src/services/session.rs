//! The start of a session in the jail.

use std::ffi::OsString;
use std::path::{Component, Path, PathBuf};

use crate::adapters::bubblewrap::{Bubblewrap, Cause, End, Failure, Start, Variables};
use crate::catalog::entries::Kind;
use crate::config::types::{MaskedPath, WritablePath};
use crate::config::values::Values;
use crate::context::{Context, JAIL, set};
use crate::domain::key::printable;
use crate::domain::layout::{Entry, Node, Refusal, Role, behind_links, layout};
use crate::domain::socket;
use crate::domain::text::{PathText, VariableName};
use crate::error::AppError;
use crate::output;
use crate::services::load::{Loaded, load};
use crate::services::project::Project;

/// The setting of the kernel that lets a command type into its terminal.
const TERMINAL_SETTING: &str = "/proc/sys/dev/tty/legacy_tiocsti";

/// The oldest `bwrap` that takes an open descriptor for a mount.
const OLDEST: [u32; 3] = [0, 10, 0];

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
    command: &[OsString],
) -> Result<u8, AppError> {
    let node = |path: &Path| context.files.node(path);
    let home = context.path("~").filter(|home| home.is_absolute());
    if home.is_none_or(|home| behind_links(&home, &node) != Node::Folder) {
        return Err(no_home());
    }
    let loaded = load(context)?;
    works(bubblewrap.version().as_deref())?;
    let folder = context.files.real_folder(Path::new("."));
    let folder =
        folder.map_err(|why| cannot_start(format!("the current folder is gone: {why}")))?;

    let forwards_size = needs_new_session(context);
    let paths = Paths::new(context, &loaded, program)?;
    let layout = layout(&paths.entries, &folder, forwards_size, &node).map_err(refused)?;
    let values = values(context, &loaded, &folder)?;
    paths.notes.iter().for_each(|note| output::note(note));
    let start = Start {
        layout: &layout,
        variables: &variables_of(&loaded, &values, variables),
        command,
        forwards_size,
    };
    if let End::Status(status) = bubblewrap.run(&start).map_err(failed)? {
        return Ok(status);
    }
    Err(match bubblewrap.explain(&start).map_err(failed)? {
        Cause::NoCommand => no_command(command, false),
        Cause::NotExecutable => no_command(command, true),
        // SATISFIES program:an-error-names-its-next-step
        Cause::Unknown => AppError::Jail {
            message: "a path changed during the start, or the jail does not show the \
                interpreter of the command"
                .to_owned(),
            next: "run the command again, or show its interpreter with `jail.read_only`".to_owned(),
        },
        Cause::NoJail(why) => cannot_start(why),
    })
}

/// The error for a caller with no home folder.
/// SATISFIES jail:failed-start-runs-nothing
pub fn no_home() -> AppError {
    AppError::Jail {
        message: "the variable HOME names no folder".to_owned(),
        next: "set HOME to your home folder".to_owned(),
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

fn cannot_start(message: String) -> AppError {
    AppError::Jail {
        message,
        next: "make sure that the kernel allows user namespaces and seccomp filters for bwrap, and that the jail shows the current folder".to_owned(),
    }
}

fn refused(why: Refusal) -> AppError {
    match why {
        Refusal::ChangeableLink { path, link } => AppError::ChangeableLink { path, link },
        Refusal::Login { path, folder } => AppError::Login { path, folder },
        Refusal::Creatable(kind, path) => AppError::Creatable(kind, path),
        Refusal::Missing(path) => AppError::Jail {
            message: format!("the writable path {} does not exist", shown(&path)),
            next: "create it, or remove it from the list".to_owned(),
        },
    }
}

fn failed(why: Failure) -> AppError {
    match why {
        Failure::Link(path) => AppError::ChangeableLink {
            link: path.clone(),
            path,
        },
        Failure::Path(path, why) => cannot_start(format!("{} does not open: {why}", shown(&path))),
        Failure::System(why) => cannot_start(why.to_string()),
    }
}

fn shown(path: &Path) -> String {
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

/// The values for the project of a folder.
/// SATISFIES program:exit-codes-are-fixed
fn values(context: &Context<'_>, loaded: &Loaded, folder: &Path) -> Result<Values, AppError> {
    let project = Project::Folder(folder.to_owned());
    let scope = project.scope(context, &loaded.config, &loaded.used);
    let scope = scope.map_err(|_| AppError::Jail {
        message: "it needs `git`, and the host has none".to_owned(),
        next: "install git, and put it on the PATH".to_owned(),
    })?;
    Ok(loaded.values(&scope))
}

/// The variables of the command.
/// SATISFIES jail:variables-of-the-caller-pass
/// SATISFIES jail:configuration-sets-variables
/// SATISFIES jail:host-sockets-are-closed
fn variables_of(loaded: &Loaded, values: &Values, mut variables: Variables) -> Variables {
    let removed = loaded
        .config
        .jail
        .remove_env
        .iter()
        .map(VariableName::as_str);
    for name in removed.chain(socket::VARIABLES) {
        variables.remove(&OsString::from(name));
    }
    for entry in &values.variables {
        let name = entry.key.0.last();
        let value = entry.places.first().and_then(|place| place.value.as_str());
        if let (Some(name), Some(value)) = (name, value) {
            variables.insert(name.into(), value.into());
        }
    }
    variables.insert(JAIL.into(), "1".into());
    variables
}

/// Each path that the default layout, the configuration, and the listed agents
/// name.
struct Paths<'a> {
    context: &'a Context<'a>,
    entries: Vec<Entry>,
    /// What the user must know about these paths.
    notes: Vec<String>,
}

impl<'a> Paths<'a> {
    fn new(
        context: &'a Context<'a>,
        loaded: &Loaded,
        program: Option<PathBuf>,
    ) -> Result<Self, AppError> {
        let mut paths = Self {
            context,
            entries: Vec::new(),
            notes: Vec::new(),
        };
        paths.defaults(program);
        paths.configuration(loaded);
        paths.sockets();
        paths.lists(loaded)?;
        Ok(paths)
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
        self.parts(&git, &GIT, "credentials");
    }

    /// Shows only these parts of a folder that can hold a login file. A program of
    /// the host can create a file there during the session, so the folder is a
    /// private one.
    /// SATISFIES jail:layout-has-safe-defaults
    fn parts(&mut self, folder: &Path, shown: &[&str], login: &str) {
        // A refusal names the folder before its parts.
        self.add(folder, Role::Sealed);
        self.add(folder.join(login), Role::Login);
        let mut paths: Vec<PathBuf> = shown.iter().map(|name| folder.join(name)).collect();
        while let Some(path) = paths.pop() {
            if self.context.files.node(&path) == Node::Folder {
                let names = self.context.files.names(&path).unwrap_or_default();
                paths.extend(names.into_iter().map(|name| path.join(name)));
            }
            self.add(path, Role::Git);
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

    /// Closes the state folder of the program, and adds each list.
    /// SATISFIES tokens:secret-file-is-hidden-in-the-jail
    fn lists(&mut self, loaded: &Loaded) -> Result<(), AppError> {
        let state = "$XDG_STATE_HOME/agents-bunker";
        self.text(state, Role::Masked(vec!["saves".into()]))?;
        let jail = &loaded.config.jail;
        self.folders("jail.projects", &jail.projects, &Role::Projects)?;
        self.listed(&jail.read_only, &Role::ReadOnly)?;
        self.writable(&jail.writable)?;
        self.folders("jail.protected", &jail.protected, &Role::Protected)?;
        self.masked(&jail.masked)?;
        self.hidden(&jail.hidden)?;
        for agent in loaded.used.agents.values() {
            self.listed(&agent.read_only, &Role::ReadOnly)?;
            self.writable(&agent.writable)?;
            self.masked(&agent.masked)?;
        }
        Ok(())
    }

    /// Adds a path of a list. A variable that is not set adds nothing, and one that
    /// names no folder stops the start.
    /// SATISFIES jail:missing-path-is-handled-by-its-kind
    fn text(&mut self, text: &str, mut role: Role) -> Result<Option<PathBuf>, AppError> {
        let Some(path) = self.context.path(text) else {
            return Ok(None);
        };
        // The start of the path comes from a variable, except where the text
        // itself holds the `..`.
        let climbs = |path: &Path| path.components().any(|part| part == Component::ParentDir);
        if !path.is_absolute() || climbs(&path) && !climbs(Path::new(text)) {
            return Err(AppError::WrongVariable(text.to_owned()));
        }
        let name = text.split('/').next().filter(|name| name.starts_with('$'));
        if let Some(name) = name.filter(|_| role == Role::ReadOnly) {
            let is_set = set(self.context.variable, &name[1..]).is_some();
            let folder = self.context.path(name).unwrap_or_default();
            let node = behind_links(&folder, &|it| self.context.files.node(it));
            if is_set && node != Node::Folder {
                return Err(AppError::Jail {
                    message: format!("`{name}` names {}, which is no folder", shown(&folder)),
                    next: format!("create the folder, or change the variable `{name}`"),
                });
            }
            if folder == path {
                role = Role::OfVariable;
            }
        }
        self.add(path.clone(), role);
        Ok(Some(path))
    }

    fn listed<'t>(
        &mut self,
        list: impl IntoIterator<Item = &'t PathText>,
        role: &Role,
    ) -> Result<(), AppError> {
        for text in list {
            self.text(text.as_str(), role.clone())?;
        }
        Ok(())
    }

    /// Adds a list that names folders only. A missing one stops the start, except
    /// where the program can create it.
    /// SATISFIES jail:failed-start-runs-nothing
    /// SATISFIES jail:read-only-inside-writable
    fn folders(&mut self, key: &str, list: &[PathText], role: &Role) -> Result<(), AppError> {
        for text in list {
            let Some(path) = self.text(text.as_str(), role.clone())? else {
                continue;
            };
            let node = |path: &Path| behind_links(path, &|it| self.context.files.node(it));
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

    fn writable(&mut self, list: &[WritablePath]) -> Result<(), AppError> {
        let texts = list.iter().map(|path| match path {
            WritablePath::Folder(path) => path,
            WritablePath::File(file) => &file.path,
        });
        self.listed(texts, &Role::Writable)
    }

    fn masked(&mut self, list: &[MaskedPath]) -> Result<(), AppError> {
        for masked in list {
            let parts = masked.keep.iter().map(|part| PathBuf::from(part.as_str()));
            self.text(masked.path.as_str(), Role::Masked(parts.collect()))?;
        }
        Ok(())
    }

    /// SATISFIES jail:missing-path-is-handled-by-its-kind
    fn hidden(&mut self, list: &[PathText]) -> Result<(), AppError> {
        for text in list {
            let path = self.text(text.as_str(), Role::Hidden)?;
            if path.is_some_and(|path| {
                behind_links(&path, &|it| self.context.files.node(it)) == Node::Missing
            }) {
                self.notes.push(format!(
                    "`jail.hidden` names {}, which does not exist, so nothing is hidden there",
                    printable(text.as_str())
                ));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::os::unix::fs::symlink;

    use super::*;
    use crate::adapters::files::HostFiles;
    use crate::adapters::files::fake::FakeFiles;
    use crate::adapters::git::fake::FakeGit;
    use crate::adapters::git::{Git, NoGit, Repository};
    use crate::domain::layout::{Argument, Layout};

    /// What a start gave to `bwrap`.
    #[derive(Default)]
    struct Given {
        arguments: Vec<String>,
        variables: Variables,
        forwards_size: bool,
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
                });
            self.given.replace(Given {
                arguments: arguments.collect(),
                variables: start.variables.clone(),
                forwards_size: start.forwards_size,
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
        files.with("/h/Projects/file", "")
    }

    /// Starts a command for a caller with these variables, in the repository
    /// whose main checkout is `main`.
    fn start_in(files: &FakeFiles, main: &str, caller: &[(&str, &str)]) -> Result<Given, AppError> {
        let git = FakeGit(Some(Repository {
            main: main.into(),
            origin: None,
        }));
        let caller = caller.iter().chain(&[("HOME", "/h")]);
        let caller: Variables = caller
            .map(|&(name, value)| (name.into(), value.into()))
            .collect();
        let variable = |name: &str| caller.get(&OsString::from(name)).cloned();
        let context = Context::new(files, &git, &variable)?;
        let bubblewrap = FakeBubblewrap::new(End::Status(0), Cause::NoCommand);
        let command = ["true".into()];
        start(&context, &bubblewrap, None, caller.clone(), &command)?;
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
        let saves = "/h/.local/state/agents-bunker/saves";
        assert!(holds(&given, &["--bind-fd", &format!("fd:{saves}"), saves]));
        for text in ["credentials", "token", ".ssh", "other"] {
            let is_named = given.arguments.iter().any(|it| it.contains(text));
            assert!(!is_named, "{text}: {:?}", given.arguments);
        }
    }

    /// The layout for a session in the folder `start` of a real home folder.
    fn on_the_host(home: &Path, start: &Path) -> Result<Layout, Refusal> {
        let variable = |name: &str| (name == "HOME").then(|| home.into());
        let context = Context::new(&HostFiles, &FakeGit(None), &variable).expect("a context");
        let loaded = load(&context).expect("a valid configuration");
        let paths = Paths::new(&context, &loaded, None).expect("the paths");
        let node = |path: &Path| context.files.node(path);
        layout(&paths.entries, start, false, &node)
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
            ("read_only", "~/.config", LOGIN, true),
            ("writable", "~/.config", LOGIN, true),
            ("read_only", "~/.config/git/credentials", LOGIN, true),
            ("read_only", "~/.config", ".config/git/config", false),
            // The folder stays a private one.
            ("read_only", "~/.config/git", LOGIN, false),
            ("read_only", "~/.config/other", LOGIN, false),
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
        let config = "version = 1\n[jail]\nhidden = [\"~/Projects/foo/login\"]\n";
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
            assert!(layout.create.iter().all(|path| !path.ends_with("git")));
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
                    let is_git = |path: &PathBuf| path.ends_with("git") || path.ends_with("none");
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
                    "" => format!("writable = [{real:?}]"),
                    path => format!("writable = [{:?}]", home.join(path)),
                });
                let text = format!("version = 1\n[jail]\n{}\n", list.unwrap_or_default());
                std::fs::write(ab.join("config.toml"), text).expect("a file");
                std::fs::create_dir_all(real.join(".local/state/agents-bunker/saves"))
                    .expect("a folder");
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
                    assert!(create.is_empty(), "{writable:?} {is_linked}: {create:?}");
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
            ("read_only", FILE, true),
            ("writable", FILE, true),
            ("writable", "other", false),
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
        let config = "version = 1\n[jail]\nread_only = [\"~/.config/git/included\"]\n";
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
        let open = "version = 1\n[jail]\nwritable = [\"~/\"]\nenv = { A = \"b\" }\n";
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
        let config = "agents = [\"demo\"]\n[jail]\nread_only = [\"~/ro\", \"$UNSET/a\"]\n\
            writable = [\"~/rw\", { path = \"~/log\", kind = \"file\" }]\nhidden = [\"~/rw/key\"]\n";
        let agent = "version = 1\ndescription = \"A demo\"\ncommand = \"demo\"\n\
            read_only = [\"~/demo/set\"]\nwritable = [\"~/state\"]\nskills = \"~/skills\"\n\
            masked = [{ path = \"~/demo\", keep = [\"old\"] }]\n";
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
            assert!(holds(&given, &["--ro-bind", "/dev/null", path]), "{path}");
        }
        // The field `skills` opens no path.
        for name in ["login", "skills"] {
            assert!(!given.arguments.iter().any(|it| it.contains(name)));
        }
    }

    /// VERIFIES jail:variables-can-name-folders
    #[test]
    fn a_variable_holds_an_absolute_path() {
        let files = user("[jail]\nread_only = [\"$TOOL_DIR/a\"]\n").with("/srv/b", "");
        for (value, passes) in [
            ("/srv", true),
            ("", true),
            ("docs", false),
            ("/srv/../private", false),
        ] {
            let result = start_in(&files, FOO, &[("TOOL_DIR", value)]);
            assert_eq!(result.is_ok(), passes, "{value}");
            let default = user("[jail]\nread_only = [\"$XDG_CACHE_HOME/a\"]\n").with("/srv/b", "");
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
            let files = user(&format!("[jail]\nread_only = [{text:?}]\n"));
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
        let files = user("[jail]\nread_only = [\"$XDG_CACHE_HOME\", \"$XDG_DATA_HOME/a\"]\n");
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
        let files = user("[jail]\nhidden = [\"~/there\", \"~/none\"]\n").with("/h/there", "");
        let git = FakeGit::default();
        let variable = |name: &str| (name == "HOME").then(|| "/h".into());
        let context = Context::new(&files, &git, &variable).expect("a context");
        let loaded = load(&context).expect("a valid configuration");
        let paths = Paths::new(&context, &loaded, None).expect("the paths");
        assert_eq!(
            paths.notes,
            ["`jail.hidden` names ~/none, which does not exist, so nothing is hidden there"]
        );
        let refused = start_in(&user("[jail]\nwritable = [\"~/none\"]\n"), FOO, &[]);
        let refused = refused.err().expect("an error");
        assert_eq!(refused.exit().code(), 70);
        assert!(refused.to_string().contains("/h/none"), "{refused}");
    }

    /// VERIFIES jail:run-returns-the-status-of-the-command
    /// VERIFIES jail:failed-start-runs-nothing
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
            (End::NotStarted, Cause::NoJail("no".to_owned()), 70),
        ] {
            let bubblewrap = FakeBubblewrap::new(end, cause);
            let result = start(&context, &bubblewrap, None, Variables::new(), &["a".into()]);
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
        let result = start(&context, &bubblewrap, None, Variables::new(), &["a".into()]);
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
            (Some("/h/Projects/file"), false),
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
            let result = start(&context, &bubblewrap, None, Variables::new(), &["a".into()]);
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
            ("projects", "~/Projects/file", false),
            ("protected", "~/Projects", true),
            // The program creates it.
            ("protected", "~/none", true),
            ("protected", "~/Projects/file", false),
            ("protected", "~/Projects/file/deep", false),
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
            (Some("bubblewrap 0.10.0\n"), true),
            (Some("bubblewrap 0.13.1"), true),
            (Some("bubblewrap 1.0.0"), true),
            (Some("bubblewrap 0.9.0"), false),
            (Some("bubblewrap 0.8.0"), false),
            (Some("something"), false),
            (None, false),
        ] {
            let why = works(version).err().map(|why| why.to_string());
            assert_eq!(why.is_none(), is_new, "{version:?}");
            assert!(why.is_none_or(|why| why.contains("`bwrap` 0.10.0 or later")));
        }
    }
}
