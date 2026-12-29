//! The tests of `SPEC-write-set.md`.

use std::fs::{self, Permissions};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use crate::config::changed_link_gives_no_variables;
use crate::support::Fixture;
use crate::support::fixture::{RAN, RUNS};
use crate::support::links::{LINKED_PROJECTS, LinkedProjects};
use crate::support::process::Session;

/// VERIFIES write-set:projects-are-read-only
#[test]
fn projects_are_read_only() {
    let fx = Fixture::new();
    let foo = fx.repository("~/Projects/foo");
    let bar = fx.repository("~/Projects/bar");

    let commands = [
        "cat ~/Projects/bar/README.md",
        "echo changed > ~/Projects/bar/README.md",
        "echo changed > ~/Projects/bar/new",
        "echo changed > ~/Projects/foo/README.md",
    ];
    assert_eq!(fx.can(&foo, &commands), [true, false, false, true]);
    assert_eq!(fx.read(bar.join("README.md")), "a project\n");
}

/// An agent file that opens `~/x` for writing, and one that opens nothing.
fn agents_with_a_folder(fx: &Fixture) {
    for (name, list) in [("open", "write = [\"~/x/\"]\n"), ("closed", "")] {
        fx.catalog(
            &format!("agents/{name}"),
            &format!("description = \"An agent\"\ncommand = \"{name}\"\n{list}"),
        );
    }
}

/// A list of projects folders, with a pattern of the user or without one.
fn projects(fx: &Fixture, more: &str, lines: &str) {
    fx.config(&format!(
        "[jail]\nprojects = [\"~/Projects\", \"{more}\"]\n{lines}"
    ));
}

/// Requires that the start in `foo` stops with the name of the link and of its
/// real place, and that no command runs.
#[track_caller]
fn link_stops_the_start(fx: &Fixture, foo: &Path, start: &[&str], names: [&str; 2]) {
    let args = [&["run"], start, &["--", "sh", "-c", RUNS]].concat();
    let outcome = fx.ab(&args).dir(foo).go().exits(78).never_says(&[RAN]);
    let names = names.map(|name| fx.path(name).display().to_string());
    let short = |name: &str| name.replace(fx.home.to_str().expect("a path of text"), "");
    let [link, place] = names.each_ref().map(|name| short(name));
    outcome.stderr_says(&[&link, &place, "jail.projects"]);
}

/// VERIFIES write-set:projects-are-read-only
/// VERIFIES jail:read-only-inside-writable
#[test]
fn projects_folder_behind_a_changeable_link_stops_the_start() {
    let fx = Fixture::new();
    let foo = fx.repository("~/Projects/foo");
    fx.write("~/private/deep/a.key", &fx.secret("private"));
    agents_with_a_folder(&fx);
    fx.link(fx.path("~/private"), "~/x/ext");
    // This link stands where no session can change it, and leads to the other one.
    fx.link(fx.path("~/x/ext"), "~/safe");
    for path in ["~/x/ext", "~/x/ext/deep", "~/safe", "~/safe/deep"] {
        projects(&fx, path, "");
        let open = ["--profile", "open"];
        link_stops_the_start(&fx, &foo, &open, ["~/x/ext", "~/private"]);
        // No link on the way is in a place that this session can write.
        let args = ["run", "--profile", "closed", "--", "sh", "-c", RUNS];
        fx.ab(&args).dir(&foo).go().exits(0).says(&[RAN]);
    }

    // A place that the configuration opens, and the folder of the session.
    fx.link(fx.path("~/private"), "~/y/ext");
    projects(&fx, "~/y/ext", "write = [\"~/y/\"]\n");
    link_stops_the_start(&fx, &foo, &[], ["~/y/ext", "~/private"]);
    fx.link(fx.path("~/private"), foo.join("ext"));
    projects(&fx, "~/Projects/foo/ext", "");
    link_stops_the_start(&fx, &foo, &[], ["~/Projects/foo/ext", "~/private"]);
}

/// VERIFIES write-set:projects-are-read-only
/// VERIFIES jail:read-only-inside-writable
#[test]
fn link_that_no_list_names_stops_nothing() {
    let fx = Fixture::new();
    let foo = fx.repository("~/Projects/foo");
    let real = fx.mkdir("~/data/ext");
    fx.write(real.join("file"), "a file\n");
    agents_with_a_folder(&fx);
    for link in ["~/Projects/ext", "~/Projects/foo/ext", "~/x/ext"] {
        fx.link(&real, link);
    }
    projects(&fx, "~/data/ext", "");
    let args = [
        "run",
        "--profile",
        "open",
        "--",
        "cat",
        "../../data/ext/file",
    ];
    let outcome = fx.ab(&args).dir(&foo).go().exits(0);
    assert_eq!(outcome.stdout, "a file\n");
}

/// VERIFIES write-set:projects-are-read-only
/// VERIFIES jail:read-only-inside-writable
#[test]
fn linked_projects_folder_that_no_list_names_shows_its_line() {
    let fx = Fixture::new();
    fs::remove_file(fx.path("~/.config/git/credentials")).expect("no login of git");
    assert!(fx.exists("~/.gitconfig") && fx.exists("~/.config/git"));
    let real = fx.mkdir("data/projects");
    fs::remove_dir(fx.path("~/Projects")).expect("an empty folder");
    fx.link(&real, "~/Projects");
    let foo = fx.repository("data/projects/foo");
    fx.config("[jail]\nwrite = [\"~/\"]\n");

    let outcome = fx.jail(&foo, RUNS).go().exits(78).never_says(&[RAN]);

    let line = format!("jail.projects = [\"{}\"]", real.display());
    outcome.stderr_says(&["/Projects", &line]);
    // The start passes with that line.
    fx.config(&format!("{line}\njail.write = [\"~/\"]\n"));
    fx.jail(&foo, RUNS).go().exits(0).says(&[RAN]);
}

