//! The entries of the catalog: the shipped files, which the program holds, and
//! the files of the user, which replace them.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io;
use std::path::Path;

use aws_lc_rs::digest::{SHA256, digest};
use serde::Serialize;

use crate::adapters::files::Files;
use crate::domain::document::Document;
use crate::domain::key::Key;
use crate::domain::problem::{Fault, Origin, Problem};

/// The kind of a catalog file, which is also the name of its folder.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, clap::ValueEnum)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Services,
    Tools,
    Agents,
    Checks,
}

impl Kind {
    pub const ALL: [Self; 4] = [Self::Services, Self::Tools, Self::Agents, Self::Checks];

    /// The name of the folder.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Services => "services",
            Self::Tools => "tools",
            Self::Agents => "agents",
            Self::Checks => "checks",
        }
    }
}

/// Each shipped file, with its text.
const SHIPPED: [(Kind, &str, &str); 19] = [
    (
        Kind::Services,
        "firecrawl",
        include_str!("services/firecrawl.toml"),
    ),
    (Kind::Services, "git", include_str!("services/git.toml")),
    (
        Kind::Services,
        "github",
        include_str!("services/github.toml"),
    ),
    (Kind::Services, "jira", include_str!("services/jira.toml")),
    (
        Kind::Services,
        "storage",
        include_str!("services/storage.toml"),
    ),
    (Kind::Tools, "cargo", include_str!("tools/cargo.toml")),
    (Kind::Tools, "direnv", include_str!("tools/direnv.toml")),
    (Kind::Tools, "dvc", include_str!("tools/dvc.toml")),
    (
        Kind::Tools,
        "git-annex",
        include_str!("tools/git-annex.toml"),
    ),
    (Kind::Tools, "just", include_str!("tools/just.toml")),
    (Kind::Tools, "nix", include_str!("tools/nix.toml")),
    (Kind::Tools, "prek", include_str!("tools/prek.toml")),
    (Kind::Tools, "rclone", include_str!("tools/rclone.toml")),
    (Kind::Tools, "uv", include_str!("tools/uv.toml")),
    (Kind::Agents, "claude", include_str!("agents/claude.toml")),
    (Kind::Agents, "codex", include_str!("agents/codex.toml")),
    (
        Kind::Agents,
        "opencode",
        include_str!("agents/opencode.toml"),
    ),
    (Kind::Agents, "pi", include_str!("agents/pi.toml")),
    (
        Kind::Checks,
        "credentials",
        include_str!("checks/credentials.toml"),
    ),
];

/// One entry of the catalog.
#[derive(Debug)]
pub struct Entry {
    /// The file belongs to the user.
    pub of_user: bool,
    /// The file, or why the program cannot read it.
    pub document: Result<Document, Problem>,
}

impl Entry {
    /// The place of the file.
    pub fn origin(&self) -> &str {
        match &self.document {
            Ok(document) => &document.origin,
            Err(problem) => &problem.origin,
        }
    }
}

/// Each entry by its kind and its name.
#[derive(Debug)]
pub struct Catalog(BTreeMap<(Kind, String), Entry>);

impl Catalog {
    /// Reads the catalog with the files of the user in the configuration folder.
    pub fn load(files: &dyn Files, folder: &Path) -> Result<Self, Problem> {
        let mut entries = BTreeMap::new();
        for (kind, name, _) in SHIPPED {
            if let Some(document) = Self::shipped(kind, name) {
                let entry = Entry {
                    of_user: false,
                    document: Ok(document),
                };
                entries.insert((kind, name.to_owned()), entry);
            }
        }
        for kind in Kind::ALL {
            let folder = folder.join(kind.name());
            let names = match files.names(&folder) {
                Ok(names) => names,
                Err(_) if files.is_missing(&folder) => continue,
                Err(why) => return Err(unreadable(origin_of(&folder), &why)),
            };
            for file in names {
                let Some(name) = file.to_str().and_then(|name| name.strip_suffix(".toml")) else {
                    continue;
                };
                if name.is_empty() || name.starts_with('.') {
                    continue;
                }
                let document = read(files, &folder.join(&file));
                // The folder holds the name, so this is a link to nothing.
                // SATISFIES config:plain-files-on-standard-paths
                if let Err(problem) = &document
                    && problem.fault == Fault::Unreadable(io::ErrorKind::NotFound)
                {
                    return Err(problem.clone());
                }
                let entry = Entry {
                    of_user: true,
                    document,
                };
                entries.insert((kind, name.to_owned()), entry);
            }
        }
        Ok(Self(entries))
    }

