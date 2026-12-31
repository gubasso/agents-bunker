//! The paths of a session: the default layout, and those of the configuration.

mod hiding;
mod refusals;
mod write_set;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use super::agents::Agents;
use super::{STATE, end_of, hidden_folders, joined, open_places, shown};
use crate::catalog::entries::Kind;
use crate::config::types::SecretSource;
use crate::context::Context;
use crate::domain::key::printable;
use crate::domain::layout::{Entry, Node, Role, behind_links, link_below};
use crate::domain::socket;
use crate::domain::text::PathText;
use crate::error::AppError;
use crate::services::folders::{DATA, Folders, covers, host_logins, put_line};
use crate::services::lists::{Lists, Named, Places, place, projects_of};
use crate::services::load::Loaded;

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

/// The stored dumps of programs. One can hold the secrets of its program, so no line
/// opens them.
const DUMPS: [&str; 3] = ["/var/lib/systemd/coredump", "/var/crash", "/var/spool/abrt"];

/// The stored journal. It can hold the variables of a program that crashed.
const JOURNAL: &str = "/var/log/journal";

/// The parts of the git folder that a session reads.
const GIT: [&str; 5] = ["config", "ignore", "attributes", "hooks", "allowed_signers"];

/// Each path that the default layout, the configuration, and the agents name.
pub(super) struct Paths<'a> {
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
    pub(super) notes: Vec<String>,
    /// Each line of the lists.
    pub(super) lists: Places,
    /// The folders of `jail.projects`.
    projects: Vec<PathBuf>,
    /// The configuration sets `jail.projects`.
    has_projects: bool,
    /// Each file and folder of a main checkout that the session only reads.
    guarded: Vec<String>,
}

