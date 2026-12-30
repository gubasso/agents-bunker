//! A made-up `bwrap` and a made-up host for the unit tests of a session.

use std::cell::RefCell;
use std::ffi::OsString;
use std::io;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};

use super::agents::Agents;
use super::paths::Paths;
use super::start;
use crate::adapters::bubblewrap::{Bubblewrap, Cause, End, Failure, Start, Variables};
use crate::adapters::files::fake::FakeFiles;
use crate::adapters::files::{Files, HostFiles};
use crate::adapters::git::fake::FakeGit;
use crate::adapters::git::{Git, Repository};
use crate::context::Context;
use crate::domain::layout::{Argument, Layout, Node, Refusal, layout};
use crate::error::AppError;
use crate::services::folders::Folders;
use crate::services::load::load;

/// What a start gave to `bwrap`.
#[derive(Default)]
pub(super) struct Given {
    pub(super) create: Vec<PathBuf>,
    pub(super) arguments: Vec<String>,
    pub(super) variables: Variables,
    pub(super) command: Vec<OsString>,
    pub(super) token: Option<(String, OsString)>,
    pub(super) forwards_size: bool,
    pub(super) opens_signals: bool,
}

/// A `bwrap` that starts nothing.
pub(super) struct FakeBubblewrap {
    end: End,
    cause: Cause,
    pub(super) given: RefCell<Given>,
}

impl FakeBubblewrap {
    pub(super) fn new(end: End, cause: Cause) -> Self {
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

pub(super) const FOLDER: &str = "/h/.config/agents-bunker";

pub(super) const FOO: &str = "/h/Projects/foo";

pub(super) fn user(config: &str) -> FakeFiles {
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
pub(super) fn start_in(
    files: &dyn Files,
    main: &str,
    caller: &[(&str, &str)],
) -> Result<Given, AppError> {
    start_command(files, main, caller, None, &["true"])
}

/// Starts this command, with the agent file that `profile` names.
pub(super) fn start_command(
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

pub(super) fn given(files: &FakeFiles, caller: &[(&str, &str)]) -> Given {
    start_in(files, FOO, caller).expect("a start")
}

/// Tells whether the arguments hold these ones in a row.
pub(super) fn holds(given: &Given, texts: &[&str]) -> bool {
    given.arguments.windows(texts.len()).any(|it| it == texts)
}

/// Adds an agent file of the user.
pub(super) fn with_agent(files: FakeFiles, name: &str, text: &str) -> FakeFiles {
    let text = format!("version = 1\ndescription = \"made up\"\n{text}");
    files.with(&format!("{FOLDER}/agents/{name}.toml"), text)
}

pub(super) const TOOL: &str = "command = \"tool\"\nshow = [\"$TOOL_HOME/closed\"]\n\
    session.folders = { TOOL_HOME = \"own\" }\n";

/// A made-up home folder on the host, with these agent files of the user.
pub(super) struct Home(tempfile::TempDir);

impl Home {
    pub(super) fn new(config: &str, agents: &[(&str, &str)]) -> Self {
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

    pub(super) fn path(&self, inside: &str) -> PathBuf {
        let root = self.0.path().canonicalize().expect("a real folder");
        root.join(inside)
    }

    pub(super) fn text(&self, inside: &str) -> String {
        self.path(inside).to_str().expect("a text").to_owned()
    }

    pub(super) fn write(&self, inside: &str, text: &str) {
        let path = self.path(inside);
        std::fs::create_dir_all(path.parent().expect("a folder")).expect("a folder");
        std::fs::write(path, text).expect("a file");
    }

    pub(super) fn start(&self, caller: &[(&str, &str)], command: &str) -> Result<Given, AppError> {
        let home = self.text("");
        let mut all = vec![("HOME", home.trim_end_matches('/'))];
        all.extend(caller);
        let files = From(&HostFiles, self.path("Projects/foo"));
        start_command(&files, FOO, &all, None, &[command])
    }
}

pub(super) const CLIENTS: &str = ".local/share/agents-bunker/clients";

/// The last mount at a path or above it.
pub(super) fn mount<'g>(given: &'g Given, path: &str) -> Option<&'g str> {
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

/// The layout for a session in the folder `start` of a real home folder.
pub(super) fn on_the_host(home: &Path, start: &Path) -> Result<Layout, Refusal> {
    laid_out(&HostFiles, &FakeGit(None), home, start).0
}

/// The layout for a session in the folder `start`, and what the user must know.
pub(super) fn laid_out(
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

/// A real home folder with these files, and a session in `Projects/foo`.
pub(super) fn session(files: &[(&str, &str)], links: &[(&str, &str)]) -> Result<Layout, Refusal> {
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
pub(super) fn names(layout: &Layout, path: &str) -> bool {
    layout.arguments.contains(&Argument::Text(path.into()))
}

pub(super) const LOGIN: &str = ".config/git/credentials";