/// VERIFIES write-set:projects-are-read-only
/// VERIFIES jail:read-only-inside-writable
#[test]
fn folder_above_a_projects_folder_stays_in_place() {
    let fx = Fixture::new();
    let foo = fx.repository("~/Projects/foo");
    let file = fx.write("~/x/a/b/ext/bar/file", "a file\n");
    agents_with_a_folder(&fx);
    projects(&fx, "~/x/a/b/ext", "");
    let args = ["run", "--profile", "open", "--", "sh"];
    let mut session = Session::start(fx.ab(&args).dir(&foo).command());

    assert!(session.can("echo a > ~/x/new"), "the folder is not open");
    assert!(!session.can("echo a > ~/x/a/b/ext/bar/file"));
    for folder in ["~/x/a/b", "~/x/a"] {
        fx.stays_in_place(&mut session, folder);
        assert!(!session.can(&format!("rm -rf {folder}")), "{folder}");
        assert_eq!(fx.read(&file), "a file\n", "{folder}");
    }
    drop(session);

    let show = "ls ~/x/a/b/ext && cat ~/x/a/b/ext/bar/file";
    let args = ["run", "--profile", "closed", "--", "sh", "-c", show];
    let outcome = fx.ab(&args).dir(&foo).go().exits(0);
    assert_eq!(outcome.stdout, "bar\na file\n");
}

/// Requires that a link to a projects folder stops the start in `foo`, where the
/// link stands in a place that the session gets from its repository.
#[track_caller]
fn link_near_the_checkout_stops_the_start(fx: &Fixture, link: &str, lines: &str) {
    let foo = fx.path("~/Projects/foo");
    fx.write("~/private/a.key", &fx.secret("private"));
    fx.link(fx.path("~/private"), link);
    projects(fx, link, lines);
    link_stops_the_start(fx, &foo, &[], [link, "~/private"]);
    // Without the line of the list, the same link stops nothing.
    fx.config(&format!("[jail]\n{lines}"));
    fx.jail(&foo, RUNS).go().exits(0).says(&[RAN]);
}

/// VERIFIES write-set:projects-are-read-only
/// VERIFIES jail:read-only-inside-writable
#[test]
fn projects_folder_behind_a_link_in_a_worktree_stops_the_start() {
    let fx = Fixture::new();
    let foo = fx.repository("~/Projects/foo");
    fx.git(&foo, &["worktree", "add", "-q", "-b", "fix", "../foo@fix"]);
    link_near_the_checkout_stops_the_start(&fx, "~/Projects/foo@fix/ext", "");
}

/// VERIFIES write-set:projects-are-read-only
/// VERIFIES jail:read-only-inside-writable
#[test]
fn projects_folder_behind_a_link_in_an_opened_neighbor_stops_the_start() {
    let fx = Fixture::new();
    fx.repository("~/Projects/foo");
    fx.mkdir("~/Projects/open.ws");
    let lines = "write = [\"~/Projects/*.ws/\"]\n";
    link_near_the_checkout_stops_the_start(&fx, "~/Projects/open.ws/ext", lines);
}

/// VERIFIES write-set:projects-are-read-only
/// VERIFIES write-set:sibling-worktree-can-be-created
#[test]
fn projects_folder_that_is_a_link_beside_the_checkout_stops_the_start() {
    let fx = Fixture::new();
    fx.repository("~/Projects/foo");
    let other = fx.repository("~/Projects/deep/other");
    link_near_the_checkout_stops_the_start(&fx, "~/Projects/ext", "");
    // This session gets no place beside `foo`.
    projects(&fx, "~/Projects/ext", "");
    fx.jail(&other, RUNS).go().exits(0).says(&[RAN]);
}

/// VERIFIES write-set:session-writes-its-repository
#[test]
fn session_writes_its_repository() {
    let fx = Fixture::new();
    let foo = fx.repository("~/Projects/foo");
    fx.git(&foo, &["worktree", "add", "-q", "-b", "fix", "../foo@fix"]);
    // A worktree in another folder of the projects belongs to the set too, and
    // so does one that git links with relative paths.
    fx.mkdir("~/Projects/trees");
    let add = ["worktree", "add", "-q", "-b"];
    fx.git(&foo, &[&add[..], &["far", "../trees/far"]].concat());
    let relative = ["near", "--relative-paths", "../foo@near"];
    fx.git(&foo, &[&add[..], &relative].concat());

    for (start, branch) in [
        ("~/Projects/foo@fix", "fix"),
        ("~/Projects/foo@near", "near"),
    ] {
        let commands = [
            "echo change > change && git add change && git commit -q -m 'a change'",
            "echo change > ../foo/change",
            "echo change > ../trees/far/change",
            "echo change > ../foo@near/more",
        ];
        assert_eq!(fx.can(fx.path(start), &commands), [true; 4], "{start}");
        let last = fx.git(&foo, &["log", "-1", "--format=%s", branch]);
        assert_eq!(last, "a change", "{start}");
    }

    // The git folder of a submodule is in the outer repository.
    let outer = fx.repository("~/Projects/outer");
    let source = foo.display().to_string();
    let add = ["-c", "protocol.file.allow=always", "submodule", "add", "-q"];
    fx.git(&outer, &[&add[..], &[&source, "inner"]].concat());
    let inner = outer.join("inner");
    let commit = "git commit -q --allow-empty -m 'in the submodule'";
    assert_eq!(fx.can(&inner, &[commit]), [true]);
    let last = fx.git(&inner, &["log", "-1", "--format=%s"]);
    assert_eq!(last, "in the submodule");

    // A start in a folder of the repository opens the whole repository.
    let deep = fx.mkdir(foo.join("src/deep"));
    assert_eq!(
        fx.can(&deep, &["echo a > a", "echo a > ../../a"]),
        [true, true]
    );

    // A place in the checkout of the start folder counts with no name back.
    let bare = fx.mkdir("~/Projects/h");
    fx.git(&bare, &["clone", "-q", "--bare", &source, ".bare"]);
    fx.write(bare.join(".git"), "gitdir: ./.bare\n");
    fx.git(&bare, &["worktree", "add", "-q", "-b", "inner", "main"]);
    for (start, text) in [(&bare, "from above"), (&bare.join("main"), "from inside")] {
        let commit = format!("cd ~/Projects/h/main && git commit -q --allow-empty -m '{text}'");
        assert_eq!(fx.can(start, &[&commit]), [true], "{text}");
        assert_eq!(fx.git(&bare, &["log", "-1", "--format=%s", "inner"]), text);
    }

    linked_projects_folder_is_normal(&fx);
    changed_names_open_no_neighbor(&fx, &foo);
}

