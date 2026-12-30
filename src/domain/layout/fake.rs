//! A made-up host for the unit tests of the layout.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use super::{Argument, Entry, Layout, Node, Refusal, Role, layout};

/// A host with these paths. A path that ends in `/` is a folder, `a -> b` is
/// a link, and each folder above a path exists.
pub(super) struct FakeHost(BTreeMap<PathBuf, Node>);

impl FakeHost {
    pub(super) fn new(paths: &[&str]) -> Self {
        let mut nodes = BTreeMap::from([(PathBuf::from("/"), Node::Folder)]);
        for text in paths {
            let (path, node) = match text.split_once(" -> ") {
                Some((path, target)) => (path, Node::Link(target.into())),
                None if text.ends_with('/') => (*text, Node::Folder),
                None => (*text, Node::File),
            };
            let path: PathBuf = Path::new(path).components().collect();
            for folder in path.ancestors().skip(1) {
                nodes.insert(folder.to_owned(), Node::Folder);
            }
            nodes.insert(path, node);
        }
        Self(nodes)
    }

    pub(super) fn node(&self, path: &Path) -> Node {
        self.0.get(path).cloned().unwrap_or(Node::Missing)
    }

    pub(super) fn layout(&self, entries: &[Entry], start: &str) -> Result<Layout, Refusal> {
        self.layout_with(entries, start, 0)
    }

    pub(super) fn layout_with(
        &self,
        entries: &[Entry],
        start: &str,
        variables: usize,
    ) -> Result<Layout, Refusal> {
        let node = |path: &Path| self.node(path);
        layout(entries, Path::new(start), false, variables, &node)
    }
}

pub(super) fn entries(list: &[(&str, Role)]) -> Vec<Entry> {
    let entry = |(path, role): &(&str, Role)| Entry {
        path: path.into(),
        role: role.clone(),
    };
    list.iter().map(entry).collect()
}

/// Each mount as `<kind> <place>`, in the order of `bwrap`.
pub(super) fn mounts(layout: &Layout) -> Vec<String> {
    let mut texts = layout.arguments.iter().map(|argument| match argument {
        Argument::Text(text) => text.to_string_lossy().into_owned(),
        Argument::Open(path) => format!("fd:{}", path.display()),
        Argument::Data(text) => text.clone(),
        Argument::Empty => "empty".to_owned(),
    });
    let mut mounts = Vec::new();
    while let Some(option) = texts.next() {
        let mut value = || texts.next().unwrap_or_default();
        mounts.push(match &*option {
            "--bind-fd" | "--ro-bind-fd" => {
                let (source, place) = (value(), value());
                assert_eq!(source, format!("fd:{place}"));
                let kind = if option == "--bind-fd" { "rw" } else { "ro" };
                format!("{kind} {place}")
            }
            "--ro-bind" => format!("{} {}", value(), value()),
            "--symlink" => {
                let target = value();
                format!("{} -> {target}", value())
            }
            "--file" => {
                let text = value();
                format!("file {} {text}", value())
            }
            "--tmpfs" => format!("private {}", value()),
            "--remount-ro" => format!("closed {}", value()),
            "--perms" => {
                value();
                continue;
            }
            "--dir" => break,
            _ => continue,
        });
    }
    mounts
}

#[track_caller]
pub(super) fn check(paths: &[&str], list: &[(&str, Role)], start: &str, expected: &[&str]) {
    let layout = FakeHost::new(paths).layout(&entries(list), start);
    assert_eq!(mounts(&layout.expect("a layout")), expected);
}

pub(super) const MASKED: Role = Role::Masked {
    free: Vec::new(),
    is_created: true,
};

pub(super) const STATE: Role = Role::State(Node::Folder);
