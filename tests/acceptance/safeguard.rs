//! The tests of `SPEC-safeguard.md`.

use std::collections::BTreeSet;
use std::fs::{self, Permissions};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::support::Fixture;
use crate::support::saves::{hook, id, input, restore, save, saves, show};

/// Requires a refusal in one line that names the git command.
#[track_caller]
fn refused(fx: &Fixture, folder: &Path, command: &str, name: &str) {
    let outcome = hook(fx, folder, command).exits(2);
    assert_eq!(outcome.stderr.trim().lines().count(), 1, "{outcome:#?}");
    outcome.stderr_says(&[name]);
}

/// Clones a new repository with the trunk, and returns the clone, the first
/// repository, and the bare one between them.
fn cloned(fx: &Fixture, trunk: &str) -> [PathBuf; 3] {
    let first = fx.repository("~/first");
    fx.git(&first, &["branch", "-m", trunk]);
    let [bare, clone] = ["~/bare.git", "~/Projects/foo"].map(|path| fx.path(path));
    let [from, to] = [&bare, &clone].map(|path| path.to_str().expect("a path"));
    fx.git(&first, &["clone", "--quiet", "--bare", ".", from]);
    fx.git(&first, &["clone", "--quiet", from, to]);
    [clone, first, bare]
}

/// VERIFIES safeguard:hook-gives-one-of-three-answers
#[test]
fn hook_gives_one_of_three_answers() {
    let fx = Fixture::new();
    fs::remove_file(fx.path("~/.config/agents-bunker/config.toml")).expect("the file goes");
    let project = fx.repository("~/Projects/foo");
    fx.mkdir(project.join("src"));
    let file = fx.write(project.join("README.md"), "changed\n");
    let count = || saves(&fx, &project).len();

    hook(&fx, &project, "git status").exits(0);
    assert_eq!(count(), 0);
    hook(&fx, &project, "cd src && git -C .. reset --hard").exits(0);
    assert_eq!(count(), 1);
    assert_eq!(fx.read(&file), "changed\n", "the hook ran the command");

    // Only a new state can show that a refusal saves nothing.
    fx.write(&file, "changed again\n");
    let expire = "git reflog expire --expire=now --all";
    refused(&fx, &project, expire, "reflog");
    refused(
        &fx,
        &project,
        &format!("git reset --hard; {expire}"),
        "reflog",
    );
    assert_eq!(count(), 1);

    // The list names no such command, as with an alias.
    let last = save(&fx, &project, "git nuke");
    assert_eq!(count(), 2);
    fx.git(&project, &["reset", "--quiet", "--hard"]);
    restore(&fx, &project, &last, &[]).exits(0);
    assert_eq!(fx.read(&file), "changed again\n");

    let commands = fx.ab(&["safeguard", "commands", "--json"]).go().exits(0);
    let commands = commands.json();
    let rows = commands["commands"].as_array().expect("the commands");
    let answers: BTreeSet<&str> = rows
        .iter()
        .map(|row| {
            for key in ["command", "form", "reason"] {
                assert!(row[key].is_string(), "{row}");
            }
            row["answer"].as_str().expect("an answer")
        })
        .collect();
    assert_eq!(answers, BTreeSet::from(["refuse", "run", "save"]));
}