    /// Each entry, sorted by its kind and its name.
    pub fn iter(&self) -> impl Iterator<Item = (Kind, &str, &Entry)> {
        self.0
            .iter()
            .map(|((kind, name), entry)| (*kind, name.as_str(), entry))
    }

    pub fn get(&self, kind: Kind, name: &str) -> Option<&Entry> {
        self.0.get(&(kind, name.to_owned()))
    }

    /// The command of an agent file, or the one of a file that it extends.
    pub fn command_of<'a>(&'a self, name: &'a str) -> Option<String> {
        let document = |name| self.get(Kind::Agents, name)?.document.as_ref().ok();
        let next = |name: &&'a str| document(name)?.text_of("extends");
        let mut names = std::iter::successors(Some(name), next).take(self.0.len());
        let of = |it: &Document| it.text_of("command").map(str::to_owned);
        names.find_map(|name| {
            of(document(name)?).or_else(|| of(&Self::shipped(Kind::Agents, name)?))
        })
    }

    /// The text of a shipped file for a copy, with its checksum.
    pub fn for_a_copy(kind: Kind, name: &str) -> Option<String> {
        let text = Self::shipped(kind, name)?.text;
        // The first line, because a table takes each key that stands below it.
        Some(format!("{CHECKSUM} = \"{}\"\n{text}", checksum(&text)))
    }

    /// Each file of the user whose shipped file changed since the copy. A copy
    /// that names no checksum says nothing.
    pub fn changed(&self) -> Vec<(Kind, &str)> {
        let changed = |(kind, name, entry): &(Kind, &str, &Entry)| {
            let shipped = Self::shipped(*kind, name).filter(|_| entry.of_user);
            let of_copy = entry.document.as_ref().ok();
            let of_copy = of_copy.and_then(|document| document.text_of(CHECKSUM));
            shipped
                .zip(of_copy)
                .is_some_and(|(shipped, of_copy)| checksum(&shipped.text) != of_copy)
        };
        self.iter()
            .filter(changed)
            .map(|(kind, name, _)| (kind, name))
            .collect()
    }

    /// The shipped file of a name, also where a file of the user replaces it.
    pub fn shipped(kind: Kind, name: &str) -> Option<Document> {
        SHIPPED
            .iter()
            .find(|(other, known, _)| *other == kind && *known == name)
            .map(|(.., text)| {
                let origin = format!("{}/{name}", kind.name());
                Document::of_text(origin, (*text).to_owned())
            })
    }
}

/// The key that a copy of a shipped file keeps.
const CHECKSUM: &str = "shipped_checksum";

/// The SHA-256 of a text.
fn checksum(text: &str) -> String {
    let digest = digest(&SHA256, text.as_bytes());
    digest.as_ref().iter().fold(String::new(), |mut hex, byte| {
        // A write to a string never fails.
        let _ = write!(hex, "{byte:02x}");
        hex
    })
}

/// Reads a file of the user.
pub fn read(files: &dyn Files, path: &Path) -> Result<Document, Problem> {
    let origin = origin_of(path);
    match files.read(path) {
        Ok(bytes) => Document::new(origin, bytes),
        Err(why) => Err(unreadable(origin, &why)),
    }
}

fn origin_of(path: &Path) -> Origin {
    path.to_string_lossy().into_owned()
}

fn unreadable(origin: Origin, why: &io::Error) -> Problem {
    Problem {
        origin,
        line: None,
        key: Key::default(),
        fault: Fault::Unreadable(why.kind()),
    }
}