/// VERIFIES write-set:session-writes-its-repository
/// VERIFIES jail:user-extends-the-layout
#[test]
fn file_that_a_line_shows_stays_read_only_in_the_repository() {
    let fx = Fixture::new();
    let foo = fx.repository("~/Projects/foo");
    let script = foo.join("deploy.sh");
    fx.write(&script, "content\n");
    for list in ["show", "write"] {
        let mark = if list == "show" { "" } else { "!" };
        fx.config(&format!(
            "[jail]\n{list} = [\"{mark}~/Projects/foo/deploy.sh\"]\n"
        ));
        let outcome = fx.jail(&foo, RUNS).go().exits(0).says(&[RAN]);
        outcome.never_says(&["deploy.sh"]);
        let commands = [
            "echo x > deploy.sh".to_owned(),
            "mv --no-copy deploy.sh other.sh".to_owned(),
            "echo x > new.sh && mv --no-copy new.sh deploy.sh".to_owned(),
            format!("echo x > beside-{list}"),
        ];
        let can = fx.can(&foo, &commands.each_ref().map(String::as_str));
        assert_eq!(can, [false, false, false, true], "{list}");
        assert_eq!(fx.read(&script), "content\n", "{list}");
        assert_eq!(fx.read(foo.join(format!("beside-{list}"))), "x\n");
    }
}

/// A projects folder can be a link, or have a link above it.
fn linked_projects_folder_is_normal(fx: &Fixture) {
    for (projects, link, disk) in [
        ("~/code", "~/code", "~/disk-1"),
        ("~/more/code", "~/more", "~/disk-2"),
    ] {
        fx.config(&format!("[jail]\nprojects = [\"{projects}\"]\n"));
        let foo = fx.repository(&format!("{projects}/foo"));
        // This entry keeps the path from before the folder became a link.
        fx.git(&foo, &["worktree", "add", "-q", "-b", "old", "../foo@old"]);
        fs::rename(fx.path(link), fx.path(disk)).expect("a moved folder");
        fx.link(fx.path(disk), link);
        fx.git(&foo, &["worktree", "add", "-q", "-b", "new", "../foo@new"]);
        for start in ["foo@old", "foo@new", "foo"] {
            let commands = [
                "git commit -q --allow-empty -m 'a change'",
                "echo a > ../foo/a",
                "echo a > ../foo@old/a",
                "echo a > ../foo@new/a",
            ];
            let can = fx.can(fx.path(projects).join(start), &commands);
            assert_eq!(can, [true; 4], "{projects}/{start}");
        }
    }
    fx.config("");
}

/// Adds a worktree entry to a git folder by hand, as an agent can.
fn add_entry(fx: &Fixture, repository: &Path, name: &str, common: &str, git_file: &Path) {
    let entry = repository.join(".git/worktrees").join(name);
    fx.write(entry.join("HEAD"), "ref: refs/heads/new\n");
    fx.write(entry.join("commondir"), &format!("{common}\n"));
    fx.write(entry.join("gitdir"), &format!("{}\n", git_file.display()));
}

