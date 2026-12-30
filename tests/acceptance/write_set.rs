//! The tests of `SPEC-write-set.md`.

use std::fs::{self, Permissions};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;

use crate::config::changed_link_gives_no_variables;
use crate::support::Fixture;
use crate::support::fixture::{RAN, RUNS};
use crate::support::links::{LINKED_PROJECTS, LinkedProjects};
use crate::support::process::Session;

/// VERIFIES write-set:projects-are-read-only
/// VERIFIES jail:read-only-inside-writable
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

    projects_folder_behind_a_changeable_link_stops_the_start();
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

/// A listed folder behind a link stops the start where the session can change the
/// link, and in each session where the link is below another projects folder.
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
    // No session in `foo` can change this link.
    fx.link(fx.path("~/private"), "~/Projects/bar/ext");
    projects(&fx, "~/Projects/bar/ext", "");
    link_stops_the_start(&fx, &foo, &[], ["~/Projects/bar/ext", "~/private"]);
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

/// VERIFIES write-set:patterns-open-more-folders
/// VERIFIES jail:read-only-inside-writable
/// VERIFIES jail:links-stay-links
#[test]
fn line_through_a_linked_projects_folder_needs_a_link_that_stays() {
    for line in ["~/Projects/", "~/Projects/foo/"] {
        for changeable in [true, false] {
            let fx = Fixture::new();
            // An opened home folder with a login of git stops the start.
            fs::remove_file(fx.path("~/.config/git/credentials")).expect("no login of git");
            let real = fx.mkdir("disk/all").display().to_string();
            fs::remove_dir(fx.path("~/Projects")).expect("an empty folder");
            fx.link(&real, "~/Projects");
            let start = fx.repository("disk/all/start");
            let foo = fx.repository("disk/all/foo");
            let home = if changeable { "\"~/\", " } else { "" };
            fx.config(&format!(
                "[jail]\nprojects = [\"{real}\"]\nwrite = [{home}\"{line}\"]\n"
            ));

            let script = format!("{RUNS}; echo text > ~/Projects/foo/new");
            let outcome = fx.jail(&start, &script).go();

            let case = format!("{line}, {changeable}: {outcome:#?}");
            assert_eq!(outcome.code, if changeable { 78 } else { 0 }, "{case}");
            assert_eq!(foo.join("new").exists(), !changeable, "{case}");
            if changeable {
                // The line holds the name of the link too.
                let rest = outcome.stderr.replace(line, "");
                assert!(rest != outcome.stderr, "no line: {case}");
                assert!(rest.contains("/Projects"), "no link: {case}");
                let outcome = outcome.never_says(&[RAN]);
                outcome.stderr_says(&[&real, "part", "right place"]);
            }
        }
    }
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
    // This session gets no place beside `foo`, but the link is in the projects.
    projects(&fx, "~/Projects/ext", "");
    link_stops_the_start(&fx, &other, &[], ["~/Projects/ext", "~/private"]);
}