/// VERIFIES safeguard:work-is-saved-before-the-command
#[test]
fn work_is_saved_before_the_command() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    let git = |args: &[&str]| fx.git(&project, args);
    git(&["switch", "--quiet", "-c", "other"]);
    git(&["commit", "--quiet", "--allow-empty", "-m", "other"]);
    git(&["switch", "--quiet", "main"]);
    git(&["tag", "v1", "other"]);
    let file = fx.write(project.join("README.md"), "in the stash\n");
    git(&["stash", "push", "--quiet"]);
    fx.write(&file, "changed\n");
    let new = fx.write(project.join("new.txt"), "new\n");

    // What a command takes away, and the words that bring it back.
    let work = || {
        [
            fs::read_to_string(&file).unwrap_or_default(),
            fs::read_to_string(&new).unwrap_or_default(),
            git(&["stash", "list", "--patch", "--format=%gs"]),
            git(&["for-each-ref", "refs/heads", "refs/tags"]),
        ]
    };
    let before = work();
    let first = save(&fx, &project, "git reset --hard");
    let stash = show(&fx, &project, &first)["stashes"][0]["number"].to_string();
    for (command, more) in [
        ("git reset --hard", &[][..]),
        ("git clean -fd", &[]),
        ("git stash drop", &["--stash", &stash]),
        ("git branch -D other", &["--branch", "other"]),
        ("git tag -d v1", &["--tag", "v1"]),
    ] {
        let id = save(&fx, &project, command);
        fx.start(&["sh", "-c", command]).dir(&project).go().exits(0);
        assert_ne!(work(), before, "{command}");
        restore(&fx, &project, &id, more).exits(0);
        assert_eq!(work(), before, "{command}");
    }

    // An ignored file.
    fx.write(project.join(".gitignore"), ".env\n");
    fx.write(project.join(".env"), "A=1\n");
    fx.write(project.join("a.txt"), "a\n");
    let id = save(&fx, &project, "git clean -fdx");
    let object = show(&fx, &project, &id);
    let files = object["files"].as_array().expect("the files");
    assert!(files.contains(&"a.txt".into()), "{files:?}");
    assert!(!files.contains(&".env".into()), "{files:?}");

    another_worktree_is_saved(&fx, &project);
}

/// An agent in the main checkout removes a linked worktree. Then two agents
/// work at the same time, one in each worktree.
fn another_worktree_is_saved(fx: &Fixture, project: &Path) {
    let linked = fx.path("~/Projects/foo@fix");
    let add = ["worktree", "add", "--quiet", "../foo@fix"];
    fx.git(project, &[&add[..], &["-b", "fix"]].concat());
    let change = |text: &str| {
        fx.write(linked.join("README.md"), text);
        fx.write(linked.join("b.txt"), text);
    };
    let of = |folder: &Path| {
        let saves = saves(fx, project);
        let of = |save: &&Value| save["worktree"] == folder.to_str().expect("a path");
        let save = saves.iter().find(of).expect("a save of the worktree");
        id(save).to_owned()
    };
    let remove = "git worktree remove --force ../foo@fix";
    change("fixed\n");
    hook(fx, project, remove).exits(0);
    let first = of(&linked);
    fx.start(&["sh", "-c", remove]).dir(project).go().exits(0);
    fx.git(project, &[&add[..], &["fix"]].concat());
    restore(fx, &linked, &first, &[]).exits(0);
    for name in ["README.md", "b.txt"] {
        assert_eq!(fx.read(linked.join(name)), "fixed\n");
    }

    change("both\n");
    fx.write(project.join("README.md"), "both\n");
    let inputs = [project, &linked].map(|folder| {
        let name = folder.file_name().expect("a name").to_string_lossy();
        let text = input(folder, "git reset --hard");
        fx.write(format!("input/{name}"), &text)
            .display()
            .to_string()
    });
    let both = "\"$AB\" safeguard hook < \"$0\" & \"$AB\" safeguard hook < \"$1\"
        second=$?; wait $! && exit $second";
    fx.start(&["sh", "-c", both, &inputs[0], &inputs[1]])
        .go()
        .exits(0);
    for folder in [project, &linked] {
        let id = of(folder);
        fx.git(folder, &["reset", "--quiet", "--hard"]);
        restore(fx, folder, &id, &[]).exits(0);
        assert_eq!(fx.read(folder.join("README.md")), "both\n");
    }
}

/// VERIFIES safeguard:failed-save-refuses-the-command
#[test]
fn failed_save_refuses_the_command() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    fx.write(project.join("README.md"), "changed\n");
    let folder = fx.mkdir("~/.local/state/agents-bunker/saves-unjailed");
    fs::set_permissions(folder, Permissions::from_mode(0o555)).expect("a mode");

    let outcome = hook(&fx, &project, "git reset --hard").exits(2);
    let cause = outcome.stderr.to_lowercase();
    let causes = ["saves-unjailed", "denied", "read-only", "write"];
    assert!(causes.iter().any(|word| cause.contains(word)), "{cause}");
    for command in [
        "git status",
        "git fetch",
        "git commit -m x",
        "git push origin fix",
    ] {
        hook(&fx, &project, command).exits(0);
    }
}