/// A changed file that leads to a neighbor opens nothing there.
fn changed_names_open_no_neighbor(fx: &Fixture, foo: &Path) {
    let bar = fx.repository("~/Projects/bar");
    let bar_git = bar.join(".git");
    let bar_name = bar_git.to_str().expect("a path of text");
    let starts_closed = |start: &Path, says: bool| {
        let commands = [
            "echo a > a",
            "echo a > ~/Projects/bar/a",
            "echo a > ~/Projects/bar/.git/a",
        ];
        let can = fx.can(start, &commands);
        assert_eq!(can, [true, false, false], "{}", start.display());
        if says {
            let name = start.file_name().expect("a name").display();
            let file = format!("Projects/{name}/.git");
            fx.jail(start, "true")
                .go()
                .exits(0)
                .stderr_says(&[&file, "Projects/bar/.git"]);
        }
    };

    // The `.git` file names the neighbor, or a worktree entry in it.
    fx.git(&bar, &["worktree", "add", "-q", "-b", "side", "../side"]);
    let fix = fx.path("~/Projects/foo@fix");
    for place in [bar_git.clone(), bar_git.join("worktrees/side")] {
        assert!(place.is_dir(), "no {}", place.display());
        fx.write(fix.join(".git"), &format!("gitdir: {}\n", place.display()));
        starts_closed(&fix, true);
    }

    // A pattern can still open the place.
    fx.config("[jail]\nwrite = [\"~/Projects/bar/\"]\n");
    let commands = [
        "echo a > ~/Projects/bar/a",
        "echo a > ~/Projects/bar/.git/a",
    ];
    assert_eq!(fx.can(&fix, &commands), [true, true]);
    fx.config("");

    // A worktree entry names the neighbor.
    add_entry(fx, foo, "new", "../..", &bar_git);
    starts_closed(foo, false);

    // The `.git` is a link to the neighbor.
    let link = fx.repository("~/Projects/link");
    fs::remove_dir_all(link.join(".git")).expect("no git folder");
    fx.link(&bar_git, link.join(".git"));
    starts_closed(&link, true);

    // A `commondir` names it, in the git folder or in a worktree entry.
    let common = fx.repository("~/Projects/common");
    fx.write(common.join(".git/commondir"), &format!("{bar_name}\n"));
    starts_closed(&common, false);
    let entry = fx.repository("~/Projects/entry");
    fx.git(&entry, &["worktree", "add", "-q", "-b", "two", "../two"]);
    let two = fx.path("~/Projects/two");
    add_entry(fx, &entry, "two", bar_name, &two.join(".git"));
    starts_closed(&entry, false);
    starts_closed(&two, false);

    // The `core.worktree` names it.
    let tree = fx.repository("~/Projects/tree");
    let bar_path = bar.display().to_string();
    fx.git(&tree, &["config", "core.worktree", &bar_path]);
    starts_closed(&tree, false);

    // A stale entry names a place that is now a link to the start folder.
    let stale = fx.mkdir("~/Projects/stale");
    let old = fx.path("~/Projects/bar@old");
    add_entry(fx, &bar, "old", "../..", &old.join(".git"));
    fx.write(
        stale.join(".git"),
        &format!("gitdir: {bar_name}/worktrees/old\n"),
    );
    fx.link(&stale, &old);
    starts_closed(&stale, true);

    // A folder above the main checkout, or a projects folder, is no worktree.
    fx.config("[jail]\nprojects = [\"~/Projects\", \"~/other\"]\n");
    let inner = fx.repository("~/Projects/g/foo");
    fx.repository("~/Projects/g/bar");
    for (name, folder) in [("g", "~/Projects/g"), ("other", "~/other")] {
        let git_file = fx.path(folder).join(".git");
        add_entry(fx, &inner, name, "../..", &git_file);
        let place = inner.join(".git/worktrees").join(name);
        fx.write(git_file, &format!("gitdir: {}\n", place.display()));
    }
    let commands = ["echo a > a", "echo a > ../bar/a", "echo a > ~/other/a"];
    assert_eq!(fx.can(&inner, &commands), [true, false, false]);
}

/// VERIFIES write-set:session-writes-its-folder
#[test]
fn session_writes_its_folder() {
    let fx = Fixture::new();
    let notes = fx.mkdir("~/Projects/notes");
    fx.mkdir("~/Projects/open.ws");
    fx.config("[jail]\nwrite = [\"~/Projects/*.ws/\"]\n");

    let commands = [
        "echo a > a",
        "echo a > ../a",
        "mkdir ../new",
        "echo a > ../open.ws/a",
    ];
    assert_eq!(fx.can(&notes, &commands), [true, false, false, true]);
    assert_eq!(fx.read(notes.join("a")), "a\n");
}

/// VERIFIES write-set:session-writes-its-repository
#[test]
fn repository_behind_a_linked_projects_folder_is_writable() {
    for projects in LINKED_PROJECTS {
        let linked = LinkedProjects::new(projects);
        let (fx, foo) = (&linked.fx, &linked.foo);
        fx.config(&linked.jail);
        let commit = |name: &str| {
            let script = format!("git commit -q --allow-empty -m {name} && touch ../foo/{name}");
            fx.jail(&linked.fix, &script).go().exits(0);
            assert!(foo.join(name).exists(), "{projects:?}: {name}");
            assert_eq!(fx.git(foo, &["log", "-1", "--format=%s", "fix"]), name);
        };
        commit("real");
        linked.name_the_link();
        commit("link");
    }
}

/// VERIFIES write-set:sibling-worktree-can-be-created
/// VERIFIES jail:links-stay-links
#[test]
fn changed_link_beside_the_project_gives_no_variables() {
    changed_link_gives_no_variables("~/Projects/l", true);
}

/// VERIFIES write-set:sibling-worktree-can-be-created
#[test]
fn sibling_worktree_can_be_created() {
    let fx = Fixture::new();
    let foo = fx.repository("~/Projects/foo");
    fx.repository("~/Projects/bar");
    fx.write("~/Projects/list.txt", "a list\n");

    let mut session = fx.session(&foo);
    let (code, output) = session.run("git worktree add ../foo@new");
    assert_eq!(code, 0, "{output}");
    assert!(
        fx.exists("~/Projects/foo@new/README.md"),
        "the worktree is not on the host"
    );
    assert!(
        !session.can("echo a > ../bar/a"),
        "a write to the neighbor passed"
    );
    assert!(
        !session.can("echo a > ../list.txt"),
        "a write to the file beside passed"
    );
    let (code, output) = session.run("git worktree remove ../foo@new");
    assert_eq!(code, 0, "{output}");
    assert!(
        !fx.exists("~/Projects/foo@new"),
        "the worktree is still on the host"
    );
    drop(session);

    // A pattern of the user opens an entry that is already there.
    fx.mkdir("~/Projects/baz.ws");
    fx.config("[jail]\nwrite = [\"~/Projects/*.ws/\"]\n");
    let commands = [
        "echo a > ../baz.ws/a",
        "echo a > ../bar/a",
        "mkdir ../new && echo a > ../new/a",
    ];
    assert_eq!(fx.can(&foo, &commands), [true, false, true]);
}