impl<'a> Paths<'a> {
    pub(super) fn new(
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
            let files = agent.files();
            let files = files.flat_map(|(_, file)| file.session_files.iter().rev());
            clients.extend(files.map(|client| (own, client, Vec::new())));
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
        clients.extend(of_tools.map(|client| (context, client, Vec::new())));
        // SATISFIES services:session-gets-only-enabled-services
        for (_, file, placeholders) in loaded.clients() {
            let files = file.session.files.iter();
            clients.extend(files.map(|client| (context, client, placeholders.clone())));
        }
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

    pub(super) fn add(&mut self, path: impl Into<PathBuf>, role: Role) {
        let path = path.into();
        self.entries.push(Entry { path, role });
    }

    /// SATISFIES jail:layout-has-safe-defaults
    /// SATISFIES tokens:secret-file-is-hidden-in-the-jail
    fn defaults(&mut self, program: Option<PathBuf>) {
        for path in SYSTEM {
            self.add(path, Role::ReadOnly);
        }
        // The real place, so that no link on the way stops a start.
        for path in DUMPS {
            self.add(end_of(self.context, path.as_ref()), Role::Hidden);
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
        // The journal is closed before the first line of `jail.show`, so a line opens it.
        // SATISFIES jail:layout-has-safe-defaults
        let journal = end_of(self.context, JOURNAL.as_ref());
        let closed = vec![(0, journal.clone())];
        self.lines(&[(None, &jail.show, &jail.write)], closed)?;
        if let Some(role @ Role::Masked { .. }) = self.lists.decide(&journal).role {
            self.add(journal, role);
        }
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
    use std::os::unix::fs::symlink;

    use proptest::prelude::*;

    use super::*;
    use crate::adapters::files::fake::FakeFiles;
    use crate::adapters::files::{Files as _, HostFiles};
    use crate::adapters::git::fake::FakeGit;
    use crate::domain::layout::{Argument, Layout, Refusal};
    use crate::domain::lines::Line;
    use crate::services::folders::login_file;
    use crate::services::load::load;
    use crate::services::session::fake::{
        CLIENTS, FOLDER, FOO, Home, LOGIN, TOOL, given, holds, laid_out, mount, names, on_the_host,
        session, start_command, start_in, user, with_agent,
    };
    use crate::services::session::load_with_agent;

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

    /// The paths that a random configuration closes in the folder `~/Projects/g`.
    const CLOSED: [&str; 7] = [
        "x/s",
        "x/s/p",
        "x/a.key",
        "x/d/deep/a.key",
        "x/.git/private",
        "x/.git/info",
        "x/.git/hooks/file",
    ];

    /// How a configuration names a path to close it.
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum By {
        ShowPath,
        ShowName,
        WritePath,
        WriteName,
        Protected,
        Projects,
    }

    /// Tells whether one of these closers names a path in this way.
    fn is_closed_by(list: &[(&str, By)], path: &Path, by: &[By]) -> bool {
        let is_named = |place: &str| path.file_name() == Path::new(place).file_name();
        list.iter().any(|(place, it)| {
            let is_here = match it {
                By::ShowName | By::WriteName => is_named(place),
                _ => path == Path::new(place),
            };
            is_here && by.contains(it)
        })
    }

    /// Tells whether a path must stay in its place. Only a name in `show` lets it move, and
    /// a folder of the projects is open where nothing hides it.
    fn must_stay(list: &[(&str, By)], path: &Path) -> bool {
        let hides = |it: &Path| is_closed_by(list, it, &[By::ShowPath, By::ShowName]);
        let stays = [By::ShowPath, By::WritePath, By::WriteName, By::Protected];
        is_closed_by(list, path, &stays)
            || is_closed_by(list, path, &[By::Projects]) && path.ancestors().any(hides)
    }

    proptest! {
        /// VERIFIES jail:read-only-inside-writable
        /// VERIFIES write-set:git-hooks-stay-protected
        #[test]
        fn a_folder_moves_only_where_each_closed_path_in_it_can(
            list in prop::collection::vec((
                prop::sample::select(CLOSED.to_vec()),
                prop::sample::select(vec![
                    By::ShowPath, By::ShowName, By::WritePath, By::WriteName, By::Protected, By::Projects,
                ]),
            ), 0..5),
        ) {
            let top = "/h/Projects/g";
            // Each of these two takes only a folder.
            let is_file = |place: &str| ["a.key", "file"].iter().any(|it| place.ends_with(it));
            let list: Vec<_> =
                list.into_iter().filter(|(place, by)| ![By::Protected, By::Projects].contains(by) || !is_file(place)).collect();
            let lines = |path: By, name: By| {
                let named = list.iter().filter_map(|(place, by)| match by {
                    it if *it == path => Some(format!("!{top}/{place}")),
                    it if *it == name => Some(format!("!{}", place.rsplit('/').next()?)),
                    _ => None,
                });
                named.collect::<Vec<_>>()
            };
            let folders = |by: By| {
                let named = list.iter().filter(|(_, it)| *it == by);
                named.map(|(place, _)| format!("{top}/{place}")).collect::<Vec<_>>()
            };
            let (show, mut write) =
                (lines(By::ShowPath, By::ShowName), lines(By::WritePath, By::WriteName));
            write.insert(0, format!("{top}/"));
            let mut projects = folders(By::Projects);
            projects.insert(0, "/h/Projects".to_owned());
            let protected = folders(By::Protected);
            let config = format!(
                "[jail]\nshow = {show:?}\nwrite = {write:?}\nprojects = {projects:?}\nprotected = {protected:?}\n"
            );
            let files = CLOSED.iter().fold(user(&config), |files, place| {
                let end = if is_file(place) { "" } else { "/f" };
                files.with(&format!("{top}/{place}{end}"), "")
            });
            let given = start_in(&files.with(&format!("{top}/x/.git/config"), ""), FOO, &[]);
            let given = given.map_err(|why| TestCaseError::fail(format!("{config}{why}")))?;
            for folder in ["x", "x/s", "x/d", "x/d/deep"].map(Path::new) {
                let any = [
                    By::ShowPath, By::ShowName, By::WritePath, By::WriteName, By::Protected, By::Projects,
                ];
                if folder.ancestors().any(|it| is_closed_by(&list, it, &any)) {
                    continue;
                }
                let mut inside = CLOSED.iter().map(Path::new).filter(|it| it.starts_with(folder));
                let stays = inside.any(|it| must_stay(&list, it));
                let place = format!("{top}/{}", folder.display());
                let is_held = holds(&given, &["--bind-fd", &format!("fd:{place}"), &place]);
                prop_assert_eq!(is_held, stays, "{}: {}{:?}", place, config, given.arguments);
            }
        }
    }

    /// VERIFIES program:state-folder-is-closed
    #[test]
    fn no_line_lets_a_session_move_a_folder_of_the_program() {
        let config = "[jail]\nshow = ['!agents-bunker']\nwrite = ['~/.local']\n";
        // This file takes the place of the only one that hides a folder beside them.
        let files = with_agent(user(config), "opencode", "command = 'opencode'\n")
            .with("/h/.local/state/agents-bunker/token", "")
            .with("/h/.local/share/agents-bunker/clients/file", "");
        let given = start_in(&files, FOO, &[]).expect("a start");
        for folder in ["/h/.local/state", "/h/.local/share"] {
            let bind = ["--bind-fd", &format!("fd:{folder}"), folder];
            assert!(holds(&given, &bind), "{folder}: {:?}", given.arguments);
            let own = format!("{folder}/agents-bunker");
            assert_eq!(mount(&given, &own), Some("--tmpfs"));
        }
    }

    /// VERIFIES jail:read-only-inside-writable
    /// VERIFIES write-set:git-hooks-stay-protected
    #[test]
    fn a_closed_path_keeps_each_folder_above_it() {
        const BAR: &str = "/h/Projects/group/bar";
        const SUB: &str = "/h/work/sub";
        for (show, write, more, folder, is_kept) in [
            // The protection of the program alone lets the repository move.
            ("", "", "", BAR, false),
            ("'!private'", "", "", BAR, false),
            ("'!~/Projects/group/bar/.git/private'", "", "", BAR, true),
            ("", "'!~/Projects/group/bar/.git/info'", "", BAR, true),
            (
                "",
                "",
                "protected = ['~/Projects/group/bar/.git/info']",
                BAR,
                true,
            ),
            // A folder that a line hides holds a path that must stay.
            ("'!secrets'", "", "", SUB, false),
            (
                "'!secrets'",
                "",
                "protected = ['~/work/sub/secrets/p']",
                SUB,
                true,
            ),
            (
                "'!secrets'",
                "",
                "projects = ['~/Projects', '~/work/sub/secrets/p']",
                SUB,
                true,
            ),
            (
                "'!p'",
                "",
                "protected = ['~/work/sub/secrets/p']",
                SUB,
                true,
            ),
            // The same folder, for both reasons.
            (
                "'!secrets'",
                "",
                "protected = ['~/work/sub/secrets']",
                SUB,
                true,
            ),
            // Each line of `write` that closes the file, or one beside it, keeps the folder.
            ("'!*.key'", "", "", SUB, false),
            ("'!*.key'", "'!*.key'", "", SUB, true),
            ("'!*.key'", "'!hooks'", "", SUB, true),
            ("'!*.key'", "'!~/work/sub/a.key'", "", SUB, true),
            ("'!~/work/sub/a.key'", "'!*.key'", "", SUB, true),
            ("", "'!*.key'", "", SUB, true),
            // Each line of one list counts, and not only the last one.
            ("'!*.key', '!~/work/sub/a.key'", "", "", SUB, true),
            ("'!~/work/sub/a.key', '!*.key'", "", "", SUB, true),
            ("'!*.key', '!a.*'", "", "", SUB, false),
            // A guarded folder holds one too.
            ("", "", "protected_project_files = ['info']", BAR, false),
            (
                "'!~/Projects/group/bar/info/s'",
                "",
                "protected_project_files = ['info']",
                BAR,
                true,
            ),
            ("'!~/Projects/group/bar/.git/hooks/file'", "", "", BAR, true),
        ] {
            let config = format!(
                "[jail]\nshow = [{show}]\nwrite = ['~/Projects/group/', '~/work/', {write}]\n{more}\n"
            );
            let files = ["private", "config", "info/file", "hooks/file"]
                .iter()
                .fold(user(&config), |files, name| {
                    files.with(&format!("{BAR}/.git/{name}"), "")
                })
                .with(&format!("{SUB}/secrets/p/file"), "")
                .with(&format!("{SUB}/a.key"), "")
                .with(&format!("{SUB}/hooks/file"), "")
                .with(&format!("{BAR}/info/s"), "");
            let given = start_in(&files, FOO, &[]).expect("a start");
            let is_mounted = holds(&given, &["--bind-fd", &format!("fd:{folder}"), folder]);
            assert_eq!(is_mounted, is_kept, "{config}: {:?}", given.arguments);
        }
    }

    /// VERIFIES jail:read-only-inside-writable
    #[test]
    fn a_missing_protected_folder_that_a_line_hides_is_created() {
        let mut wrong = Vec::new();
        let sub = "/h/Projects/sub";
        for name in ["new", "plain/new", "a/b/new", ".git/new"] {
            for line in ["", "/"].map(|end| format!("!~/Projects/sub/{name}{end}")) {
                let config = format!(
                    "[jail]\nshow = ['{line}']\nwrite = ['~/Projects/']\n\
                     protected = ['~/Projects/sub/{name}']\n"
                );
                let files = user(&config).with(&format!("{sub}/.git/config"), "");
                let files = files.with(&format!("{sub}/plain/file"), "");
                let given = start_in(&files, FOO, &[]).expect("a start");
                let place = format!("{sub}/{name}");
                let is_created = given.create.contains(&PathBuf::from(&place));
                let is_hidden = holds(&given, &["--tmpfs", &place]);
                let is_held = holds(&given, &["--bind-fd", &format!("fd:{sub}"), sub]);
                if !(is_created && is_hidden && is_held) {
                    wrong.push(format!("{line}: {is_created} {is_hidden} {is_held}"));
                }
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }

    /// VERIFIES jail:missing-path-is-handled-by-its-kind
    /// VERIFIES jail:read-only-inside-writable
    #[test]
    fn a_missing_path_of_a_line_keeps_no_folder() {
        let mut wrong = Vec::new();
        // The lines of `show`, `write`, and `protected`, and whether `sub` stays.
        for (show, write, protected, is_kept) in [
            ("'!~/Projects/sub/.git/new'", "", "", false),
            ("", "'!~/Projects/sub/.git/new'", "", false),
            ("'!secrets', '!~/Projects/sub/secrets/new'", "", "", false),
            ("'!secrets'", "'!~/Projects/sub/secrets/new'", "", false),
            ("'!~/Projects/sub/plain/new'", "", "", false),
            // The same path of a file that is there.
            ("'!~/Projects/sub/.git/there'", "", "", true),
            // The program creates a protected folder, so it counts before it is there.
            ("", "", "'~/Projects/sub/.git/new'", true),
            ("'!secrets'", "", "'~/Projects/sub/secrets/new'", true),
            (
                "'!~/Projects/sub/.git/new'",
                "",
                "'~/Projects/sub/.git/new'",
                true,
            ),
        ] {
            let config = format!(
                "[jail]\nshow = [{show}]\nwrite = ['~/Projects/', {write}]\nprotected = [{protected}]\n"
            );
            let sub = "/h/Projects/sub";
            let files = [".git/config", ".git/there", "secrets/file", "plain/file"];
            let files = files.iter().fold(user(&config), |files, name| {
                files.with(&format!("{sub}/{name}"), "")
            });
            let given = start_in(&files, FOO, &[]).expect("a start");
            let is_held = holds(&given, &["--bind-fd", &format!("fd:{sub}"), sub]);
            if is_held != is_kept {
                wrong.push(config);
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
        // A folder of the program that is missing at the start counts too.
        let config = "[jail]\nshow = ['!own']\nwrite = ['~/work/']\n";
        let sub = "/h/work/sub";
        for name in ["XDG_STATE_HOME", "XDG_DATA_HOME"] {
            let files = user(config).with(&format!("{sub}/own/file"), "");
            let given = start_in(&files, FOO, &[(name, &format!("{sub}/own"))]).expect("a start");
            let is_held = holds(&given, &["--bind-fd", &format!("fd:{sub}"), sub]);
            assert!(is_held, "{name}: {:?}", given.arguments);
        }
    }

    /// VERIFIES jail:read-only-inside-writable
    /// VERIFIES agents:agent-file-extends-another
    #[test]
    fn a_hidden_file_stays_closed_where_another_file_opens_its_name() {
        // The file that hides the folder, and the one that opens a place in a folder with
        // the same name. The configuration can open one too.
        for (of_agent, of_user) in [
            ("'~/work/open/secrets/x'", ""),
            ("", "'~/work/open/secrets/x'"),
        ] {
            let base = "command = 'base'\nshow = ['!secrets']\nwrite = ['~/work/']\n";
            let mine = format!("extends = 'base'\ncommand = 'mine'\nwrite = [{of_agent}]\n");
            let config = format!("[jail]\nwrite = [{of_user}]\n");
            let start = |places: &[&str]| {
                let files = with_agent(with_agent(user(&config), "base", base), "mine", &mine);
                let files = places.iter().fold(files, |files, it| {
                    files.with(&format!("/h/work/{it}/secrets/x"), "")
                });
                start_command(&files, FOO, &[], None, &["mine"]).expect("a start")
            };
            let given = start(&["sub", "open"]);
            let sub = "/h/work/sub";
            assert_eq!(mount(&given, &format!("{sub}/secrets/x")), Some("--tmpfs"));
            let stays = [sub, "/h/work/open"]
                .iter()
                .any(|it| holds(&given, &["--bind-fd", &format!("fd:{it}"), it]));
            // A session put the folder `sub` in the place of `open`.
            let given = start(&["open"]);
            let found = mount(&given, "/h/work/open/secrets/x");
            assert!(
                stays || found == Some("--tmpfs"),
                "{of_agent} {of_user}: {found:?}"
            );
        }
    }

    /// VERIFIES jail:user-extends-the-layout
    #[test]
    fn a_name_closes_a_file_at_its_new_place() {
        let config = "[jail]\nshow = ['!*.key']\nwrite = ['~/work/']\n";
        for folder in ["sub", "moved"] {
            let place = format!("/h/work/{folder}");
            let file = format!("{place}/a.key");
            let given = given(&user(config).with(&file, ""), &[]);
            assert!(!holds(
                &given,
                &["--bind-fd", &format!("fd:{place}"), &place]
            ));
            // The empty file of the program, for reading only.
            assert!(
                holds(&given, &["--ro-bind", "empty", &file]),
                "{:?}",
                given.arguments
            );
        }
    }

    /// VERIFIES jail:read-only-inside-writable
    #[test]
    fn a_repository_stays_where_the_line_of_a_tool_acts() {
        const BAR: &str = "/h/Projects/group/bar";
        for (show, file, is_kept) in [
            ("", ".git/a.key", false),
            ("'!*.key'", ".git/a.key", true),
            ("'!*.key'", "a.key", true),
        ] {
            let config = "tools = ['mine']\n[jail]\nwrite = ['~/Projects/group/']\n";
            let tool = format!(
                "version = 1\ndescription = 'made up'\nkind = 'tool'\n\
                 show = [{show}]\nwrite = ['~/Projects/group/bar/']\n"
            );
            let files = user(config)
                .with(&format!("{FOLDER}/tools/mine.toml"), tool)
                .with(&format!("{BAR}/.git/config"), "")
                .with(&format!("{BAR}/{file}"), "");
            let given = start_in(&files, FOO, &[]).expect("a start");
            let is_mounted = holds(&given, &["--bind-fd", &format!("fd:{BAR}"), BAR]);
            assert_eq!(is_mounted, is_kept, "{show} {file}: {:?}", given.arguments);
        }
    }

    /// VERIFIES config:configuration-is-read-only-in-the-jail
    /// VERIFIES program:state-folder-is-closed
    #[test]
    fn a_folder_of_the_program_keeps_each_folder_above_it() {
        let config = "version = 1\n[jail]\nshow = ['!own']\nwrite = ['~/work/']\n";
        for (name, is_kept) in [
            ("XDG_CONFIG_HOME", true),
            ("XDG_STATE_HOME", true),
            ("XDG_DATA_HOME", true),
            ("OTHER", false),
        ] {
            // No file of an agent adds a folder beside those of the program.
            let files =
                ["/h/.config", "/h/work/sub/own"]
                    .into_iter()
                    .fold(user(""), |files, folder| {
                        let folder = format!("{folder}/agents-bunker");
                        let agent = "version = 1\ndescription = 'made up'\ncommand = 'a'\n";
                        ["claude", "opencode"].iter().fold(
                            files.with(&format!("{folder}/config.toml"), config),
                            |files, it| files.with(&format!("{folder}/agents/{it}.toml"), agent),
                        )
                    });
            let given = start_in(&files, FOO, &[(name, "/h/work/sub/own")]).expect("a start");
            let is_mounted = holds(&given, &["--bind-fd", "fd:/h/work/sub", "/h/work/sub"]);
            assert_eq!(is_mounted, is_kept, "{name}: {:?}", given.arguments);
        }
    }

    /// VERIFIES jail:user-extends-the-layout
    #[test]
    fn a_later_closed_path_opens_no_earlier_one() {
        for later in ["z", "y/deep/z"] {
            let config = format!(
                "[jail]\nshow = ['!*.key']\nwrite = ['~/w/']\nprotected = ['~/w/x/{later}']\n"
            );
            let later = format!("/h/w/x/{later}/file");
            let files = user(&config).with("/h/w/x/a.key", "").with(&later, "");
            let given = start_in(&files, FOO, &[]).expect("a start");
            for (path, option) in [
                ("/h/w/x/a.key", "--ro-bind"),
                (&*later, "--ro-bind-fd"),
                ("/h/w/x/file", "--bind-fd"),
            ] {
                assert_eq!(
                    mount(&given, path),
                    Some(option),
                    "{path}: {:?}",
                    given.arguments
                );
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

    /// VERIFIES jail:layout-has-safe-defaults
    #[test]
    fn no_line_opens_a_stored_dump() {
        for show in ["", "/var/", "/var/crash/", "/data/", "/data/dumps/"] {
            let files = user(&format!("[jail]\nshow = [{show:?}]\n").replace("\"\"", ""));
            let files = files.with("/var/lib/systemd/coredump/a", "");
            let files = files.with("/data/dumps/a", "");
            let files = files.with_link("/var/crash", "/data/dumps");
            let given = given(&files, &[]);
            assert!(holds(&given, &["--tmpfs", "/var/lib/systemd/coredump"]));
            // The place behind a link is closed where the session sees its folder.
            let is_closed = holds(&given, &["--tmpfs", "/data/dumps"]);
            assert_eq!(is_closed, show == "/data/", "{show}");
            for open in ["/data/dumps", "/var/crash"] {
                assert!(!holds(&given, &[&format!("fd:{open}")]), "{show}");
            }
            // The host has no such folder.
            assert!(!given.arguments.iter().any(|it| it.contains("abrt")));
        }
    }

    /// VERIFIES jail:layout-has-safe-defaults
    #[test]
    fn only_a_line_of_the_configuration_shows_the_journal() {
        const JOURNAL: &str = "/var/log/journal";
        for (list, is_link, opens) in [
            ("show = []", false, false),
            ("show = [\"/var/log/journal/\"]", false, true),
            ("show = [\"/var/\"]", false, true),
            ("show = [\"/var/log/*\"]", false, true),
            ("show = [\"/var/\", \"!/var/log/journal/\"]", false, false),
            ("write = [\"/var/log/journal/\"]", false, false),
            ("write = [\"/var/log/\"]", false, false),
            // Only the line of the real folder opens it.
            ("show = []", true, false),
            ("show = [\"/var/log/journal/\"]", true, false),
            ("show = [\"/var/big/journal/\"]", true, true),
            ("show = [\"/var/\"]", true, true),
        ] {
            let place = if is_link { "/var/big/journal" } else { JOURNAL };
            let mut files = user(&format!("[jail]\n{list}\n"));
            files = files.with(&format!("{place}/a"), "");
            if is_link {
                files = files.with_link(JOURNAL, place);
            }
            let given = given(&files, &[]);
            let last = mount(&given, place);
            assert_eq!(last != Some("--tmpfs"), opens, "{list} {is_link}");
        }
        // No catalog file opens it, and a host with no journal gets no message.
        let show = "show = [\"/var/log/journal/\"]\n";
        let tool = format!("version = 1\ndescription = \"made up\"\nkind = \"tool\"\n{show}");
        let files = user("tools = [\"demo\"]\nagents = [\"one\"]\n");
        let files = files.with(&format!("{FOLDER}/tools/demo.toml"), tool);
        let files = with_agent(files, "one", &format!("command = \"one\"\n{show}"));
        let given = given(&files.with(&format!("{JOURNAL}/a"), ""), &[]);
        assert_eq!(mount(&given, JOURNAL), Some("--tmpfs"));
        let home = Path::new("/h");
        let (layout, notes) = laid_out(&user(""), &FakeGit(None), home, FOO.as_ref());
        let layout = layout.expect("a layout");
        assert!(!layout.arguments.contains(&Argument::Text(JOURNAL.into())));
        assert_eq!(notes, Vec::<String>::new());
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
}
