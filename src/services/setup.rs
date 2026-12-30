//! The steps that make a host ready.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use super::folders::host_logins;
use super::lists::{place, projects_of};
use super::load::load;
use super::session::{add_agent, open_places, shown};
use crate::context::Context;
use crate::domain::layout::{Node, broken_link, link_below};
use crate::error::AppError;

/// A writable path of the jail that is missing.
#[derive(Debug, PartialEq, Eq)]
pub struct Missing {
    /// A folder or a file.
    pub kind: Node,
    /// What is wrong with a link on the way. Setup then creates nothing.
    pub fault: Option<String>,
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
    let projects = projects_of(context, &loaded.config.jail)?;
    let host = |path: &Path| context.files.node(path);
    let logins = host_logins(context, &loaded);
    let mut missing = BTreeMap::new();
    for line in loaded.written().filter(|line| line.rest.is_none()) {
        let Some(path) = place(context, &line.fixed)? else {
            continue;
        };
        let (real, node, link) = open.real(&path, &host);
        // SATISFIES agents:needed-login-is-an-accepted-risk
        if node == Node::Missing && logins.contains(&real) {
            continue;
        }
        // No line opens a place behind a link below a projects folder.
        let behind = link_below(&path, &projects, &host);
        if behind.is_some() || node == Node::Missing {
            let kind = if line.is_folder {
                Node::Folder
            } else {
                Node::File
            };
            let fault = behind
                .or(link)
                .map(|it| format!("a session can change the link {}", shown(&it)));
            let fault = fault.or_else(|| {
                let (link, end) = broken_link(&path, &host)?;
                let (link, end) = (shown(&link), shown(&end));
                Some(format!(
                    "the link {link} leads to {end}, and nothing is there"
                ))
            });
            let path = if fault.is_some() { path } else { real };
            missing.insert(path, Missing { kind, fault });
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
                 write = [\"~/.{name}/\", \"~/.{name}.log\"]\n"
            )
        };
        let tool =
            "version = 1\ndescription = \"made up\"\nkind = \"tool\"\nwrite = [\"~/.tool/\"]\n";
        let config = "version = 1\nagents = [\"listed\"]\ntools = [\"tool\"]\n\
            [jail]\nwrite = [\"~/own/\", \"~/there/\", \"$NOT_SET/a/\"]\n";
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

    /// VERIFIES setup:setup-makes-a-host-ready
    #[test]
    fn a_path_behind_a_link_of_a_project_is_named_and_not_created() {
        let folder = "/h/.config/agents-bunker";
        let tool = |line: &str| {
            format!("version = 1\ndescription = \"made up\"\nkind = \"tool\"\nwrite = [{line:?}]\n")
        };
        // `~/Projects` is a link itself, and that link counts for nothing.
        for (line, is_named) in [
            ("~/Projects/bar/link/", true),
            ("~/Projects/bar/link/new/", true),
            ("~/Projects/bar/broken/", true),
            ("~/Projects/bar/", false),
        ] {
            for (tools, jail) in [("\"tool\"", ""), ("", line)] {
                let write = if jail.is_empty() {
                    ""
                } else {
                    &format!("{jail:?}")
                };
                let config = format!("version = 1\ntools = [{tools}]\n[jail]\nwrite = [{write}]\n");
                let files = FakeFiles::default()
                    .with(&format!("{folder}/config.toml"), config)
                    .with(&format!("{folder}/tools/tool.toml"), tool(line))
                    .with("/data/bar/file", "")
                    .with("/h/target/file", "")
                    .with_link("/h/Projects", "/data")
                    .with_link("/data/bar/link", "/h/target")
                    .with_link("/data/bar/broken", "/h/none");
                let git = FakeGit::default();
                let variable = |name: &str| (name == "HOME").then(|| "/h".into());
                let context = Context::new(&files, &git, &variable).expect("a context");
                let missing = missing_paths(&context).expect("the paths");

                let faults: Vec<_> = missing.values().map(|it| it.fault.as_deref()).collect();
                let link = if line.contains("broken") {
                    "broken"
                } else {
                    "link"
                };
                let fault = format!("a session can change the link /data/bar/{link}");
                let expected = if is_named {
                    vec![Some(&*fault)]
                } else {
                    vec![]
                };
                assert_eq!(faults, expected, "{line} {tools}");
            }
        }
    }
}
