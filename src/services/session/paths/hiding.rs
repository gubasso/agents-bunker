//! The files that a session does not see, and the ones that the program puts there.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use super::Paths;
use crate::catalog::check::Agent;
use crate::catalog::types::ClientFile;
use crate::context::Context;
use crate::domain::key::printable;
use crate::domain::layout::{Node, Role, link_below, places, real};
use crate::domain::level::{Placeholders, fill};
use crate::domain::lines::List;
use crate::error::AppError;
use crate::services::folders::covers;
use crate::services::lists::{Named, place};
use crate::services::load::Loaded;
use crate::services::session::agents::Agents;
use crate::services::session::{end_of, shown};

/// The other way out for a login file whose agent file names a variable for a token.
const TOKEN: &str = ", or use a login token and delete the login file";

impl<'a> Paths<'a> {
    /// Keeps a file of the host out of the session. A private folder with only the
    /// visible entries stands in the place of the folder, because a mask over the
    /// one file ends when the host replaces the file. The git folder is always
    /// such a folder. Each other one is, where the session reads it.
    /// SATISFIES jail:layout-has-safe-defaults
    /// SATISFIES tokens:secret-file-is-hidden-in-the-jail
    pub(super) fn hide(&mut self, folder: &Path, visible: Vec<PathBuf>, file: PathBuf, role: Role) {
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
    pub(super) fn inside(&self, mut open: Vec<PathBuf>) -> Vec<PathBuf> {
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
        let is_secret = *role == Role::Secret;
        let mut places = places(path, &|it| self.node(it));
        if !is_secret {
            places.truncate(1);
        }
        for place in places {
            let folder = place.parent().unwrap_or(&place).to_owned();
            let visible = self.beside(&folder);
            if is_secret {
                for git in self.git_folders(&folder) {
                    self.add(git, Role::GitOf(place.clone()));
                }
            }
            // The links on the way lead a client to its file.
            // SATISFIES jail:links-stay-links
            let file = if is_secret { place } else { path.to_owned() };
            self.hide(&folder, visible, file, role.clone());
        }
    }

    /// Hides a file with a secret of `owner`, and keeps its other way out.
    pub(super) fn conceal(&mut self, owner: &str, path: PathBuf, way_out: &str) {
        self.cover(&path, &Role::Secret);
        let (list, text) = (owner.to_owned(), way_out.to_owned());
        self.hiding.push(Named { list, text, path });
    }

    /// Hides a login file of an agent. A missing one stops no start, and it stays
    /// absent where the session only reads its folder.
    /// SATISFIES tokens:secret-file-is-hidden-in-the-jail
    pub(super) fn conceal_login(&mut self, agent: &Agent<'_>, path: PathBuf, way_out: &str) {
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

    /// Shows the client files of each agent, of each tool, and of each service.
    /// SATISFIES services:session-gets-only-enabled-services
    /// SATISFIES tools:listed-tool-opens-in-each-session
    pub(super) fn clients(
        &mut self,
        clients: &[(&Context<'_>, &ClientFile, Placeholders)],
        main: &Path,
    ) -> Result<(), AppError> {
        // The text stands inside a string of the client file.
        let main = main.to_string_lossy().replace('\\', r"\\");
        let main = main.replace('"', "\\\"");
        let mut seen = BTreeSet::new();
        for (context, client, placeholders) in clients {
            let Some(path) = place(context, client.path.as_str())? else {
                continue;
            };
            if seen.insert(end_of(context, &path)) {
                let text = client.content.replace("{main_checkout}", &main);
                let text = fill(&text, placeholders);
                self.cover(&path, &Role::Client(text));
            }
        }
        Ok(())
    }

    /// Opens the paths of each agent file in use, and hides or shows its login. Returns the
    /// real place of each login that it shows.
    /// SATISFIES agents:listed-agents-open-in-each-session
    pub(super) fn agents(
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
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;
    use std::os::unix::fs::symlink;

    use super::*;
    use crate::adapters::files::HostFiles;
    use crate::adapters::files::fake::FakeFiles;
    use crate::adapters::git::fake::FakeGit;
    use crate::catalog::entries::Kind;
    use crate::config::values::Scope;
    use crate::domain::layout::{Argument, Refusal};
    use crate::services::folders::Folders;
    use crate::services::session::fake::{
        CLIENTS, FOO, Home, LOGIN, TOOL, holds, names, on_the_host, session, start_command, user,
        with_agent,
    };
    use crate::services::session::load_with_agent;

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

    /// The kinds of file that name a client file.
    const KINDS: [&str; 3] = ["services", "tools", "agents"];

    /// The host with an agent `demo`, and a file of the kind that names the client file.
    fn with_client_file(kind: &str, path: &str) -> FakeFiles {
        let service = "version = 1\ndescription = \"A service\"\nport = 20001\n\
            url = \"http://127.0.0.1:1\"\nrules = []\n\
            test = { method = \"GET\", path = \"/\", status = 200 }\n\
            actions.read = { default = true, listed_only = false, covers = \"Each read\" }\n";
        let tool = "version = 1\ndescription = \"A tool\"\nkind = \"tool\"\n";
        let (config, base, key) = match kind {
            "services" => ("services.demo = {}\n", service, "session.files"),
            "tools" => ("tools = [\"demo\"]\n", tool, "session_files"),
            _ => ("", "command = \"demo\"\n", "session_files"),
        };
        let text = format!("{base}{key} = [{{ path = {path:?}, content = \"text\" }}]\n");
        if kind == "agents" {
            return with_agent(user(config), "demo", &text);
        }
        user(config).with(&format!("/h/.config/agents-bunker/{kind}/demo.toml"), text)
    }

    /// VERIFIES jail:links-stay-links
    /// VERIFIES services:session-gets-only-enabled-services
    #[test]
    fn a_client_file_behind_a_link_is_at_its_path() {
        let mut wrong = Vec::new();
        for kind in KINDS {
            // A session can change the second link, and a session of the other project the
            // third one.
            for link in [
                "/h/.config/demo",
                "/h/Projects/foo/demo",
                "/h/Projects/bar/demo",
            ] {
                let files = with_client_file(kind, &format!("{link}/a"))
                    .with("/h/dots/demo/a", "of the host")
                    .with("/h/dots/demo/b", "")
                    .with_link(link, "/h/dots/demo");
                let given = match start_command(&files, FOO, &[], None, &["demo"]) {
                    Ok(given) => given,
                    Err(why) => {
                        wrong.push(format!("{kind} {link}: {why}"));
                        continue;
                    }
                };
                let has_file = holds(&given, &["data:text", "/h/dots/demo/a"]);
                // The session sees the projects folder of the host, with the links in it.
                let has_link = holds(&given, &["--symlink", "/h/dots/demo", link])
                    || link.starts_with("/h/Projects") && holds(&given, &["fd:/h/Projects"]);
                // The rest of the folder stays closed.
                let is_open = given
                    .arguments
                    .iter()
                    .any(|it| it.starts_with("fd:/h/dots"));
                if !has_file || !has_link || is_open {
                    wrong.push(format!("{kind} {link}: {has_file} {has_link} {is_open}"));
                }
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }

    /// VERIFIES jail:links-stay-links
    #[test]
    fn a_client_file_in_a_writable_folder_names_its_link() {
        let real = "/h/Projects/foo/demo";
        for (path, named) in [
            (
                "/h/.config/demo/a",
                ", the link /h/.config/demo leads it to /h/Projects/foo/demo/a",
            ),
            ("/h/Projects/foo/demo/a", ""),
        ] {
            for kind in KINDS {
                let files = with_client_file(kind, path)
                    .with(&format!("{real}/a"), "of the host")
                    .with_link("/h/.config/demo", real);
                let why = start_command(&files, FOO, &[], None, &["demo"]);
                let why = why.err().expect("a stop");
                assert_eq!(why.exit().code(), 78, "{kind}");
                let text = format!(
                    "the jail has its own file at {path}{named}, and a session can write in the \
                     folder {real}"
                );
                assert_eq!(why.to_string(), text, "{kind}");
            }
        }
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
}
