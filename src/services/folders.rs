//! The folders that only the sessions of an agent use.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::path::{Path, PathBuf};

use super::lists::{is_project, place, projects_of};
use super::load::Loaded;
use super::session::{end_of, failed, open_places, shown};
use crate::adapters::bubblewrap::{Variables, create};
use crate::catalog::check::Agent;
use crate::catalog::entries::Kind;
use crate::config::values::Values;
use crate::context::Context;
use crate::domain::key::printable;
use crate::domain::layout::{Node, broken_link, link_below};
use crate::domain::text::{FolderName, PathText, is_path};
use crate::error::AppError;

/// The data folder of the program.
pub const DATA: &str = "$XDG_DATA_HOME/agents-bunker";

/// The folder of the host with this name for the sessions of an agent file.
pub fn own(context: &Context<'_>, file: &str, name: &FolderName) -> Result<PathBuf, AppError> {
    let data = place(context, DATA)?.unwrap_or_default();
    Ok(data.join("clients").join(file).join(name.as_str()))
}

/// The rest of the path of a login file in a folder of `session.folders` with this key.
fn inside(context: &Context<'_>, key: &str, login: &str) -> Option<PathBuf> {
    let (login, key) = if is_path(key) {
        (context.path(login)?, context.path(key)?)
    } else {
        (login.into(), format!("${key}").into())
    };
    login.strip_prefix(key).map(Path::to_owned).ok()
}

/// Tells whether the reason of an agent covers a login file. Where one of its login files
/// is in a folder of the sessions, the reason covers only such files.
/// SATISFIES agents:login-is-hidden-where-possible
pub fn covers(context: &Context<'_>, agent: &Agent<'_>, login: &PathText) -> bool {
    let keys = || agent.files().flat_map(|(_, of)| of.session.folders.keys());
    let is_own = |it: &PathText| keys().any(|key| inside(context, key, it.as_str()).is_some());
    let has_reason = agent.visible_reason().is_some();
    has_reason && (is_own(login) || !agent.login_files().any(is_own))
}

/// Tells the user to put a line of `write` into the own file of an agent.
/// SATISFIES agents:sessions-have-a-folder-of-their-own
pub fn put_line(loaded: &Loaded, agent: &str, line: &str) -> String {
    let shipped = loaded.catalog.get(Kind::Agents, agent);
    let extends = shipped.filter(|entry| !entry.of_user);
    let extends = extends.map_or_else(String::new, |_| format!(" with `extends = \"{agent}\"`"));
    let agent = printable(agent);
    format!("put `write = [\"{line}\"]` into your own file `agents/{agent}.toml`{extends}")
}

/// The real place of each login file of the host, of each agent file. A file behind a link
/// to nothing has none.
pub fn host_logins(context: &Context<'_>, loaded: &Loaded) -> BTreeSet<PathBuf> {
    let logins = loaded.used.every_agent.values();
    let logins = logins.flat_map(|file| &file.login.files);
    let logins = logins.filter_map(|login| place(context, login.as_str()).ok().flatten());
    let host = |path: &Path| context.files.node(path);
    let logins = logins.filter(|path| broken_link(path, &host).is_none());
    logins.map(|path| end_of(context, &path)).collect()
}

/// The login file of the host that the sessions of an agent use, or nothing where a
/// variable that nobody sets names it.
/// SATISFIES agents:sessions-have-a-folder-of-their-own
pub fn login_file(context: &Context<'_>, agent: &Agent<'_>, login: &str) -> Option<PathBuf> {
    let mut found = Vec::new();
    for (key, (file, name)) in agent.folders() {
        let is_free = (context.variable)(key).is_none();
        if let Some(inside) = inside(context, key, login).filter(|_| is_free) {
            let place = own(context, file, name).ok()?.join(&inside);
            found.push((inside.components().count(), place));
        }
    }
    // The innermost folder holds the file.
    let nearest = found.into_iter().min_by_key(|(depth, _)| *depth);
    nearest.map_or_else(|| context.path(login), |(_, place)| Some(place))
}

#[derive(Default)]
pub struct Folders {
    /// Each variable that names such a folder in the session.
    pub variables: Variables,
    /// Each place in the jail with the folder of the host that it shows. A folder of the
    /// caller has none, because only a line of the user opens it.
    pub places: BTreeMap<PathBuf, PathBuf>,
    /// Each path that leads to a folder of the sessions, with its links. A line of the user
    /// opens a folder of the caller.
    pub paths: Vec<PathBuf>,
    /// Each key with the file whose folder it has, except for a folder of the caller.
    givers: BTreeMap<String, String>,
}

/// Refuses a path of `session.folders` that leads into a projects folder, or through a
/// link there.
/// SATISFIES jail:links-stay-links
fn judge(context: &Context<'_>, loaded: &Loaded, file: &str, path: &Path) -> Result<(), AppError> {
    let projects = projects_of(context, &loaded.config.jail)?;
    let host = |path: &Path| context.files.node(path);
    let (end, link) = (end_of(context, path), link_below(path, &projects, &host));
    if link.is_none() && !is_project(&end, &projects, &host) {
        return Ok(());
    }
    // Each link of the path is below the root.
    let link = link.or_else(|| link_below(path, &["/".into()], &host));
    let link = link.map_or_else(String::new, |it| {
        format!("through the link {} ", shown(&it))
    });
    let (file, path, end) = (printable(file), shown(path), shown(&end));
    Err(AppError::Refused {
        message: format!(
            "{path} in `agents/{file}` leads {link}to {end}, and a session can change this place"
        ),
        next: format!("name a real folder outside the projects folders in `agents/{file}`"),
    })
}