/// VERIFIES write-set:sibling-worktree-can-be-created
/// VERIFIES write-set:patterns-open-more-folders
/// VERIFIES jail:read-only-inside-writable
#[test]
fn line_through_a_link_beside_the_project_stops_the_start() {
    let fx = Fixture::new();
    let foo = fx.repository("~/Projects/foo");
    let real = fx.mkdir("data/ext");
    let file = fx.write(real.join("a/file"), "content\n");
    fx.link(&real, "~/Projects/ext");
    let line = "~/Projects/ext/a/";
    for (list, line) in [
        ("show", line.to_owned()),
        ("show", format!("!{line}")),
        ("write", format!("!{line}")),
    ] {
        fx.config(&format!("[jail]\n{list} = [\"{line}\"]\n"));
        let outcome = fx.jail(&foo, RUNS).go().exits(78).never_says(&[RAN]);
        // The line holds the name of the link too.
        let rest = outcome.stderr.replace(&line, "");
        assert_ne!(rest, outcome.stderr, "no line {line}: {outcome:#?}");
        let place = real.display().to_string();
        for name in ["/Projects/ext", &place] {
            assert!(rest.contains(name), "no {name}: {outcome:#?}");
        }
    }

    // A line that opens such a path opens nothing, and stops nothing.
    fx.config(&format!("[jail]\nwrite = [\"{line}\"]\n"));
    fx.jail(&foo, RUNS).go().exits(0).says(&[RAN]);
    let behind = format!("grep -q content {}", file.display());
    let commands = [
        "echo x > ~/Projects/ext/a/file",
        "grep -q content ~/Projects/ext/a/file",
        &behind,
    ];
    assert_eq!(fx.can(&foo, &commands), [false; 3]);
    assert_eq!(fx.read(&file), "content\n");
}

/// VERIFIES write-set:patterns-open-more-folders
#[test]
fn patterns_open_more_folders() {
    let fx = Fixture::new();
    let start = fx.repository("~/Projects/a.ws/a");
    for folder in [
        "b.ws",
        "deep/er/c.ws",
        "work/c.ws",
        "plain",
        "node_modules/d.ws",
    ] {
        fx.mkdir(format!("~/Projects/{folder}"));
    }
    fx.config("[jail]\nwrite = [\"~/Projects/**/*.ws/\", \"!~/Projects/work/\"]\n");

    let commands = [
        "echo a > ~/Projects/a.ws/a/a",
        "echo a > ~/Projects/b.ws/a",
        "echo a > ~/Projects/deep/er/c.ws/a",
        "echo a > ~/Projects/work/c.ws/a",
        "echo a > ~/Projects/plain/a",
        "echo a > ~/Projects/node_modules/d.ws/a",
    ];
    assert_eq!(
        fx.can(&start, &commands),
        [true, true, true, false, false, false]
    );

    // A pattern matches no link, and finds nothing behind one.
    fx.mkdir("~/Projects/bar");
    fx.write("~/private/key", &fx.secret("private"));
    fx.link(fx.path("~/Projects/bar"), "~/Projects/evil.ws");
    fx.link(fx.path("~/private"), "~/Projects/a.ws/evil.ws");
    fx.link(fx.path("~/Projects/deep/er"), "~/Projects/way");
    for (line, closed) in [
        ("~/Projects/**/*.ws/", "~/Projects/bar"),
        ("~/Projects/*/*.ws/", "~/Projects/deep/er/c.ws"),
        ("~/Projects/evil.ws/", "~/Projects/bar"),
        ("~/Projects/way/c.ws/", "~/Projects/deep/er/c.ws"),
        ("~/Projects/a.ws/evil.ws/", "~/private"),
    ] {
        fx.config(&format!(
            "[jail]\nwrite = [\"~/Projects/b.ws/\", \"{line}\"]\n"
        ));
        let write = format!("echo a > {closed}/b");
        let commands = [
            "echo a > ~/Projects/b.ws/b",
            &write,
            "cat ~/private/key",
            "echo a > ~/private/b",
            "cat ~/Projects/a.ws/evil.ws/key",
            "echo a > ~/Projects/a.ws/evil.ws/b",
        ];
        let expected = [true, false, false, false, false, false];
        assert_eq!(fx.can(&start, &commands), expected, "{line}");
        assert!(!fx.exists("~/private/b"), "{line}");
    }

    // A later pattern opens a part of what an earlier one removed.
    fx.mkdir("~/Projects/work/a1.ws");
    fx.config(
        "[jail]\nwrite = [\"~/Projects/**/*.ws/\", \"!~/Projects/work/\", \"~/Projects/work/a*.ws/\"]\n",
    );
    let commands = [
        "echo a > ~/Projects/work/a1.ws/a",
        "echo a > ~/Projects/work/c.ws/a",
        "echo a > ~/Projects/b.ws/c",
    ];
    assert_eq!(fx.can(&start, &commands), [true, false, true]);

    // A pattern with no match and a closed folder stop nothing and say nothing.
    let closed = fx.mkdir("~/Projects/closed");
    fx.config("[jail]\nwrite = [\"~/Projects/old.ws/\", \"~/Projects/**/*.ws/\"]\n");
    fs::set_permissions(&closed, Permissions::from_mode(0o000)).expect("a mode");
    let outcome = fx.jail(&start, "echo a > ~/Projects/b.ws/d").go();
    fs::set_permissions(&closed, Permissions::from_mode(0o700)).expect("a mode");
    outcome.exits(0).never_says(&["old.ws", "closed"]);
}

