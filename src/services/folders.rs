//! The folders that only the sessions of an agent use.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use super::lists::place;
use super::load::Loaded;
use super::session::{end_of, failed, open_places, shown};
use crate::adapters::bubblewrap::{Variables, create};
use crate::catalog::check::Agent;
use crate::context::Context;
use crate::domain::layout::Node;
use crate::domain::text::{InnerPath, is_path};
use crate::error::AppError;

/// The data folder of the program.
pub const DATA: &str = "$XDG_DATA_HOME/agents-bunker";

/// The folder of the host with this name for the sessions of an agent file.
pub fn own(context: &Context<'_>, file: &str, name: &InnerPath) -> Result<PathBuf, AppError> {
    let data = place(context, DATA)?.unwrap_or_default();
    Ok(data.join("clients").join(file).join(name.as_str()))
}

/// The login file of the host that the sessions of an agent use, or nothing where a
/// variable that nobody sets names it.
/// SATISFIES agents:sessions-have-a-folder-of-their-own
pub fn login_file(context: &Context<'_>, agent: &Agent<'_>, login: &str) -> Option<PathBuf> {
    let mut found = Vec::new();
    for (file, of) in agent.files() {
        for (key, name) in &of.session.folders {
            let inside = if is_path(key) {
                let (login, key) = (context.path(login)?, context.path(key)?);
                login.strip_prefix(key).map(Path::to_owned)
            } else {
                let variable = format!("${key}");
                Path::new(login).strip_prefix(variable).map(Path::to_owned)
            };
            let is_free = (context.variable)(key).is_none();
            if let Some(inside) = inside.ok().filter(|_| is_free) {
                let place = own(context, file, name).ok()?.join(&inside);
                found.push((inside.components().count(), place));
            }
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
    /// Each place in the jail with the folder of the host that it shows.
    pub places: BTreeMap<PathBuf, PathBuf>,
}

impl Folders {
    /// Finds the folders of these agents, and creates each missing one. The first
    /// file that sets a variable or a path wins.
    /// SATISFIES agents:sessions-have-a-folder-of-their-own
    pub fn new<'a>(
        context: &Context<'_>,
        loaded: &Loaded,
        agents: impl Iterator<Item = &'a Agent<'a>>,
        hidden: &[PathBuf],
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
        let (mut folders, mut seen) = (Self::default(), BTreeSet::new());
        for (file, agent) in agents.flat_map(Agent::files) {
            let all = agent.session.folders.iter();
            for (key, name) in all.filter(|(key, _)| seen.insert(*key)) {
                let own = if let Some(value) = (context.variable)(key) {
                    let own = PathBuf::from(value);
                    let end = end_of(context, &own);
                    // SATISFIES agents:agent-uses-no-server-outside
                    if hidden.iter().any(|it| end.starts_with(end_of(context, it))) {
                        let own = shown(&own);
                        return Err(AppError::Refused {
                            message: format!("{key} names {own}, which each session hides"),
                            next: format!(
                                "unset {key}, set it to another folder, or use an own copy of \
                                 the agent file with other `hidden_folders`"
                            ),
                        });
                    }
                    // No shipped agent file lists the variable of its own folder, so such
                    // a list is one of the user.
                    if !listed.contains(&own) || folder(own.clone()) == home {
                        let message = format!(
                            "the variable {key} is empty, is relative, names the home folder, \
                             or names a folder that no list opens"
                        );
                        let next = format!(
                            "unset {key}, or set it to the full path of another folder and add \
                             `write = [\"${key}/\"]` to your agent file or to `jail` in the \
                             configuration"
                        );
                        return Err(AppError::Refused { message, next });
                    }
                    own
                } else {
                    let own = own(context, file, name)?;
                    create(&real(&own)?, &Node::Folder).map_err(failed)?;
                    own
                };
                let shown = if is_path(key) {
                    place(context, key)?
                } else {
                    folders.variables.insert(key.into(), own.clone().into());
                    Some(own.clone())
                };
                if let Some(shown) = shown {
                    folders.places.insert(real(&shown)?, real(&own)?);
                }
            }
        }
        Ok(folders)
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
