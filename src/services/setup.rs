//! The steps that make a host ready.

use std::collections::BTreeMap;
use std::path::PathBuf;

use super::load::load;
use super::session::{add_agent, open_places, place};
use crate::config::types::WritablePath;
use crate::context::Context;
use crate::domain::layout::Node;
use crate::error::AppError;

/// A writable path of the jail that is missing.
#[derive(Debug, PartialEq, Eq)]
pub struct Missing {
    /// A folder or a file.
    pub kind: Node,
    /// The link on the way that a session can change. Setup then creates nothing.
    pub link: Option<PathBuf>,
}

/// Each missing writable path of the jail at its real place. The paths are those
/// of the configuration, of each tool file and agent file in use, and of each
/// agent file whose command is on the host.
/// SATISFIES setup:setup-makes-a-host-ready
pub fn missing_paths(context: &Context<'_>) -> Result<BTreeMap<PathBuf, Missing>, AppError> {
    let mut loaded = load(context)?;
    for name in loaded.agents_on_the_host(context) {
        add_agent(&mut loaded, &name)?;
    }
    let open = open_places(context, &loaded)?;
    let mut missing = BTreeMap::new();
    for listed in loaded.writable() {
        let Some(path) = place(context, listed.text().as_str())? else {
            continue;
        };
        let (real, node, link) = open.real(&path, &|it| context.files.node(it));
        if node == Node::Missing {
            let kind = match listed {
                WritablePath::Folder(_) => Node::Folder,
                WritablePath::File(_) => Node::File,
            };
            let path = if link.is_some() { path } else { real };
            missing.insert(path, Missing { kind, link });
        }
    }
    Ok(missing)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::files::fake::FakeFiles;
    use crate::adapters::git::fake::FakeGit;

    /// VERIFIES setup:setup-makes-a-host-ready
    #[test]
    fn the_paths_of_each_part_in_use_are_named() {
        let folder = "/h/.config/agents-bunker";
        let agent = |name: &str| {
            format!(
                "version = 1\ndescription = \"made up\"\ncommand = {name:?}\n\
                 writable = [\"~/.{name}\", {{ path = \"~/.{name}.log\", kind = \"file\" }}]\n"
            )
        };
        let tool =
            "version = 1\ndescription = \"made up\"\nkind = \"tool\"\nwritable = [\"~/.tool\"]\n";
        let config = "version = 1\nagents = [\"listed\"]\ntools = [\"tool\"]\n\
            [jail]\nwritable = [\"~/own\", \"~/there\", \"$NOT_SET/a\"]\n";
        let files = FakeFiles::default()
            .with(&format!("{folder}/config.toml"), config)
            .with(&format!("{folder}/tools/tool.toml"), tool)
            .with("/h/there/file", "")
            .with("/bin/found", "");
        let files = ["listed", "found", "absent"]
            .iter()
            .fold(files, |files, name| {
                files.with(&format!("{folder}/agents/{name}.toml"), agent(name))
            });
        let git = FakeGit::default();
        let variable = |name: &str| match name {
            "HOME" => Some("/h".into()),
            "PATH" => Some("/none:/bin".into()),
            _ => None,
        };
        let context = Context::new(&files, &git, &variable).expect("a context");
        let missing = missing_paths(&context).expect("the paths");
        let expected = [
            ("/h/.found", false),
            ("/h/.found.log", true),
            ("/h/.listed", false),
            ("/h/.listed.log", true),
            ("/h/.tool", false),
            ("/h/own", false),
        ];
        let missing = missing.into_iter();
        let missing: BTreeMap<_, _> = missing
            .map(|(path, it)| (path, it.kind == Node::File))
            .collect();
        assert_eq!(
            missing,
            expected
                .map(|(path, is_file)| (path.into(), is_file))
                .into()
        );
    }
}