/// VERIFIES safeguard:broken-hook-lets-git-go-on
#[test]
fn broken_hook_lets_git_go_on() {
    let fx = Fixture::new();

    // A program with no such command also exits with 64.
    hook(&fx, &fx.home, "git status").exits(0);
    for text in ["git reset --hard", "[]"] {
        let hook = fx.ab(&["safeguard", "hook"]).stdin(text);
        let outcome = hook.go().exits(64);
        assert_ne!(outcome.stderr.trim(), "", "{text}");
    }
}

/// VERIFIES safeguard:lost-for-good-is-refused
#[test]
fn lost_for_good_is_refused() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    fx.git(
        &project,
        &["commit", "--quiet", "--amend", "-m", "start again"],
    );
    for (command, name) in [
        ("git gc --prune=now", "gc"),
        ("git filter-branch HEAD", "filter-branch"),
        ("rm -rf .git", "rm"),
        ("rm -rf ../foo/.git/", "rm"),
    ] {
        refused(&fx, &project, command, name);
    }

    fx.write(project.join("README.md"), "staged\n");
    fx.git(&project, &["add", "README.md"]);
    refused(&fx, &project, "git commit -n -m fix", "commit");
    refused(&fx, &project, "git commit -anm fix", "commit");
    hook(&fx, &project, "git commit -m \"-n\"").exits(0);
    hook(&fx, &project, "git commit -m \"explain --no-verify\"").exits(0);
}

/// VERIFIES safeguard:rebase-workflow-passes
#[test]
fn rebase_workflow_passes() {
    let fx = Fixture::new();
    let [clone, first, bare] = cloned(&fx, "main");
    // The hook, and then the command, as an agent does. Tells if it passed.
    let run = |command: &str| {
        hook(&fx, &clone, command).exits(0);
        fx.start(&["sh", "-c", command]).dir(&clone).go().code == 0
    };
    let tip = |folder: &Path| fx.git(folder, &["rev-parse", "refs/heads/fix"]);

    assert!(run("git switch -c fix"));
    fx.write(clone.join("a.txt"), "mine\n");
    assert!(run("git add a.txt && git commit -m 'add a'"));
    assert!(run("git push -u origin fix"));
    fx.write(clone.join("b.txt"), "more\n");
    assert!(run("git add b.txt && git commit --fixup HEAD"));

    fx.write(first.join("a.txt"), "theirs\n");
    fx.git(&first, &["add", "a.txt"]);
    fx.git(&first, &["commit", "--quiet", "-m", "take a"]);
    let trunk = bare.to_str().expect("a path");
    fx.git(&first, &["push", "--quiet", trunk, "main"]);

    assert!(run("git fetch"));
    let old = tip(&clone);
    let rebase = "git rebase --autosquash origin/main";
    assert!(!run(rebase), "the trunk does not conflict");
    let held = saves(&fx, &clone).iter().any(|save| {
        let object = show(&fx, &clone, id(save));
        let mut branches = object["branches"].as_array().expect("the branches").iter();
        branches.any(|branch| branch["name"] == "fix" && branch["commit"] == *old)
    });
    assert!(held, "no save holds the branch as it was");
    assert!(run("git rebase --abort"));
    assert!(!run(rebase), "the trunk does not conflict");
    fx.write(clone.join("a.txt"), "both\n");
    assert!(run("git add a.txt && git commit --no-edit"));
    let count = saves(&fx, &clone).len();
    assert!(run("git rebase --continue"));
    assert_eq!(
        saves(&fx, &clone).len(),
        count,
        "an open rebase made a save"
    );

    assert!(run(
        "git push --force-with-lease --force-if-includes origin fix"
    ));
    assert_ne!(tip(&clone), old);
    assert_eq!(tip(&bare), tip(&clone));
    assert!(run("git switch main && git pull --ff-only"));
    assert!(run("git merge --squash fix && git commit -m 'add a and b'"));
    assert!(run("git push origin main"));
    assert!(run("git branch -D fix"));

    for command in [
        "git commit --amend --no-edit",
        "git rebase -i --autosquash --autostash --update-refs origin/main",
        "git rebase --onto origin/main HEAD~1",
        "git pull --rebase",
        "git rebase --skip",
        "git rebase --quit",
        "git reflog",
        "git reset --hard origin/main",
        "git merge --ff-only origin/main",
        "git branch -d fix",
        "git worktree add ../foo@fix",
    ] {
        hook(&fx, &clone, command).exits(0);
    }
}