/// VERIFIES write-set:patterns-open-more-folders
#[test]
fn lines_match_once_at_the_start() {
    let fx = Fixture::new();
    let foo = fx.mkdir("~/Projects/foo");
    fx.mkdir("~/Projects/old.ws");
    fx.config("[jail]\nwrite = [\"~/Projects/*.ws/\"]\n");

    let mut running = fx.session(&foo);
    fx.mkdir("~/Projects/new.ws");

    assert!(
        running.can("echo a > ~/Projects/old.ws/a"),
        "the first match is closed"
    );
    assert!(
        running.can("test -d ~/Projects/new.ws"),
        "the new folder is not visible"
    );
    assert!(
        !running.can("echo a > ~/Projects/new.ws/a"),
        "the running session has a new match"
    );
    assert_eq!(fx.can(&foo, &["echo a > ~/Projects/new.ws/a"]), [true]);
}

/// VERIFIES write-set:bad-pattern-stops-the-start
#[test]
fn bad_pattern_stops_the_start() {
    let fx = Fixture::new();
    let foo = fx.repository("~/Projects/foo");
    // Each form outside the grammar, as it stands in a list, with its fault.
    let bad = [
        ("docs/a.key", "no start"),
        ("docs/*.key", "no start"),
        ("~/a//b", "empty segment"),
        ("~/a/./b", "dot"),
        ("~/a/../b", "two dots"),
        ("~/a**/b", "stars in a segment"),
        ("~/a/**b", "stars in a segment"),
        ("/", "root"),
        ("~/a\tb/", "tab"),
    ];
    for list in ["show", "write"] {
        let mut reasons: Vec<(&str, String)> = Vec::new();
        for (form, fault) in bad {
            for line in [form.to_owned(), format!("!{form}")] {
                // JSON and a TOML string write a tab in the same way.
                let quoted = serde_json::to_string(&line).expect("a string");
                let lists = format!("{list} = [{quoted}]\n");
                let own = format!("[jail]\n{lists}");
                fx.catalog(
                    "tools/demo",
                    &format!("description = \"A tool\"\nkind = \"tool\"\n{lists}"),
                );
                for config in [own.as_str(), "tools = [\"demo\"]\n"] {
                    fx.config(config);
                    let case = format!("{line:?} in {list}, {config:?}");
                    let outcome = fx.jail(&foo, "touch ran").go();
                    assert!(!foo.join("ran").exists(), "{case}: the command ran");
                    let outcome = outcome.exits(78);
                    let shown = [line.as_str(), quoted.trim_matches('"')];
                    let named = shown.iter().find(|text| outcome.stderr.contains(**text));
                    let named = named.unwrap_or_else(|| panic!("{case}: no line: {outcome:#?}"));
                    if config == own && !line.starts_with('!') {
                        let reason = outcome.stderr.replace(named, "");
                        if reasons.iter().all(|(other, _)| *other != fault) {
                            reasons.push((fault, reason));
                        }
                    }
                    // The message shows both correct forms.
                    if fault == "no start" {
                        let start = if line.starts_with('!') { "!" } else { "" };
                        let forms = ["~", "**"].map(|way| format!("{start}{way}/{form}"));
                        outcome.stderr_says(&forms.each_ref().map(String::as_str));
                    }
                }
            }
        }
        // The specification gives no words for a reason. These lines have different
        // faults, so one text for two of them names none.
        let faults = [
            "no start",
            "empty segment",
            "two dots",
            "stars in a segment",
        ];
        reasons.retain(|(fault, _)| faults.contains(fault));
        assert_eq!(reasons.len(), faults.len());
        for (index, (fault, reason)) in reasons.iter().enumerate() {
            let same = reasons[..index].iter().find(|(_, other)| other == reason);
            assert_eq!(same, None, "{fault} has no reason of its own");
        }
    }
}