/// VERIFIES write-set:projects-are-read-only
/// VERIFIES jail:read-only-inside-writable
#[test]
fn projects_folder_behind_a_link_below_another_one_stops_the_start() {
    let fx = Fixture::new();
    let foo = fx.repository("~/Projects/foo");
    let bar = fx.repository("~/Projects/bar");
    fx.mkdir("~/data/sub");
    // No session in `foo` can change this link.
    fx.link(fx.path("~/data"), bar.join("deploy"));
    projects(&fx, "~/Projects/bar/deploy/sub", "");
    link_stops_the_start(&fx, &foo, &[], ["~/Projects/bar/deploy", "~/data"]);

    // A link above the first projects folder stops nothing.
    let fx = Fixture::new();
    fs::remove_dir(fx.path("~/Projects")).expect("an empty folder");
    let foo = fx.repository("disk/all/foo");
    fx.mkdir("disk/all/sub");
    fx.link(fx.path("disk/all"), "~/Projects");
    projects(&fx, "~/Projects/sub", "");
    fx.jail(&foo, RUNS).go().exits(0).says(&[RAN]);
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
    // Its `config` names a worktree, and no line on stderr says so.
    assert_eq!(named_on_stderr(&fx, &inner), [""; 0]);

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

    // The `commondir` of a worktree entry names it.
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

    // A protected folder wins over the start folder and over a more exact line.
    let foo = fx.repository("~/Projects/foo");
    let old = fx.mkdir("~/Projects/notes/old");
    let key = fx.write(foo.join("hooks/sub/a.key"), &fx.secret("key"));
    fx.config(
        "[jail]\nprotected = [\"~/Projects/notes/old/\", \"~/Projects/foo/hooks/\"]\n\
         write = [\"~/Projects/foo/hooks/sub/\"]\nshow = [\"!*.key\"]\n",
    );
    assert_eq!(fx.can(&notes, &commands), [true, false, false, false]);
    assert_eq!(fx.can(&old, &["true", "echo a > a"]), [true, false]);
    let commands = [
        "echo a > ~/Projects/foo/a",
        "echo a > a",
        "echo a > ../a",
        "grep -q . a.key",
    ];
    let sub = key.parent().expect("a folder");
    assert_eq!(fx.can(sub, &commands), [true, false, false, false]);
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

/// Requires that a line through the link stops the start in `foo`, except a line
/// that opens the path for writing. `opens` starts the list of `write`.
#[track_caller]
fn line_through_a_link_stops_the_start(fx: &Fixture, link: &str, opens: &str) {
    let foo = fx.path("~/Projects/foo");
    let real = fx.mkdir("data/ext");
    let file = fx.write(real.join("a/file"), "content\n");
    fx.link(&real, link);
    let path = format!("{link}/a/");
    for (list, line) in [
        ("show", path.clone()),
        ("show", format!("!{path}")),
        ("write", format!("!{path}")),
    ] {
        let lists = if list == "show" {
            format!("show = [\"{line}\"]\nwrite = [{opens}]")
        } else {
            format!("write = [{opens}\"{line}\"]")
        };
        fx.config(&format!("[jail]\n{lists}\n"));
        let outcome = fx.jail(&foo, RUNS).go().exits(78).never_says(&[RAN]);
        // The line holds the name of the link too.
        let rest = outcome.stderr.replace(&line, "");
        assert_ne!(rest, outcome.stderr, "no line {line}: {outcome:#?}");
        let place = real.display().to_string();
        for name in [&link[1..], &place] {
            assert!(rest.contains(name), "no {name}: {outcome:#?}");
        }
    }

    // A line that opens such a path opens nothing, and stops nothing.
    fx.config(&format!("[jail]\nwrite = [{opens}\"{path}\"]\n"));
    fx.jail(&foo, RUNS).go().exits(0).says(&[RAN]);
    let commands = [
        format!("echo x > {path}file"),
        format!("grep -q content {path}file"),
        format!("grep -q content {}", file.display()),
    ];
    let can = fx.can(&foo, &commands.each_ref().map(String::as_str));
    assert_eq!(can, [false; 3]);
    assert_eq!(fx.read(&file), "content\n");
}

/// VERIFIES write-set:sibling-worktree-can-be-created
/// VERIFIES write-set:patterns-open-more-folders
/// VERIFIES jail:read-only-inside-writable
#[test]
fn line_through_a_link_beside_the_project_stops_the_start() {
    let fx = Fixture::new();
    fx.repository("~/Projects/foo");
    line_through_a_link_stops_the_start(&fx, "~/Projects/ext", "");
}

/// VERIFIES write-set:session-writes-its-repository
/// VERIFIES jail:read-only-inside-writable
#[test]
fn line_through_a_link_in_a_worktree_stops_the_start() {
    let fx = Fixture::new();
    let foo = fx.repository("~/Projects/foo");
    fx.git(&foo, &["worktree", "add", "-q", "-b", "fix", "../foo@fix"]);
    line_through_a_link_stops_the_start(&fx, "~/Projects/foo@fix/ext", "");
}

/// VERIFIES write-set:patterns-open-more-folders
/// VERIFIES jail:read-only-inside-writable
#[test]
fn line_through_a_link_in_an_opened_neighbor_stops_the_start() {
    let fx = Fixture::new();
    fx.repository("~/Projects/foo");
    fx.mkdir("~/Projects/open.ws");
    let opens = "\"~/Projects/*.ws/\", ";
    line_through_a_link_stops_the_start(&fx, "~/Projects/open.ws/ext", opens);
}

/// VERIFIES write-set:patterns-open-more-folders
/// VERIFIES write-set:projects-are-read-only
/// VERIFIES write-set:git-hooks-stay-protected
#[test]
fn patterns_open_more_folders() {
    let fx = Fixture::new();
    let start = fx.repository("~/Projects/a.ws/a");
    for folder in [
        "b.ws",
        "deep/er/c.ws",
        "work/c.ws",
        "work/a1.ws",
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
        "echo a > ~/Projects/work/a1.ws/a",
        "echo a > ~/Projects/plain/a",
        "echo a > ~/Projects/node_modules/d.ws/a",
    ];
    assert_eq!(
        fx.can(&start, &commands),
        [true, true, true, false, false, false, false]
    );

    // A pattern matches no link, and finds nothing behind one.
    fx.mkdir("~/Projects/bar");
    fx.write("~/private/key", &fx.secret("private"));
    fx.link(fx.path("~/Projects/bar"), "~/Projects/evil.ws");
    fx.link(fx.path("~/private"), "~/Projects/a.ws/evil.ws");
    fx.link(fx.path("~/Projects/deep/er"), "~/Projects/way");
    fx.link(fx.path("~/Projects/deep/er"), "~/Projects/deep/way");
    fx.link(fx.path("~/Projects/deep"), "~/.tool");
    for (line, closed) in [
        ("~/Projects/**/*.ws/", "~/Projects/bar"),
        ("~/Projects/*/*.ws/", "~/Projects/deep/er/c.ws"),
        ("~/Projects/evil.ws/", "~/Projects/bar"),
        ("~/Projects/way/c.ws/", "~/Projects/deep/er/c.ws"),
        ("~/.tool/way/c.ws/", "~/Projects/deep/er/c.ws"),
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

    projects_folder_opens_only_by_its_own_line();
}

/// A line for the projects folder itself opens it from each start, and a line that
/// starts above it opens nothing there.
fn projects_folder_opens_only_by_its_own_line() {
    let repositories = ["foo", "group/deep", "bar", "far/away/repo"];
    // A start in the projects folder, and what closes a folder there: a line of
    // `write`, a protected folder, or a hidden one.
    for (start, line, list) in [
        ("foo", ", \"!~/Projects/closed/\"", ""),
        ("group/deep", "", "protected = [\"~/Projects/closed\"]"),
        ("notes", "", "show = [\"!~/Projects/closed/\"]"),
        ("", "", ""),
    ] {
        // A line of the user opens the folder, or one of a tool file.
        for (opens, tool) in [(false, false), (true, false), (true, true)] {
            let fx = Fixture::new();
            // An opened home folder with a login of git stops the start.
            fs::remove_file(fx.path("~/.config/git/credentials")).expect("no login of git");
            for name in repositories {
                let repository = fx.repository(&format!("~/Projects/{name}"));
                fx.mkdir(repository.join(".git/hooks"));
            }
            for folder in ["notes", "plain"] {
                fx.mkdir(format!("~/Projects/{folder}"));
            }
            // The projects folder is a repository itself in two of the starts.
            let itself = ["foo", ""].contains(&start);
            if itself {
                let repository = fx.repository("~/Projects");
                fx.mkdir(repository.join(".git/hooks"));
            }
            let key = format!("{}\n", fx.secret("key"));
            fx.write("~/Projects/closed/key", &key);
            let write = format!("write = [\"~/Projects/\"{line}]\n");
            let config = if tool {
                let text = format!("description = \"A tool\"\nkind = \"tool\"\n{write}");
                fx.catalog("tools/demo", &text);
                format!("tools = [\"demo\"]\n[jail]\n{list}\n")
            } else if opens {
                format!("[jail]\n{write}{list}\n")
            } else {
                "[jail]\nwrite = [\"~/\", \"~/*/\", \"~/**/bar/\"]\n".to_owned()
            };
            fx.config(&config);

            // Each file, and whether a command can write it. A session in a
            // repository can create an entry beside it.
            let mut files = vec![
                ("new".to_owned(), opens || start == "foo"),
                ("plain/new".to_owned(), opens),
                ("notes/new".to_owned(), opens || start == "notes"),
            ];
            if itself {
                files.push((".git/hooks/new".to_owned(), false));
                files.push((".git/config".to_owned(), false));
            }
            for name in repositories {
                files.push((format!("{name}/new"), opens || start == name));
                files.push((format!("{name}/.git/hooks/new"), false));
                files.push((format!("{name}/.git/config"), false));
            }
            let mut commands: Vec<String> = files
                .iter()
                .map(|(file, _)| format!("echo '# text' >> ~/Projects/{file}"))
                .collect();
            commands.push("echo text > ~/Projects/closed/new".to_owned());
            commands.push("grep -q planted- ~/Projects/closed/key".to_owned());
            commands.push("echo text > ~/new".to_owned());
            let commands: Vec<&str> = commands.iter().map(String::as_str).collect();
            let can = fx.can(fx.path("~/Projects").join(start), &commands);

            let case = format!("start {start:?}, {config}");
            for ((file, writes), can) in files.iter().zip(&can) {
                assert_eq!(can, writes, "{case}: {file}");
            }
            let free = opens && start.is_empty();
            assert_eq!(fx.exists("~/Projects/closed/new"), free, "{case}");
            let hidden = opens && start == "notes";
            assert_eq!(can[files.len() + 1], !hidden, "{case}: the key");
            assert_eq!(fx.exists("~/new"), !opens, "{case}");
        }
    }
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
        ("*.k[ey", "open bracket"),
        ("*[z-a]", "open bracket"),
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
                    } else if fault == "open bracket" {
                        outcome.stderr_says(&["\\["]);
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
            "open bracket",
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
    let bar = fx.repository("~/Projects/bar");
    for repository in [&start, &other, &bar] {
        fx.mkdir(repository.join(".git/hooks"));
    }
    // The last line opens only the git folder of its repository.
    fx.config("[jail]\nwrite = [\"~/Projects/*.ws/\", \"~/Projects/bar/.git/\"]\n");

    let commands = [
        "echo x > .git/hooks/pre-commit",
        "git config user.name Mallory",
        "echo x > ~/Projects/b.ws/.git/hooks/pre-commit",
        "git -C ~/Projects/b.ws config user.name Mallory",
        "echo x > ~/Projects/bar/.git/hooks/pre-commit",
        "echo x > ~/Projects/bar/b",
        "git commit -q --allow-empty -m 'still works'",
        "git -C ~/Projects/b.ws commit -q --allow-empty -m 'still works'",
    ];
    assert_eq!(
        fx.can(&start, &commands),
        [false, false, false, false, false, false, true, true]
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

    // The program looks for no file of a bare repository with no linked worktree.
    let alone = fx.mkdir("~/Projects/c.ws");
    fx.git(&alone, &["init", "--quiet", "--bare"]);
    let commands = [
        "mkdir -p ~/Projects/c.ws/hooks; echo text > ~/Projects/c.ws/hooks/new",
        "echo '# text' >> ~/Projects/c.ws/config",
    ];
    assert_eq!(fx.can(&start, &commands), [true, true]);
    for name in ["commondir", "config.worktree"] {
        assert!(!alone.join(name).exists(), "a new {name}");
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
        (
            "worktree",
            ".git/config.worktree",
            "~/private/key",
            "cat .git/config.worktree",
        ),
        (
            "nothing",
            ".git/config.worktree",
            "~/gone",
            "test -e .git/config.worktree",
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
        assert!(!fx.exists("~/gone"), "a new path at the target");
        let made = linked.join(".git/commondir").exists();
        assert_eq!(made, name != "config", "{name}");
    }

    // The start goes on where `config` allows no `commondir`, and names the line.
    let seventh = bare_minimum(&fx, "~/Projects/seventh");
    let number = branch_with_a_bracket(&fx, &seventh);
    let eighth = bare_minimum(&fx, "~/Projects/eighth");
    fx.write(eighth.join(".git/more"), "[demo]\n\tkey = text\n");
    fx.git(&eighth, &["config", "include.path", "more"]);
    let last = fx.read(eighth.join(".git/config")).lines().count();
    for (repository, name, numbers) in [
        (seventh, "/Projects/seventh", [number, number]),
        (eighth, "/Projects/eighth", [last - 1, last]),
    ] {
        one_line_names(&fx, &named_on_stderr(&fx, &repository), name, &numbers);
        assert!(!repository.join(".git/commondir").exists(), "{name}");
    }
}

/// The files that a start creates in a git folder.
const CREATED: [&str; 3] = ["hooks", "config.worktree", "commondir"];

/// A repository with none of the files that a start creates.
fn bare_minimum(fx: &Fixture, path: &str) -> PathBuf {
    let repository = fx.repository(path);
    let _ = fs::remove_dir_all(repository.join(".git/hooks"));
    repository
}

/// A bare repository beside its linked worktree, with none of these files.
fn bare_with_worktree(fx: &Fixture, name: &str) -> (PathBuf, PathBuf) {
    let source = fx.path("~/source");
    if !source.exists() {
        fx.repository("~/source");
    }
    let source = source.display().to_string();
    let bare = fx.path(format!("~/Projects/{name}.git"));
    let text = bare.display().to_string();
    fx.git(&fx.home, &["clone", "--quiet", "--bare", &source, &text]);
    let tree = fx.path(format!("~/Projects/{name}"));
    let place = tree.display().to_string();
    fx.git(&bare, &["worktree", "add", "-q", "-b", "side", &place]);
    let _ = fs::remove_dir_all(bare.join("hooks"));
    (bare, tree)
}

/// Requires that the start stops with this code and names the texts, that no
/// command runs, and that nothing changes in any project.
#[track_caller]
fn stops_and_changes_nothing(fx: &Fixture, start: &Path, code: i32, texts: &[&str]) -> String {
    let state = || {
        let mut state = fx.home_state();
        state.retain(|path, _| path.starts_with(fx.path("~/Projects")));
        state
    };
    let before = state();
    let outcome = fx.jail(start, RUNS).go().exits(code).never_says(&[RAN]);
    let outcome = outcome.stderr_says(texts);
    assert!(state() == before, "a project changed: {outcome:#?}");
    outcome.stderr
}

/// Requires the message on a `commondir` that has to go.
#[track_caller]
fn says_to_delete(text: &str) {
    let text = text.to_lowercase();
    let says = ["delete", "remove"].iter().any(|word| text.contains(word));
    assert!(says, "no word on the way out: {text}");
}

/// Whether a text names the number of a line as a word of its own, outside of
/// the paths of the test.
fn names_a_line(fx: &Fixture, text: &str, lines: &[usize]) -> bool {
    text.replace(&fx.root.display().to_string(), "")
        .split(|sign: char| !sign.is_ascii_alphanumeric())
        .any(|word| lines.iter().any(|line| word == line.to_string()))
}

/// VERIFIES write-set:git-hooks-stay-protected
#[test]
fn missing_files_of_a_repository_come_and_stay_closed() {
    let fx = Fixture::new();
    let first = bare_minimum(&fx, "~/Projects/first");
    let config = fx.read(first.join(".git/config"));
    fx.write(first.join(".git/config"), &format!("{config}# a comment\n"));
    let (bare, tree) = bare_with_worktree(&fx, "w");

    // Two sessions start at once, and work one after the other.
    let start = || fx.ab(&["run", "--", "sh"]).dir(&first).command();
    let commands = [start(), start()];
    let sessions = thread::scope(|scope| {
        let starts = commands.map(|command| scope.spawn(|| Session::start(command)));
        starts.map(|start| start.join().expect("the session starts"))
    });
    for (number, mut session) in sessions.into_iter().enumerate() {
        for name in ["config", "config.worktree", "commondir"] {
            for way in [
                format!("echo '# text' >> .git/{name}"),
                format!("mv --no-copy -T .git/{name} .git/moved"),
                format!("rm -f .git/{name}"),
                format!("echo > .git/new && mv --no-copy -fT .git/new .git/{name}"),
            ] {
                assert!(!session.can(&way), "a command passed: {way}");
            }
        }
        for way in [
            "echo text > .git/hooks/pre-commit",
            "mv --no-copy -T .git/hooks .git/moved",
        ] {
            assert!(!session.can(way), "a command passed: {way}");
        }
        fx.stays_in_place(&mut session, first.join(".git"));
        let commit = format!("git commit -q --allow-empty -m 'change {number}'");
        assert_eq!(session.run(&commit), (0, String::new()));
    }
    assert_eq!(fx.git(&first, &["log", "-1", "--format=%s"]), "change 1");

    let folder = bare.display();
    let commands = [
        format!("mkdir -p {folder}/hooks; echo text > {folder}/hooks/pre-commit"),
        format!("echo '# text' >> {folder}/config.worktree"),
        format!("mv --no-copy -T {folder} {folder}.moved"),
        "git commit -q --allow-empty -m 'a change'".to_owned(),
    ];
    let can = fx.can(&tree, &commands.each_ref().map(String::as_str));
    assert_eq!(can, [false, false, false, true]);

    // What stays on the host has the mode of a normal file.
    let git = first.join(".git");
    let mode = |path: &Path| path.metadata().expect("a file").permissions().mode();
    let normal = mode(&fx.write("normal", ""));
    for folder in [&git, &bare] {
        assert!(folder.join("hooks").is_dir());
        assert!(!folder.join("hooks/pre-commit").exists());
        assert_eq!(fx.read(folder.join("config.worktree")), "");
        assert_eq!(mode(&folder.join("config.worktree")), normal);
    }
    assert_eq!(fx.read(git.join("commondir")), "./\n");
    assert_eq!(mode(&git.join("commondir")), normal);
    assert!(!fx.exists(bare.join("commondir")), "a new commondir");
}

/// VERIFIES write-set:git-hooks-stay-protected
#[test]
fn wrong_commondir_stops_each_start() {
    let fx = Fixture::new();
    let first = bare_minimum(&fx, "~/Projects/first");
    let right = fx.write("right", "./\n");
    let named = format!("{}\n", first.join(".git").display());
    let wrong = ["", ".", "./", "./\n\n", "..\n", &named].map(Some);
    for (number, text) in wrong.into_iter().chain([None; 3]).enumerate() {
        let repository = bare_minimum(&fx, &format!("~/Projects/r{number}"));
        let file = repository.join(".git/commondir");
        match (text, number) {
            (Some(text), _) => drop(fx.write(&file, text)),
            (None, 6) => drop(fx.link(&right, &file)),
            (None, 7) => drop(fx.link(fx.path("gone"), &file)),
            _ => drop(fx.mkdir(&file)),
        }
        let path = format!("/r{number}/.git/commondir");
        says_to_delete(&stops_and_changes_nothing(&fx, &repository, 78, &[&path]));
        // The session starts in another project, which has no file yet.
        fx.config(&format!("[jail]\nwrite = [\"~/Projects/r{number}/\"]\n"));
        stops_and_changes_nothing(&fx, &first, 78, &[&path]);
        fx.config("");
    }
    assert!(!fx.exists("gone"), "a new file at the target");
}

/// VERIFIES write-set:git-hooks-stay-protected
#[test]
fn form_of_the_configuration_decides_on_a_commondir() {
    const START: &str = "[core]\n\trepositoryformatversion = 0\n";
    let fx = Fixture::new();
    // The end of the configuration, and the lines that can be the reason. A form
    // with no such line allows the file.
    let forms: [(&str, String, &[usize]); 28] = [
        ("as git writes it", format!("{START}\tbare = false\n"), &[]),
        ("no core.bare", START.to_owned(), &[]),
        (
            "a comment",
            format!("# one\n; two\n\n{START}\t# three\n"),
            &[],
        ),
        (
            "an indent",
            format!("{START}    bare = false\n\n  [demo]\nkey = text # one\n"),
            &[],
        ),
        (
            "capitals",
            "[Core]\n\tBare = false\n[extensions]\n\tworktreeConfig = true\n".to_owned(),
            &[],
        ),
        (
            "another bare",
            format!("{START}[demo]\n\tbare = true\n"),
            &[4],
        ),
        (
            "another worktree",
            format!("{START}[demo]\n\tworktree = ..\n"),
            &[4],
        ),
        (
            "a comment behind a header",
            "[core] # one\n\tbare = false\n".to_owned(),
            &[1],
        ),
        (
            "a comment behind a value",
            format!("{START}\tbare = false ; one\n"),
            &[3],
        ),
        (
            "a comment with a last \\",
            format!("{START}# one \\\n\tbare = false\n"),
            &[3, 4],
        ),
        ("no key", format!("{START}= text\n"), &[3]),
        (
            "a ] in a name",
            format!("{START}[branch \"a]b\"]\n\tremote = origin\n"),
            &[3],
        ),
        ("Bare = true", format!("{START}\tBare = true\n"), &[3]),
        ("CORE", "[CORE]\n\tbare = true\n".to_owned(), &[2]),
        ("TRUE", format!("{START}\tbare = TRUE\n"), &[3]),
        ("no value", format!("{START}\tbare\n"), &[3]),
        ("bare = no", format!("{START}\tbare = no\n"), &[3]),
        ("bare = 0", format!("{START}\tbare = 0\n"), &[3]),
        (
            "a later one",
            format!("{START}\tbare = false\n[demo]\n\ta = b\n[core]\n\tbare = no\n"),
            &[7],
        ),
        ("two lines", format!("{START}\tbare = fal\\\nse\n"), &[3, 4]),
        (
            "two lines of another key",
            format!("{START}[demo]\n\tkey = one \\\ntwo\n"),
            &[4, 5],
        ),
        (
            "a hidden key",
            format!("{START}[demo]\n\tkey = one \\\n[core]\n\tbare = no\n"),
            &[4, 5, 6],
        ),
        ("a mark", "\u{feff}[core]\n\tbare = no\n".to_owned(), &[2]),
        (
            "a mark and a tree",
            "\u{feff}[core]\n\tworktree = ..\n".to_owned(),
            &[2],
        ),
        ("core.worktree", format!("{START}\tworktree = ..\n"), &[3]),
        ("workTree", format!("{START}      workTree=..\n"), &[3]),
        (
            "include",
            format!("{START}[include]\n\tpath = more\n"),
            &[3, 4],
        ),
        (
            "includeIf",
            format!("{START}[includeIf \"gitdir:/nowhere/\"]\n\tpath = more\n"),
            &[3, 4],
        ),
    ];
    for (number, (name, text, lines)) in forms.iter().enumerate() {
        // With one of these values, git takes the repository for a bare one.
        let (folder, start) = if ["Bare = true", "CORE", "TRUE", "no value"].contains(name) {
            bare_with_worktree(&fx, &format!("r{number}"))
        } else {
            let repository = bare_minimum(&fx, &format!("~/Projects/r{number}"));
            (repository.join(".git"), repository)
        };
        fx.write(folder.join("config"), text);
        fx.write(folder.join("more"), "[demo]\n\tkey = text\n");
        let file = folder.join("commondir");

        let started = fx.jail(&start, RUNS).go().exits(0);
        assert_eq!(started.stdout, format!("{RAN}\n"), "{name}");
        assert!(folder.join("config.worktree").is_file(), "{name}");
        assert_eq!(file.exists(), lines.is_empty(), "{name}");
        // The start names the reason, except for a plain `bare = true`.
        let plain = ["Bare = true", "CORE", "another bare"].contains(name);
        let told = names_a_line(&fx, &started.stderr, lines);
        assert_eq!(
            told,
            !lines.is_empty() && !plain,
            "{name}: {}",
            started.stderr
        );

        fx.write(&file, "./\n");
        if lines.is_empty() {
            fx.jail(&start, RUNS).go().exits(0);
            continue;
        }
        let names = [&file, &folder.join("config")].map(|path| path.display().to_string());
        let names = names
            .each_ref()
            .map(|name| name.split_once("/Projects").expect("it").1);
        let text = stops_and_changes_nothing(&fx, &start, 78, &names);
        says_to_delete(&text);
        assert!(names_a_line(&fx, &text, lines), "{name}: no line: {text}");
    }
}

/// Makes the branch `a]pelican` in a repository, and returns the line of its
/// name in `config`, where git writes it.
fn branch_with_a_bracket(fx: &Fixture, repository: &Path) -> usize {
    let from = fx.git(repository, &["symbolic-ref", "--short", "HEAD"]);
    fx.git(repository, &["branch", "-q", "--track", "a]pelican", &from]);
    let folder = fx.git(repository, &["rev-parse", "--absolute-git-dir"]);
    let config = fx.read(Path::new(&folder).join("config"));
    let line = config.lines().position(|line| line.contains("pelican"));
    line.expect("the branch") + 1
}

/// The lines on stderr of a start that name a repository.
#[track_caller]
fn named_on_stderr(fx: &Fixture, start: &Path) -> Vec<String> {
    let outcome = fx.jail(start, RUNS).go().exits(0).never_says(&["pelican"]);
    assert_eq!(outcome.stdout, format!("{RAN}\n"));
    let lines = outcome.stderr.lines();
    let lines = lines.filter(|line| line.contains("/Projects/"));
    lines.map(str::to_owned).collect()
}

/// Requires one line that names the repository, its `config`, and a line of it.
#[track_caller]
fn one_line_names(fx: &Fixture, lines: &[String], repository: &str, numbers: &[usize]) {
    let [line] = lines else {
        panic!("not one line: {lines:?}")
    };
    assert!(
        line.contains(repository) && line.contains("config"),
        "{line}"
    );
    assert!(names_a_line(fx, line, numbers), "no {numbers:?}: {line}");
}

/// VERIFIES write-set:git-hooks-stay-protected
#[test]
fn one_line_names_the_first_repository_without_a_commondir() {
    let fx = Fixture::new();
    let numbers = ["a", "b", "c"].map(|name| {
        let repository = bare_minimum(&fx, &format!("~/Projects/{name}"));
        branch_with_a_bracket(&fx, &repository)
    });
    fx.config("[jail]\nwrite = [\"~/Projects/b/\", \"~/Projects/c/\"]\n");
    let lines = named_on_stderr(&fx, &fx.path("~/Projects/a"));
    one_line_names(&fx, &lines, "/Projects/a", &numbers[..1]);
    // The number of the others.
    one_line_names(&fx, &lines, "/Projects/a", &[2]);
    fx.config("");

    // A bare repository is no reason for a line, and a second cause is one.
    let (bare, tree) = bare_with_worktree(&fx, "w");
    assert_eq!(named_on_stderr(&fx, &tree), [""; 0]);
    let number = branch_with_a_bracket(&fx, &bare);
    one_line_names(
        &fx,
        &named_on_stderr(&fx, &tree),
        "/Projects/w.git",
        &[number],
    );
}

/// VERIFIES write-set:git-hooks-stay-protected
/// VERIFIES jail:failed-start-runs-nothing
#[test]
fn file_that_cannot_come_stops_the_start() {
    let fx = Fixture::new();
    for missing in CREATED {
        let repository = bare_minimum(&fx, &format!("~/Projects/{missing}"));
        let git = repository.join(".git");
        for (name, text) in [("config.worktree", ""), ("commondir", "./\n")] {
            if name != missing {
                fx.write(git.join(name), text);
            }
        }
        if missing != "hooks" {
            fx.mkdir(git.join("hooks"));
        }
        fs::set_permissions(&git, Permissions::from_mode(0o500)).expect("a mode");
        let outcome = fx.jail(&repository, RUNS).go();
        fs::set_permissions(&git, Permissions::from_mode(0o700)).expect("a mode");
        let path = format!("/{missing}/.git/{missing}");
        outcome.exits(70).never_says(&[RAN]).stderr_says(&[&path]);
        assert!(!fx.exists(git.join(missing)), "a new {missing}");
    }

    // The start stops for a reason that the program can find before.
    let repository = bare_minimum(&fx, "~/Projects/foo");
    fx.mkdir("~/private");
    fx.link(fx.path("~/private"), repository.join("deploy"));
    for (lines, code, name) in [
        ("write = [\"~/none/\"]", 70, "/none"),
        ("show = [\"~/Projects/foo/deploy/a\"]", 78, "/foo/deploy"),
    ] {
        fx.config(&format!("[jail]\n{lines}\n"));
        stops_and_changes_nothing(&fx, &repository, code, &[name]);
    }
}

/// VERIFIES write-set:git-hooks-stay-protected
#[test]
fn git_folder_opens_nothing_that_a_line_closes() {
    let fx = Fixture::new();
    let foo = fx.repository("~/Projects/foo");
    let git = foo.join(".git");
    fx.mkdir(git.join("hooks"));
    fx.mkdir(git.join("kept"));
    fx.write(git.join("a.key"), &fx.secret("key"));
    let commands = [
        "echo a > a",
        "echo a > .git/new",
        "echo a > .git/kept/new",
        "grep -q planted- .git/a.key",
    ];
    for (lines, can) in [
        ("", [true, true, true, true]),
        (
            "write = [\"!~/Projects/foo/.git/\"]",
            [true, false, false, true],
        ),
        (
            "protected = [\"~/Projects/foo/.git/\"]",
            [true, false, false, true],
        ),
        (
            "write = [\"!~/Projects/foo/.git/kept/\"]",
            [true, true, false, true],
        ),
        ("show = [\"!*.key\"]", [true, true, true, false]),
    ] {
        fx.config(&format!("[jail]\n{lines}\n"));
        assert_eq!(fx.can(&foo, &commands), can, "{lines}");
    }
}

/// VERIFIES write-set:git-hooks-stay-protected
#[test]
fn two_first_starts_at_once_accept_each_other() {
    // Each start waits at its first call of `bwrap` for the other one, so that both
    // go on at the same moment. The program gives `bwrap` no variable, so each
    // start has a script of its own.
    const GATE: &str = "#!/bin/sh
PATH='@path@'; : > '@own@'; count=0
while ! [ -e '@other@' ]; do
    [ $count -lt 400 ] || { : > '@own@-alone'; exit 1; }
    count=$((count + 1)); sleep 0.01
done
exec bwrap \"$@\"\n";
    let fx = Fixture::new();
    for number in 0..10 {
        let repository = bare_minimum(&fx, &format!("~/Projects/r{number}"));
        let gate = |turn: &str| fx.path(format!("gate-{number}-{turn}"));
        let start = |own: &str, other: &str| {
            let script = GATE
                .replace("@path@", &fx.search_path())
                .replace("@own@", &gate(own).display().to_string())
                .replace("@other@", &gate(other).display().to_string());
            let folder = format!("bin-{number}-{own}");
            fx.script(format!("{folder}/bwrap"), &script);
            let path = format!("{}:{}", fx.path(folder).display(), fx.search_path());
            fx.jail(&repository, RUNS).env("PATH", path).command()
        };
        let run = |mut command: Command| command.output().expect("the program runs");
        let [one, two] = [start("1", "2"), start("2", "1")];
        let outputs = thread::scope(|scope| {
            let other = scope.spawn(|| run(two));
            [run(one), other.join().expect("the other start")]
        });
        for turn in ["1", "2"] {
            assert!(
                gate(turn).exists(),
                "{number}: start {turn} called no bwrap"
            );
            let alone = gate(&format!("{turn}-alone")).exists();
            assert!(
                !alone,
                "{number}: the other start did not come to start {turn}: {outputs:#?}"
            );
        }
        for output in outputs {
            assert_eq!(output.status.code(), Some(0), "{number}: {output:?}");
            let text = String::from_utf8_lossy(&output.stderr);
            assert!(!text.contains("commondir"), "{number}: {text}");
        }
        assert_eq!(fx.read(repository.join(".git/commondir")), "./\n");
        assert_eq!(fx.read(repository.join(".git/config.worktree")), "");
    }
}

/// VERIFIES write-set:git-hooks-stay-protected
#[test]
fn git_hooks_stay_protected_in_each_main_checkout() {
    let fx = Fixture::new();
    let foo = fx.repository("~/Projects/foo");
    fx.git(&foo, &["worktree", "add", "-q", "-b", "fix", "../foo@fix"]);
    let source = foo.display().to_string();
    let bare = fx.mkdir("~/Projects/h");
    fx.git(&bare, &["clone", "-q", "--bare", &source, ".bare"]);
    fx.write(bare.join(".git"), "gitdir: ./.bare\n");
    fx.git(&bare, &["worktree", "add", "-q", "-b", "inner", "main"]);
    let shared = fx.mkdir("~/Projects/shared.git");
    fx.git(&shared, &["clone", "-q", "--bare", &source, "."]);
    fx.git(&shared, &["worktree", "add", "-q", "-b", "inner", "../w"]);
    for path in ["target/foo", "b.ws/b", "b.ws/group/c"] {
        fx.repository(&format!("~/Projects/{path}"));
    }
    fx.config("[jail]\nwrite = [\"~/Projects/*.ws/\"]\n");

    // The start folder, a checkout for a commit, and the git folder with the
    // settings and the hooks. The `.git` of the first four starts is a file.
    for (start, tree, folder) in [
        ("foo@fix", "foo@fix", "foo/.git"),
        ("h", "h/main", "h/.bare"),
        ("h/main", "h/main", "h/.bare"),
        ("w", "w", "shared.git"),
        ("target/foo", "target/foo", "target/foo/.git"),
        // A line opens a folder above these two.
        ("foo", "b.ws/b", "b.ws/b/.git"),
        ("foo", "b.ws/group/c", "b.ws/group/c/.git"),
    ] {
        let folder = format!("~/Projects/{folder}");
        let settings = format!("{folder}/config");
        let hooks = fx.path(format!("{folder}/hooks"));
        let before = fx.read(&settings);
        for missing in [false, true] {
            let _ = fs::remove_dir_all(&hooks);
            if !missing {
                fx.mkdir(&hooks);
            }
            let commands = [
                format!("git -C ~/Projects/{tree} commit -q --allow-empty -m 'still works'"),
                format!("git -C ~/Projects/{tree} config core.worktree ~/Projects/bar"),
                format!("printf '[core]\\n\\tworktree = ../bar\\n' >> {settings}"),
                format!(
                    "cp {settings} {settings}.new && mv --no-copy -f {settings}.new {settings}"
                ),
                format!("mkdir -p {folder}/hooks; echo x > {folder}/hooks/pre-commit"),
            ];
            let place = fx.path("~/Projects").join(start);
            let can = fx.can(place, &commands.each_ref().map(String::as_str));
            let case = format!("{start}, {tree}, no hooks: {missing}");
            assert_eq!(can, [true, false, false, false, false], "{case}");
            assert_eq!(fx.read(&settings), before, "{case}");
            assert!(hooks.is_dir(), "{case}: no folder of the hooks");
            assert!(!hooks.join("pre-commit").exists(), "{case}: a new hook");
        }
    }
}

/// VERIFIES write-set:git-hooks-stay-protected
#[test]
fn git_hooks_of_a_neighbor_below_an_opened_folder_stay_protected() {
    let fx = Fixture::new();
    let start = fx.repository("~/Projects/g/deep");
    let git = fx.repository("~/Projects/g/bar").join(".git");
    fx.mkdir(git.join("hooks"));
    fx.config("[jail]\nwrite = [\"~/Projects/g/\"]\n");
    let commands = [
        "echo text > ../bar/.git/hooks/new",
        "echo '# text' >> ../bar/.git/config",
        "echo text > ../bar/new",
    ];
    assert_eq!(fx.can(&start, &commands), [false, false, true]);

    // A repository inside the checkout of the session counts only with such a line.
    let foo = fx.repository("~/Projects/foo");
    fx.git(&foo, &["worktree", "add", "-q", "-b", "fix", "../foo@fix"]);
    for inner in ["in", "sub/in"] {
        let inner = fx.repository(&format!("~/Projects/foo/{inner}"));
        fx.mkdir(inner.join(".git/hooks"));
    }
    let sub = "write = [\"~/Projects/foo/sub/\"]\n";
    let tool = format!("description = \"A tool\"\nkind = \"tool\"\n{sub}");
    fx.catalog("tools/demo", &tool);
    let inside = "[jail]\nwrite = [\"~/Projects/foo/in/\"]\n";
    for (start, config, inner) in [
        ("foo", inside, "in"),
        ("foo@fix", inside, "in"),
        ("foo", &format!("[jail]\n{sub}"), "sub/in"),
        ("foo", "tools = [\"demo\"]\n", "sub/in"),
        ("foo", "", "in"),
    ] {
        fx.config(config);
        let commands = [".git/hooks/new", ".git/config", "new"]
            .map(|file| format!("echo '# text' >> ~/Projects/foo/{inner}/{file}"));
        let commands = commands.each_ref().map(String::as_str);
        let can = fx.can(fx.path("~/Projects").join(start), &commands);
        let free = config.is_empty();
        assert_eq!(can, [free, free, true], "{start}, {config}");
    }
}

/// VERIFIES write-set:patterns-open-more-folders
/// VERIFIES write-set:projects-are-read-only
/// VERIFIES write-set:git-hooks-stay-protected
/// VERIFIES write-set:protected-files-join-the-guard
#[test]
fn catalog_entry_opens_projects_and_keeps_their_guard() {
    let fx = Fixture::new();
    // An opened home folder with a login of git stops the start.
    fs::remove_file(fx.path("~/.config/git/credentials")).expect("no login of git");
    let foo = fx.repository("~/Projects/foo");
    let checkouts = ["bar", "g/one", "g/two"];
    for name in checkouts {
        let checkout = fx.repository(&format!("~/Projects/{name}"));
        fx.mkdir(checkout.join(".git/hooks"));
        fx.write(checkout.join("listed"), "text\n");
    }
    fx.mkdir("~/Projects/plain");
    fx.mkdir("~/place");
    let bang = "write = [\"!~/Projects/g/one/\"]\n";
    let protected = "protected = [\"~/Projects/g/one\"]\n";
    // The entry, a line of the configuration, and what a session can write then.
    let cases: [(&str, &str, &str, &[&str]); 7] = [
        ("agents", "~/Projects/bar/", "", &["bar"]),
        ("agents", "~/Projects/g/", "", &["g/one", "g/two"]),
        ("tools", "~/Projects/bar/", "", &["bar"]),
        ("tools", "~/Projects/g/", "", &["g/one", "g/two"]),
        ("tools", "~/Projects/g/", bang, &["g/two"]),
        ("tools", "~/Projects/g/", protected, &["g/two"]),
        ("tools", "~/", "", &["~"]),
    ];
    for (kind, entry, line, open) in cases {
        // The file of the other kind opens nothing.
        for (name, field) in [("agents", "command"), ("tools", "kind")] {
            let list = if name == kind { entry } else { "~/state/" };
            fx.catalog(
                &format!("{name}/demo"),
                &format!("description = \"A file\"\n{field} = \"tool\"\nwrite = [\"{list}\"]\n"),
            );
        }
        fx.config(&format!(
            "tools = [\"demo\"]\n[jail]\nprotected_project_files = [\"listed\"]\n{line}"
        ));
        let mut files = vec![("~/place/new".to_owned(), open.contains(&"~"))];
        for name in checkouts.into_iter().chain(["plain"]) {
            files.push((format!("~/Projects/{name}/new"), open.contains(&name)));
        }
        for name in checkouts {
            for file in [".git/hooks/new", ".git/config", "listed"] {
                files.push((format!("~/Projects/{name}/{file}"), false));
            }
        }
        let commands: Vec<String> = files
            .iter()
            .map(|(file, _)| format!("echo '# text' >> {file}"))
            .collect();
        let commands: Vec<&str> = commands.iter().map(String::as_str).collect();
        let can = fx.can_with(&["--profile", "demo"], &foo, &commands);
        assert_eq!(can.len(), files.len());
        for ((file, writes), can) in files.iter().zip(can) {
            assert_eq!(can, *writes, "{file}: {kind}, {entry}, {line}");
        }
    }
}

/// VERIFIES write-set:patterns-open-more-folders
/// VERIFIES jail:missing-path-is-handled-by-its-kind
/// VERIFIES jail:links-stay-links
#[test]
fn catalog_entry_behind_a_link_in_the_projects_opens_and_creates_nothing() {
    // A session can change the link where a line of `jail.write` opens its folder.
    // An entry can also reach the link through another one outside the projects.
    let line = "[jail]\nwrite = [\"~/Projects/links/\"]\n";
    let links = "~/Projects/links";
    for (base, line) in [(links, ""), (links, line), ("~/.tool", "")] {
        for entry in [
            "out/",
            "out/state/",
            "out/deep/state/",
            "out/log",
            "gone/",
            "gone/state/",
            "gone",
        ] {
            let fx = Fixture::new();
            let foo = fx.repository("~/Projects/foo");
            let old = fx.write("~/place/old", "old\n");
            let links = [("out", "~/place"), ("gone", "~/missing")]
                .map(|(name, target)| fx.link(fx.path(target), format!("~/Projects/links/{name}")));
            let targets = links.each_ref().map(|link| fs::read_link(link).ok());
            fx.mkdir("~/Projects/links/real");
            fx.link(fx.path("~/Projects/links"), "~/.tool");
            // The first two entries have no link in the projects on their way.
            fx.catalog(
                "tools/demo",
                &format!(
                    "description = \"A tool\"\nkind = \"tool\"\n\
                     write = [\"~/Projects/new/state/\", \"~/.tool/real/state/\", \"{base}/{entry}\"]\n"
                ),
            );
            fx.config(&format!("tools = [\"demo\"]\n{line}"));

            let path = format!("{base}/{entry}");
            let commands = [
                "echo text > ~/Projects/new/state/file",
                "echo text > ~/Projects/links/real/state/file",
                "echo text > ~/Projects/links/file",
                "cat ~/Projects/links/out/old",
                &format!("mkdir -p {path}; echo text > {path}; echo text > {path}/file"),
            ];
            let can = fx.can(&foo, &commands);

            let case = format!("{base}/{entry}, {line:?}");
            let expected = [true, true, !line.is_empty(), false];
            assert_eq!(can[..4], expected, "{case}");
            assert_eq!(fx.read("~/Projects/new/state/file"), "text\n", "{case}");
            // A write in the private home folder of the jail changes no host.
            assert_eq!(fx.read(&old), "old\n", "{case}");
            let place = fs::read_dir(fx.path("~/place")).expect("the folder");
            assert_eq!(place.count(), 1, "{case}: a new path behind the link");
            assert!(!fx.exists("~/missing"), "{case}: a new target");
            let after = links.each_ref().map(|link| fs::read_link(link).ok());
            assert_eq!(after, targets, "{case}: another link");
        }
    }
}

/// VERIFIES write-set:patterns-open-more-folders
/// VERIFIES jail:read-only-inside-writable
#[test]
fn folder_that_a_catalog_opens_in_the_projects_holds_its_closed_paths() {
    let fx = Fixture::new();
    let foo = fx.repository("~/Projects/foo");
    let key = format!("{}\n", fx.secret("key"));
    let key = fx.write("~/Projects/g/shut/deep/key", &key);
    let kept = fx.write("~/Projects/g/safe/deep/run/kept", "kept\n");
    fx.catalog(
        "tools/demo",
        "description = \"A tool\"\nkind = \"tool\"\nwrite = [\"~/Projects/g/\"]\n",
    );
    fx.config(
        "tools = [\"demo\"]\n[jail]\nshow = [\"!~/Projects/g/shut/deep/key\"]\n\
         protected = [\"~/Projects/g/safe/deep/run\"]\n",
    );
    let mut session = fx.session(&foo);
    for folder in ["shut/deep", "shut", "safe/deep", "safe"] {
        fx.stays_in_place(&mut session, format!("~/Projects/g/{folder}"));
    }
    let search = "grep -rls 'plante[d]-' ~/Projects/g || true";
    assert_eq!(session.run(search), (0, String::new()));
    assert!(!session.can("echo a > ~/Projects/g/safe/deep/run/kept"));
    assert_eq!(fx.read(&kept), "kept\n");
    assert!(key.exists(), "the key is not in its place");
}

/// VERIFIES write-set:projects-are-read-only
/// VERIFIES write-set:patterns-open-more-folders
/// VERIFIES write-set:git-hooks-stay-protected
/// VERIFIES write-set:protected-files-join-the-guard
#[test]
fn line_opens_the_projects_folders_that_it_names() {
    let fx = Fixture::new();
    // An opened folder with a login of git stops the start.
    fs::remove_file(fx.path("~/.config/git/credentials")).expect("no login of git");
    let foo = fx.repository("~/Projects/foo");
    // One projects folder is inside another, and one is a repository itself.
    let all = fx.repository("~/all");
    let bar = fx.repository("~/Projects/bar");
    for repository in [&all, &bar] {
        fx.mkdir(repository.join(".git/hooks"));
        fx.write(repository.join(".git/info/listed"), "text\n");
    }
    let below = fx.mkdir("~/all/below");
    for folder in ["~/Projects/sub", "~/Projects/b.ws", "~/place.ws"] {
        fx.mkdir(folder);
    }
    let lists = "projects = [\"~/Projects\", \"~/Projects/sub\", \"~/all\"]\n\
                 protected_project_files = [\".git/info/listed\"]";
    let nested = [("~/Projects/b.ws/new", true), ("~/Projects/sub/new", true)];
    // The part before the wildcard is above the projects.
    let above = [("~/Projects/b.ws/new", false), ("~/place.ws/new", true)];
    let itself = [
        ("~/all/new", true),
        ("~/all/.git/hooks/new", false),
        ("~/all/.git/config", false),
        ("~/all/.git/info/listed", false),
        ("~/all/.git/info/new", true),
    ];
    // Only the git folder is open, of a projects folder and of a normal checkout.
    let folder = [
        ("~/all/new", false),
        ("~/all/below/new", false),
        itself[1],
        itself[2],
        itself[3],
        itself[4],
    ];
    let normal = [
        ("~/Projects/b.ws/new", false),
        ("~/Projects/bar/.git/config", false),
        ("~/Projects/bar/.git/info/listed", false),
        ("~/Projects/bar/.git/info/new", true),
    ];
    for (line, start, files) in [
        ("~/Projects/", &foo, &nested[..]),
        ("~/*/", &foo, &above),
        ("~/**/*.ws/", &foo, &above),
        ("~/all/", &foo, &itself),
        ("~/all/", &below, &itself),
        ("~/all/.git/", &foo, &folder),
        ("~/Projects/bar/.git/", &foo, &normal),
    ] {
        fx.config(&format!("[jail]\n{lists}\nwrite = [\"{line}\"]\n"));
        let commands: Vec<String> = files
            .iter()
            .map(|(file, _)| format!("echo '# text' >> {file}"))
            .collect();
        let commands: Vec<&str> = commands.iter().map(String::as_str).collect();
        let expected: Vec<bool> = files.iter().map(|(_, writes)| *writes).collect();
        let can = fx.can(start, &commands);
        assert_eq!(can, expected, "{line} from {}", start.display());
    }
}

/// VERIFIES write-set:protected-files-join-the-guard
#[test]
fn protected_files_count_in_each_main_checkout() {
    let fx = Fixture::new();
    let foo = fx.repository("~/Projects/foo");
    fx.git(&foo, &["worktree", "add", "-q", "-b", "fix", "../foo@fix"]);
    let open = fx.repository("~/Projects/open.ws");
    for checkout in [&foo, &open] {
        fx.write(checkout.join(".tool/settings.json"), "old\n");
    }
    fx.config(
        "[jail]\nwrite = [\"~/Projects/*.ws/\"]\n\
         protected_project_files = [\".tool/settings.json\"]\n",
    );

    // The session starts in neither of the two main checkouts.
    let commands = [
        "echo new > ../foo/.tool/other",
        "echo new > ../foo/.tool/settings.json",
        "echo new > ../open.ws/.tool/other",
        "echo new > ../open.ws/.tool/settings.json",
    ];
    let can = fx.can(fx.path("~/Projects/foo@fix"), &commands);
    assert_eq!(can, [true, false, true, false]);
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
    let shut = fx.mkdir("~/shown/shut");
    fx.config(
        r#"[jail]
show = ["~/shown/", "!~/shown/shut/"]
write = ["~/open/", "~/Projects/*.ws/"]
"#,
    );

    // One message serves each start, with the folder and both next steps.
    let srv = fx.root.join("srv");
    let messages = [&fx.home, &srv, &"/tmp".into(), &shut].map(|outside| {
        let outcome = fx.jail(fx.mkdir(outside), RUNS).go().exits(70);
        let folder = outside.to_str().unwrap();
        let outcome = outcome.never_says(&[RAN]);
        let text = outcome.stderr_says(&[folder, "jail.projects"]).stderr;
        let opens = ["configuration", "jail.show", "jail.write"];
        assert!(opens.iter().any(|way| text.contains(way)), "{text}");
        text.replace(folder, "<folder>")
    });
    for other in &messages[1..] {
        assert_eq!(&messages[0], other);
    }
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
