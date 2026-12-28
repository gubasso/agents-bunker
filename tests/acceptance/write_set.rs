//! The tests of `SPEC-write-set.md`.

use std::fs;

use crate::support::Fixture;
use crate::support::fixture::{RAN, RUNS};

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

/// VERIFIES write-set:session-writes-its-repository
#[test]
fn session_writes_its_repository() {
    let fx = Fixture::new();
    let foo = fx.repository("~/Projects/foo");
    let fix = fx.path("~/Projects/foo@fix");
    fx.git(&foo, &["worktree", "add", "-q", "-b", "fix", "../foo@fix"]);
    // A worktree in another folder of the projects belongs to the set too.
    fx.mkdir("~/Projects/trees");
    fx.git(
        &foo,
        &["worktree", "add", "-q", "-b", "far", "../trees/far"],
    );

    let commands = [
        "echo change > change && git add change && git commit -q -m 'a change'",
        "echo change > ../foo/change",
        "echo change > ../trees/far/change",
    ];
    assert_eq!(fx.can(&fix, &commands), [true, true, true]);
    assert_eq!(
        fx.git(&foo, &["log", "-1", "--format=%s", "fix"]),
        "a change"
    );

    // A start in a folder of the repository opens the whole repository.
    let deep = fx.mkdir(foo.join("src/deep"));
    assert_eq!(
        fx.can(&deep, &["echo a > a", "echo a > ../../a"]),
        [true, true]
    );
}

/// VERIFIES write-set:session-writes-its-folder
#[test]
fn session_writes_its_folder() {
    let fx = Fixture::new();
    let notes = fx.mkdir("~/Projects/notes");
    fx.mkdir("~/Projects/open.ws");
    fx.config("[jail]\nwrite_projects = [\"~/Projects/*.ws\"]\n");

    let commands = [
        "echo a > a",
        "echo a > ../a",
        "mkdir ../new",
        "echo a > ../open.ws/a",
    ];
    assert_eq!(fx.can(&notes, &commands), [true, false, false, true]);
    assert_eq!(fx.read(notes.join("a")), "a\n");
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
    fx.config("[jail]\nwrite_projects = [\"~/Projects/**/*.ws\", \"!~/Projects/work/**\"]\n");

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
}

/// VERIFIES write-set:patterns-expand-once
#[test]
fn patterns_expand_once() {
    let fx = Fixture::new();
    let foo = fx.mkdir("~/Projects/foo");
    fx.mkdir("~/Projects/old.ws");
    fx.config("[jail]\nwrite_projects = [\"~/Projects/*.ws\"]\n");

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
    let bad = [
        "!~/Projects/[work]/**",
        "~/Projects/?.ws",
        "Projects/*.ws",
        "~/Projects/../other",
        "~/Projects/a**/b",
        "~/Projects/**/**/b",
        "~/Projects//b",
        "~/",
        "/",
    ];
    let mut reasons = Vec::new();
    for pattern in bad {
        fx.config(&format!("[jail]\nwrite_projects = [\"{pattern}\"]\n"));
        let outcome = fx
            .jail(&foo, "touch ran")
            .go()
            .exits(78)
            .stderr_says(&[pattern]);
        assert!(!foo.join("ran").exists(), "the command ran with {pattern}");
        reasons.push(outcome.stderr.replace(pattern, ""));
    }
    // The specification gives no words for a reason. The patterns have different
    // faults, so one text for all of them names none: a class of characters, a
    // relative path, the segment `..`, an empty segment, and the home folder.
    let faults = [0, 2, 3, 6, 7].map(|index| &reasons[index]);
    for (index, reason) in faults.iter().enumerate() {
        assert!(!faults[..index].contains(reason), "no own reason: {reason}");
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
    fx.config("[jail]\nwrite_projects = [\"~/Projects/*.ws\"]\n");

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
}

/// VERIFIES write-set:protected-files-join-the-guard
#[test]
fn protected_files_join_the_guard() {
    let fx = Fixture::new();
    let foo = fx.repository("~/Projects/foo");
    for file in [".envrc", ".demo/settings.json", "open.txt"] {
        fx.write(foo.join(file), "old\n");
    }
    fx.config(
        "[jail]\nread_only = [\"{bin}\"]\nprotected_project_files = [\".envrc\", \"absent\"]\n",
    );
    fx.catalog(
        "agents/demo",
        "description = \"A demo\"\ncommand = \"demo\"\nprotected_project_files = [\".demo/settings.json\"]\n",
    );
    fx.script(
        "bin/demo",
        "#!/bin/sh\necho new > .demo/settings.json || echo closed\n",
    );

    let commands = [
        "echo new > .envrc",
        "echo new > open.txt",
        "echo new > .demo/settings.json",
    ];
    assert_eq!(fx.can(&foo, &commands), [false, true, true]);
    // The file of the agent is closed only while its agent file is in use.
    let agent = fx.ab(&["run", "--", "demo"]).dir(&foo).go().exits(0);
    assert_eq!(agent.stdout, "closed\n");
    assert_eq!(fx.read(foo.join(".envrc")), "old\n");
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
write_projects = ["~/Projects/*.ws"]
read_only = ["~/shown"]
writable = ["~/open"]
"#,
    );

    for outside in [&fx.home, &fx.root, &"/tmp".into()] {
        fx.jail(outside, RUNS)
            .go()
            .exits(70)
            .stderr_says(&["jail.projects"])
            .never_says(&[RAN]);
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
    fx.config("[jail]\nread_only = [\"{root}/srv\"]\n");

    let write = |path: &str| format!("echo a > {}/srv/{path}", fx.root.display());
    let commands = [
        write("other/a"),
        write("other/.git/a"),
        write("far/a"),
        "echo a > a".to_owned(),
    ];
    let commands = commands.each_ref().map(String::as_str);
    assert_eq!(fx.can(&fix, &commands), [false, false, false, true]);
}