/// VERIFIES write-set:git-hooks-stay-protected
#[test]
fn git_hooks_stay_protected() {
    let fx = Fixture::new();
    let start = fx.repository("~/Projects/a.ws/a");
    let other = fx.repository("~/Projects/b.ws");
    for repository in [&start, &other] {
        fx.mkdir(repository.join(".git/hooks"));
    }
    fx.config("[jail]\nwrite = [\"~/Projects/*.ws/\"]\n");

    let commands = [
        "echo x > .git/hooks/pre-commit",
        "git config user.name Mallory",
        "echo x > ~/Projects/b.ws/.git/hooks/pre-commit",
        "git -C ~/Projects/b.ws config user.name Mallory",
        "git commit -q --allow-empty -m 'still works'",
        "git -C ~/Projects/b.ws commit -q --allow-empty -m 'still works'",
    ];
    assert_eq!(
        fx.can(&start, &commands),
        [false, false, false, false, true, true]
    );
    assert_eq!(fx.git(&start, &["log", "-1", "--format=%s"]), "still works");

    // The normal work of git still passes.
    let (code, output) = fx.session(&start).run(
        "set -e; git gc --quiet; git worktree add -q -b one ../one; git worktree move ../one ../two
         test -e ../two/README.md; git worktree remove ../two; test ! -e ../two",
    );
    assert_eq!(code, 0, "{output}");

    // The program creates the folder of the hooks where it is missing.
    let without = [&start, &other];
    for repository in without {
        fs::remove_dir_all(repository.join(".git/hooks")).expect("no hooks");
    }
    let commands = [
        "mkdir -p .git/hooks; echo x > .git/hooks/pre-commit",
        "mkdir -p ~/Projects/b.ws/.git/hooks; echo x > ~/Projects/b.ws/.git/hooks/pre-commit",
        "git commit -q --allow-empty -m 'no hooks'",
    ];
    assert_eq!(fx.can(&start, &commands), [false, false, true]);
    for repository in without {
        assert!(repository.join(".git/hooks").is_dir());
        assert!(!repository.join(".git/hooks/pre-commit").exists());
    }

    // The session follows no link at one of these places: it shows nothing of
    // the target, and creates nothing there.
    let secret = fx.secret("linked");
    fx.write("~/private/key", &secret);
    let config = fx.read(other.join(".git/config"));
    fx.write(
        "~/private/config",
        &format!("{config}[demo]\n\tkey = {secret}\n"),
    );
    for (name, path, target, read) in [
        ("hooks", ".git/hooks", "~/private", "cat .git/hooks/key"),
        ("missing", ".git/hooks", "~/gone", "test -e .git/hooks"),
        (
            "config",
            ".git/config",
            "~/private/config",
            "cat .git/config",
        ),
    ] {
        let linked = fx.repository(&format!("~/Projects/{name}"));
        let _ = fs::remove_dir_all(linked.join(".git/hooks"));
        fx.link(fx.path(target), linked.join(path));
        assert_eq!(
            fx.can(&linked, &["echo a > a", read]),
            [true, false],
            "{name}"
        );
        let text = format!("{name}/{path}");
        fx.jail(&linked, "true").go().exits(0).stderr_says(&[&text]);
        assert!(!fx.exists("~/gone"), "a new folder at the target");
    }
}

/// VERIFIES write-set:protected-files-join-the-guard
#[test]
fn protected_files_join_the_guard() {
    let fx = Fixture::new();
    let foo = fx.repository("~/Projects/foo");
    for file in [
        ".envrc",
        ".demo/settings.json",
        ".bar/settings.json",
        ".bar/hooks/one",
        ".mine/settings.json",
        "open.txt",
    ] {
        fx.write(foo.join(file), "old\n");
    }
    fx.config("[jail]\nshow = [\"{bin}/\"]\nprotected_project_files = [\".envrc\", \"absent\"]\n");
    fx.catalog(
        "agents/demo",
        "description = \"A demo\"\ncommand = \"demo\"\nprotected_project_files = [\".demo/settings.json\"]\n",
    );
    fx.script(
        "bin/demo",
        "#!/bin/sh\nfor file in .demo/settings.json .bar/settings.json .bar/hooks/one .bar/hooks/new open.txt; do\n\
         (echo new > $file) 2>/dev/null && echo $file\ndone; true\n",
    );
    // Neither the command nor the configuration names this agent.
    fx.catalog(
        "agents/bar",
        "description = \"Another one\"\ncommand = \"bar\"\nprotected_project_files = [\".bar/settings.json\", \".bar/hooks\"]\n",
    );

    let commands = [
        "echo new > .envrc",
        "echo new > open.txt",
        "echo new > .demo/settings.json",
        "echo new > .bar/settings.json",
        "echo new > .bar/hooks/one",
        "echo new > .bar/hooks/new",
        // No file of the catalog lists this one.
        "echo new > .mine/settings.json",
    ];
    // Each file counts in each session, also for a plain command.
    let expected = [false, true, false, false, false, false, true];
    assert_eq!(fx.can(&foo, &commands), expected);
    let agent = fx.ab(&["run", "--", "demo"]).dir(&foo).go().exits(0);
    assert_eq!(agent.stdout, "open.txt\n");
    assert_eq!(fx.read(foo.join(".envrc")), "old\n");
    assert!(!foo.join("absent").exists(), "the project has a new file");

    // The missing file of this list brings no new file and no new folder.
    fx.config("[jail]\nprotected_project_files = [\".tool/settings.json\"]\n");
    let bar = fx.repository("~/Projects/bar");
    let half = fx.repository("~/Projects/half");
    fx.mkdir(half.join(".tool"));
    for (project, missing) in [(&bar, ".tool"), (&half, ".tool/settings.json")] {
        let mut session = fx.session(project);
        assert!(session.can("true"));
        assert!(!project.join(missing).exists(), "a new {missing}");
        drop(session);
        fx.jail(project, "true").go().exits(0);
        assert!(!project.join(missing).exists(), "a new {missing}, later");
    }

    // The session follows no link at a listed file, or at a folder above it.
    let secret = fx.secret("linked");
    fx.write("~/private/key", &secret);
    fx.write("~/private/settings.json", &secret);
    for (name, link, target) in [
        ("file", ".tool/settings.json", "~/private/key"),
        ("folder", ".tool", "~/private"),
    ] {
        let linked = fx.repository(&format!("~/Projects/{name}"));
        fx.link(fx.path(target), linked.join(link));
        let commands = ["echo a > a", "cat .tool/settings.json"];
        assert_eq!(fx.can(&linked, &commands), [true, false], "{name}");
        fx.jail(&linked, "true")
            .go()
            .exits(0)
            .stderr_says(&[&format!("{name}/.tool/settings.json")]);
    }
}

/// VERIFIES write-set:envrc-is-writable-by-default
#[test]
fn envrc_is_writable_by_default() {
    let fx = Fixture::new();
    let foo = fx.repository("~/Projects/foo");
    fx.write(foo.join(".envrc"), "export OLD=1\n");

    fx.jail(&foo, "echo 'export NEW=1' > .envrc").go().exits(0);

    assert_eq!(fx.read(foo.join(".envrc")), "export NEW=1\n");
}