/// VERIFIES safeguard:force-push-has-one-safe-form
#[test]
fn force_push_has_one_safe_form() {
    let fx = Fixture::new();
    let [clone, ..] = cloned(&fx, "trunk");
    let refuses = |command: &str| refused(&fx, &clone, command, "push");

    hook(&fx, &clone, "git push --force-with-lease origin fix").exits(0);
    refuses("git push --force-with-lease -f origin fix");
    refuses("git push origin +fix");
    refuses("git push --force-with-lease origin trunk");
    refuses("git push --force-with-lease origin release/1.0");
    refuses("git push --force-with-lease");

    // The clone knows no default branch.
    fx.git(&clone, &["remote", "set-head", "origin", "--delete"]);
    refuses("git push --force-with-lease origin main");
}

/// VERIFIES safeguard:agent-file-holds-the-hook-entry
#[test]
fn agent_file_holds_the_hook_entry() {
    let fx = Fixture::new();
    let before = fx.home_state();
    // The file, the entry, and the steps of an agent.
    let entry = |agent: &str| {
        let outcome = fx.ab(&["safeguard", "entry", agent, "--json"]).go();
        let object = outcome.exits(0).json();
        let text = |key: &str| object[key].as_str().expect("a text").to_owned();
        assert!(object["steps"].is_array(), "{object}");
        (text("file"), text("entry"), object["steps"].to_string())
    };
    let holds = |entry: &str, words: &[&str]| {
        for word in words {
            assert!(entry.contains(word), "no {word}: {entry}");
        }
    };

    let (settings, claude, _) = entry("claude");
    holds(&settings, &[".claude/settings.json"]);
    holds(
        &claude,
        &["PreToolUse", "PreSkillShellCommand", "Bash", "120"],
    );
    let (file, codex, steps) = entry("codex");
    holds(&file, &[".codex/hooks.json"]);
    holds(&codex, &["PreToolUse", "Bash", "120"]);
    holds(&steps.to_lowercase(), &["trust"]);
    let (file, pi, _) = entry("pi");
    holds(&file, &[".pi/agent/extensions/"]);
    for entry in [&claude, &codex, &pi] {
        holds(entry, &["agents-bunker", "safeguard", "hook"]);
    }
    for entry in [&claude, &codex] {
        let entry: Value = serde_json::from_str(entry).expect("a JSON text");
        let keys: Vec<&String> = entry.as_object().expect("an object").keys().collect();
        assert_eq!(keys, ["hooks"]);
    }
    let outcome = fx.ab(&["safeguard", "entry", "opencode"]).go().exits(64);
    outcome.stderr_says(&["opencode"]);
    assert_eq!(fx.home_state(), before);

    // The message about each of the three agents.
    let notes = || {
        let report = fx.ab(&["doctor", "agents", "--json"]).go().json();
        let checks = report["checks"].as_array().expect("the checks");
        let messages: Vec<String> = checks
            .iter()
            .filter(|check| check["id"] == "safeguard-entry")
            .map(|check| check["message"].to_string().to_lowercase())
            .collect();
        assert_eq!(messages.len(), 3, "{messages:?}");
        ["claude", "codex", "pi"].map(|agent| {
            let names = |message: &&String| {
                let mut words = message.split(|letter: char| !letter.is_alphanumeric());
                words.any(|word| word == agent)
            };
            let message = messages.iter().find(names);
            message.expect("a message about the agent").clone()
        })
    };
    fx.write(&settings, "{}\n");
    let without = notes();
    fx.write(&settings, &claude);
    let with = notes();
    assert_ne!(with[0], without[0]);
    assert_eq!(with[1..], without[1..]);
}