impl Folders {
    /// Finds the folders of these agents, and creates each missing one. The first
    /// file that sets a variable or a path wins.
    /// SATISFIES agents:sessions-have-a-folder-of-their-own
    pub fn new<'a>(
        context: &Context<'_>,
        loaded: &Loaded,
        values: &Values,
        agents: impl Iterator<Item = &'a Agent<'a>>,
        hidden: &[PathBuf],
        ours: &[PathBuf],
    ) -> Result<Self, AppError> {
        let open = open_places(context, loaded)?;
        // SATISFIES jail:links-stay-links
        let real = |path: &Path| {
            let (real, _, link) = open.real(path, &|it| context.files.node(it));
            let path = path.to_owned();
            let refused = link.map(|link| Err(AppError::ChangeableLink { path, link }));
            refused.unwrap_or(Ok(real))
        };
        let listed = loaded.written().filter(|line| line.rest.is_none());
        let listed = listed.map(|line| place(context, &line.fixed));
        let listed: Vec<PathBuf> = listed.filter_map(|it| it.ok().flatten()).collect();
        let folder = |path: PathBuf| context.files.real_folder(&path).ok();
        let home = context.path("~").and_then(folder);
        // No line opens a hidden folder or a folder of the program.
        let is_in = |own: &Path, it: &Path| end_of(context, own).starts_with(end_of(context, it));
        let is_closed = |own: &PathBuf| hidden.iter().chain(ours).any(|it| is_in(own, it));
        let is_open =
            |own: &PathBuf| listed.contains(own) && folder(own.clone()) != home && !is_closed(own);
        let (mut folders, mut seen) = (Self::default(), BTreeSet::new());
        for agent in agents {
            let all = agent.folders().into_iter();
            for (key, (file, name)) in all.filter(|(key, _)| seen.insert(*key)) {
                let path = is_path(key).then(|| place(context, key)).transpose()?;
                let path = path.flatten();
                if let Some(path) = &path {
                    judge(context, loaded, file, path)?;
                }
                // A value under `env` wins over a folder of the caller that no list opens.
                let is_set = values.of_variable(key).next().is_some();
                let of_caller = (context.variable)(key).map(PathBuf::from);
                let own = if let Some(own) = of_caller.filter(|own| !is_set || is_open(own)) {
                    // SATISFIES agents:agent-uses-no-server-outside
                    // SATISFIES program:state-folder-is-closed
                    if is_closed(&own) {
                        let (own, is_ours) = (shown(&own), ours.iter().any(|it| is_in(&own, it)));
                        let copy = ", or use an own copy of the agent file with other \
                                    `hidden_folders`";
                        let copy = if is_ours { "" } else { copy };
                        return Err(AppError::Refused {
                            message: format!("{key} names {own}, which each session hides"),
                            next: format!("unset {key}, or set it to another folder{copy}"),
                        });
                    }
                    // No shipped agent file lists the variable of its own folder, so such
                    // a list is one of the user.
                    if !is_open(&own) {
                        let message = format!(
                            "the variable {key} is empty, is relative, names the home folder, \
                             or names a folder that no line of `write` opens"
                        );
                        let next = format!(
                            "unset {key}, or set it to the full path of another folder and {}",
                            put_line(loaded, agent.name(), &format!("${key}/"))
                        );
                        return Err(AppError::Refused { message, next });
                    }
                    own
                } else {
                    let own = own(context, file, name)?;
                    create(&real(&own)?, &Node::Folder).map_err(failed)?;
                    folders.givers.insert(key.into(), file.into());
                    own
                };
                let shown = if is_path(key) {
                    path
                } else {
                    folders.variables.insert(key.into(), own.clone().into());
                    Some(own.clone())
                };
                if let Some(shown) = shown {
                    let (place, folder) = (real(&shown)?, real(&own)?);
                    if folders.givers.contains_key(key) {
                        folders.places.insert(place, folder);
                        folders.paths.push(shown);
                    }
                }
            }
        }
        Ok(folders)
    }

    /// The variables in the paths of an agent. A key that this agent gives stands for the
    /// folder that the session uses, and each other variable has the value of the caller.
    /// SATISFIES agents:sessions-have-a-folder-of-their-own
    pub fn variable<'f>(
        &'f self,
        caller: &'f dyn Fn(&str) -> Option<OsString>,
        agent: &Agent<'f>,
    ) -> impl Fn(&str) -> Option<OsString> + 'f {
        let keys = agent.folders();
        move |name| {
            let own = self.variables.get(&OsString::from(name));
            let own = own.filter(|_| keys.contains_key(name)).cloned();
            own.or_else(|| caller(name))
        }
    }

    /// Tells whether an agent gives a login file another folder than the session uses. It
    /// neither shows nor hides such a login.
    /// SATISFIES agents:listed-agents-open-in-each-session
    pub fn is_other(&self, context: &Context<'_>, agent: &Agent<'_>, login: &PathText) -> bool {
        agent.folders().iter().any(|(key, (file, _))| {
            let giver = self.givers.get(*key);
            let is_inside = inside(context, key, login.as_str()).is_some();
            is_inside && giver.is_some_and(|giver| giver != file)
        })
    }

    /// The folder of the host that the jail shows around a path, and the rest of it.
    /// An inner folder comes after the one around it, so the last match counts.
    pub fn around<'p>(&self, path: &'p Path) -> Option<(&Path, &'p Path)> {
        let mut places = self.places.iter().rev();
        places.find_map(|(place, folder)| Some((folder.as_path(), path.strip_prefix(place).ok()?)))
    }

    /// The path of the host that the jail shows at a place.
    pub fn real(&self, path: &Path) -> PathBuf {
        let (folder, inside) = self.around(path).unwrap_or_else(|| (path, Path::new("")));
        folder.iter().chain(inside).collect()
    }
}
