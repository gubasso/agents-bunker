//! A projects folder behind a symbolic link.

use std::path::PathBuf;

use super::Fixture;

/// The projects folder, the link on its way, and the target of the link. The
/// link is the projects folder itself, or a folder above it.
pub const LINKED_PROJECTS: [(&str, &str, &str); 2] = [
    ("~/work", "~/work", "~/data/all"),
    ("~/data/all", "~/data", "~/disk"),
];

/// A repository `foo` and its linked worktree `foo@fix`, on branch `fix`.
pub struct LinkedProjects {
    pub fx: Fixture,
    pub foo: PathBuf,
    pub fix: PathBuf,
    /// The table `jail` that names the projects folder.
    pub jail: String,
}

impl LinkedProjects {
    pub fn new((projects, link, target): (&str, &str, &str)) -> Self {
        let fx = Fixture::new();
        fx.link(fx.mkdir(target), link);
        let foo = fx.repository(&format!("{projects}/foo"));
        fx.git(&foo, &["worktree", "add", "-q", "-b", "fix", "../foo@fix"]);
        let fix = fx.path(format!("{projects}/foo@fix"));
        let jail = format!("[jail]\nprojects = [\"{projects}\"]\n");
        Self { fx, foo, fix, jail }
    }

    /// Writes the way over the link into both git files of the worktree. Git
    /// writes the way without the link.
    pub fn name_the_link(&self) {
        let entry = self.foo.join(".git/worktrees/foo@fix");
        let file = self.fix.join(".git");
        self.fx
            .write(&file, &format!("gitdir: {}\n", entry.display()));
        self.fx
            .write(entry.join("gitdir"), &format!("{}\n", file.display()));
    }
}