/// VERIFIES write-set:start-folder-is-inside-the-projects
#[test]
fn start_folder_is_inside_the_projects() {
    let fx = Fixture::new();
    let projects = fx.path("~/Projects");
    fx.repository("~/Projects/foo");
    fx.mkdir("~/Projects/open.ws");
    let open = fx.mkdir("~/open");
    let shown = fx.mkdir("~/shown");
    fx.config(
        r#"[jail]
show = ["~/shown/"]
write = ["~/open/", "~/Projects/*.ws/"]
"#,
    );

    // One message serves each start, with the folder and both next steps.
    let messages = [&fx.home, &fx.root.join("srv"), &"/tmp".into()].map(|outside| {
        let outcome = fx.jail(fx.mkdir(outside), RUNS).go().exits(70);
        let folder = outside.to_str().unwrap();
        let outcome = outcome.never_says(&[RAN]);
        let text = outcome.stderr_says(&[folder, "jail.projects"]).stderr;
        let opens = ["configuration", "jail.show", "jail.write"];
        assert!(opens.iter().any(|way| text.contains(way)), "{text}");
        text.replace(folder, "<folder>")
    });
    assert_eq!(messages[0], messages[1]);
    assert_eq!(messages[0], messages[2]);
    let commands = [
        "echo a > a",
        "mkdir new",
        "echo a > foo/a",
        "echo a > open.ws/a",
    ];
    assert_eq!(fx.can(&projects, &commands), [false, false, false, true]);
    assert_eq!(fx.can(&open, &["echo a > a"]), [true]);
    assert_eq!(fx.can(&shown, &["ls", "echo a > a"]), [true, false]);
}

/// VERIFIES write-set:git-folders-stay-inside-the-projects
#[test]
fn git_folders_stay_inside_the_projects() {
    let fx = Fixture::new();
    let foo = fx.repository("~/Projects/foo");
    fx.git(&foo, &["worktree", "add", "-q", "-b", "fix", "../foo@fix"]);
    let fix = fx.path("~/Projects/foo@fix");
    let outside = fx.repository("srv/other");
    fx.git(&outside, &["worktree", "add", "-q", "-b", "far", "../far"]);
    let git_file = format!("gitdir: {}/.git/worktrees/far\n", outside.display());
    fs::write(fix.join(".git"), git_file).expect("a changed git file");
    // A list shows the folder, so that only the write set can open it.
    fx.config("[jail]\nshow = [\"{root}/srv/\"]\n");

    let write = |path: &str| format!("echo a > {}/srv/{path}", fx.root.display());
    let commands = [
        write("other/a"),
        write("other/.git/a"),
        write("far/a"),
        "echo a > a".to_owned(),
    ];
    let commands = commands.each_ref().map(String::as_str);
    assert_eq!(fx.can(&fix, &commands), [false, false, false, true]);

    names_that_lead_outside_open_nothing();
}

/// Both sides name each other here, so only the place decides. A name can lead
/// outside with `..`, with a link on the way, or with a link at the end.
fn names_that_lead_outside_open_nothing() {
    let fx = Fixture::new();
    let foo = fx.repository("~/Projects/foo");
    let hub = fx.repository("~/hub");
    let add = |main: &Path, branch: &str, path: &str| {
        let path = fx.path(path).display().to_string();
        fx.git(main, &["worktree", "add", "-q", "-b", branch, &path]);
    };
    let projects = fx.path("~/Projects").display().to_string();
    let stays_closed = |start: &str, name: &str, place: &str| {
        let commands = [
            "echo a > a".to_owned(),
            format!("cat {place}/README.md"),
            format!("echo a > {place}/a"),
            format!("echo a > {place}/.git/a"),
        ];
        let can = fx.can(fx.path(start), &commands.each_ref().map(String::as_str));
        assert_eq!(can, [true, false, false, false], "{start}: {name}");
        assert!(!fx.exists(format!("{place}/a")), "{start}: {name}");
    };

    // The worktree entries of `foo` name folders outside.
    add(&foo, "private", "~/private");
    add(&foo, "sub", "~/private/sub");
    fx.link(fx.path("~/private"), "~/Projects/out");
    for (entry, name, place) in [
        ("private", "../private/.git", "~/private"),
        ("sub", "out/sub/.git", "~/private/sub"),
        ("private", "out/.git", "~/private"),
    ] {
        let file = foo.join(".git/worktrees").join(entry).join("gitdir");
        assert!(file.is_file(), "no {}", file.display());
        fx.write(file, &format!("{projects}/{name}\n"));
        stays_closed("~/Projects/foo", name, place);
    }

    // The `.git` file of a worktree names a git folder outside.
    add(&hub, "far", "~/Projects/far");
    fx.link(&hub, "~/Projects/way");
    fx.link(hub.join(".git/worktrees/far"), "~/Projects/end");
    for name in ["../hub/.git/worktrees/far", "way/.git/worktrees/far", "end"] {
        let text = format!("gitdir: {projects}/{name}\n");
        fx.write("~/Projects/far/.git", &text);
        stays_closed("~/Projects/far", name, "~/hub");
    }

    // The `commondir` of a worktree entry names it.
    add(&foo, "fix", "~/Projects/foo@fix");
    let name = "../hub/.git";
    fx.write(
        foo.join(".git/worktrees/foo@fix/commondir"),
        &format!("{projects}/{name}\n"),
    );
    stays_closed("~/Projects/foo@fix", name, "~/hub");
}
