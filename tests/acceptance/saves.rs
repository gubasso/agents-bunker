//! The tests of `SPEC-saves.md`.

use std::fs;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::Path;

use crate::support::Fixture;
use crate::support::saves::{hook, id, input, listed, restore, safeguard, save, saves};

/// The folder that holds the saves of both sides.
const STATE: &str = "~/.local/state/agents-bunker";

/// VERIFIES saves:saves-live-outside-the-repository
#[test]
fn saves_live_outside_the_repository() {
    let fx = Fixture::new();
    let path = "~/Projects/a/foo";
    let project = fx.repository(path);
    let other = fx.repository("~/Projects/b/foo");
    for folder in [&project, &other] {
        let origin = "https://github.com/acme/foo.git";
        fx.git(folder, &["remote", "add", "origin", origin]);
    }
    let file = fx.write(project.join("README.md"), "staged\n");
    fx.git(&project, &["add", "README.md"]);
    fx.write(&file, "changed\n");
    let new = fx.write(project.join("new.txt"), "new\n");
    let state = || {
        [
            &["status", "--porcelain"][..],
            &["diff", "--cached"],
            &["for-each-ref"],
            &["stash", "list"],
        ]
        .map(|args| fx.git(&project, args))
    };

    let before = state();
    let first = save(&fx, &project, "git reset --hard");
    assert_eq!(state(), before);
    let second = save(&fx, &other, "git reset --hard");
    for (folder, own) in [(&project, &first), (&other, &second)] {
        let saves = saves(&fx, folder);
        assert_eq!(saves.iter().map(id).collect::<Vec<_>>(), [own]);
    }

    fx.git(&project, &["commit", "--quiet", "--amend", "-m", "again"]);
    fx.git(&project, &["gc", "--quiet", "--prune=now"]);
    fs::remove_dir_all(&project).expect("the repository goes");
    fx.repository(path);
    restore(&fx, &project, &first, &[]).exits(0);
    assert_eq!(fx.read(&file), "changed\n");
    assert_eq!(fx.read(&new), "new\n");
}

/// VERIFIES saves:same-state-is-saved-once
#[test]
fn same_state_is_saved_once() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");

    hook(&fx, &project, "git rebase origin/main").exits(0);
    hook(&fx, &project, "git rebase --abort").exits(0);

    assert_eq!(saves(&fx, &project).len(), 1);
}

/// VERIFIES saves:program-deletes-no-save
#[test]
fn program_deletes_no_save() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    let file = fx.write(project.join("README.md"), "old\n");
    let old = save(&fx, &project, "git reset --hard");
    // The test cannot set the clock, so only the files are a year old.
    fx.start(&["find", ".", "-exec", "touch", "-d", "1 year ago", "{}", "+"])
        .dir(fx.path(STATE))
        .go()
        .exits(0);

    for number in 0..101 {
        fx.write(&file, &format!("change {number}\n"));
        hook(&fx, &project, "git reset --hard").exits(0);
    }
    fx.ab(&["setup", "--remove", "--yes"]).go().exits(0);

    assert_eq!(saves(&fx, &project).len(), 102);
    restore(&fx, &project, &old, &[]).exits(0);
    assert_eq!(fx.read(&file), "old\n");
}

/// VERIFIES saves:saves-can-be-found-and-restored
#[test]
fn saves_can_be_found_and_restored() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    fx.git(&project, &["branch", "other"]);
    let file = fx.write(project.join("src/a.rs"), "saved\n");
    let readme = fx.write(project.join("README.md"), "saved\n");
    let first = save(&fx, &project, "git reset --hard");

    // One file comes back, and a new save holds what it replaced.
    fx.write(&file, "later\n");
    fx.write(&readme, "later\n");
    restore(&fx, &project, &first, &["src/a.rs"]).exits(0);
    assert_eq!([fx.read(&file), fx.read(&readme)], ["saved\n", "later\n"]);
    let newest = id(&saves(&fx, &project)[0]).to_owned();
    assert_ne!(newest, first);
    restore(&fx, &project, &newest, &["src/a.rs"]).exits(0);
    assert_eq!(fx.read(&file), "later\n");

    // A file that is in no save stays, and one with the state of the save too.
    let kept = fx.write(project.join("kept.txt"), "kept\n");
    restore(&fx, &project, &first, &["src/a.rs"]).exits(0);
    let state = || {
        let data = fs::metadata(&file).expect("the file");
        (data.ino(), data.modified().expect("a time"))
    };
    let equal = state();
    restore(&fx, &project, &first, &[]).exits(0);
    assert_eq!(state(), equal, "the restore wrote an equal file again");
    assert_eq!([fx.read(&readme), fx.read(&kept)], ["saved\n", "kept\n"]);

    // A restore replaces no branch, and writes through no link.
    fx.git(&project, &["commit", "--quiet", "--all", "-m", "more"]);
    fx.git(&project, &["branch", "--force", "other"]);
    let other = || fx.git(&project, &["rev-parse", "other"]);
    let commit = other();
    restore(&fx, &project, &first, &["--branch", "other"]).exits(77);
    assert_eq!(other(), commit);
    fs::remove_dir_all(project.join("src")).expect("the folder goes");
    fx.mkdir("~/outside");
    let link = fx.link("../../outside", project.join("src"));
    restore(&fx, &project, &first, &["src/a.rs"]).exits(77);
    assert!(!fx.exists("~/outside/a.rs"));
    fs::remove_file(link).expect("the link goes");

    // The configuration of git names the home folder. A `commondir` in the git
    // folder takes the effect of this key away.
    assert!(!fx.exists(project.join(".git/commondir")));
    let home = fx.home.to_str().expect("a path");
    fx.git(&project, &["config", "core.worktree", home]);
    let outcome = restore(&fx, &project, &first, &[]);
    assert_ne!(outcome.code, 0, "{outcome:#?}");
    outcome.stderr_says(&["core.worktree"]);
    assert!(!fx.exists("~/README.md") && !fx.exists("~/src"));
    fx.git(&project, &["config", "--unset", "core.worktree"]);

    // The user moves the repository.
    let moved = fx.path("~/Projects/bar");
    fs::rename(&project, &moved).expect("the repository moves");
    let of = ["--of", project.to_str().expect("a path")];
    let list = safeguard(&fx, &moved, &[&["list", "--json"], &of[..]].concat());
    assert!(listed(list).iter().any(|save| id(save) == first));
    safeguard(&fx, &moved, &[&["show", &first], &of[..]].concat()).exits(0);
    restore(&fx, &moved, &first, &of).exits(0);
    assert_eq!(fx.read(moved.join("src/a.rs")), "saved\n");
    let all = safeguard(&fx, &moved, &["list", "--all"]).exits(0);
    all.says(&["/Projects/foo"]);
}

/// VERIFIES saves:saves-are-open-and-tokens-are-closed
#[test]
fn saves_are_open_and_tokens_are_closed() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    let file = project.join("README.md");
    // The output of the session cannot hold it.
    fx.write(format!("{STATE}/tokens/demo"), &fx.secret("stored"));
    fx.write(&file, "of the host\n");
    let host = save(&fx, &project, "git reset --hard");

    fx.write(&file, "of the session\n");
    let script = format!(
        "printf %s '{}' | \"$AB\" safeguard hook && cd {STATE} && ls -A && \
         find . -type f -exec cat {{}} + >&2",
        input(&project, "git reset --hard")
    );
    let session = fx.jail(&project, &script).go().exits(0);
    assert_eq!(session.stdout, "saves\n");
    let mode = |path: &Path| fs::metadata(path).expect("a folder").permissions().mode();
    for name in ["saves", "saves-unjailed"] {
        let folder = fx.path(format!("{STATE}/{name}"));
        assert_eq!(mode(&folder) & 0o777, 0o700, "{name}");
        assert_ne!(fs::read_dir(folder).expect("a folder").count(), 0);
    }

    let on_host = saves(&fx, &project);
    assert_eq!(on_host.iter().map(id).collect::<Vec<_>>(), [&host]);
    let second = "agents-bunker run -- agents-bunker safeguard list";
    let list = safeguard(&fx, &project, &["list"]).exits(0);
    list.says(&[&host, second]);
    let in_session = listed(fx.jail(&project, "\"$AB\" safeguard list --json").go());
    assert_eq!(in_session.len(), 1, "{in_session:?}");

    // The two saves can have one id, so the content tells them apart.
    restore(&fx, &project, &host, &[]).exits(0);
    assert_eq!(fx.read(&file), "of the host\n");
    let back = format!("\"$AB\" safeguard restore '{}'", id(&in_session[0]));
    fx.jail(&project, &back).go().exits(0);
    assert_eq!(fx.read(&file), "of the session\n");
}

/// VERIFIES saves:saves-are-open-and-tokens-are-closed
#[test]
fn state_folder_stays_closed_in_a_writable_home() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    assert!(fx.exists("~/.gitconfig") && fx.exists("~/.config/git"));
    // With an opened home folder, this login of git stops the start.
    fs::remove_file(fx.path("~/.config/git/credentials")).expect("no login of git");
    fx.config("[jail]\nwrite = [\"~/\"]\n");
    assert!(!fx.exists("~/.local/state"));
    let mut session = fx.session(&project);

    assert!(session.can("echo a > ~/new"));
    assert!(!session.can("mv ~/.local ~/moved"));
    fx.write(format!("{STATE}/tokens/demo"), &fx.secret("stored"));
    fx.follow(&project, &mut session);
    let search = "grep -rls 'plante[d]-' ~/.local ~/moved || true";
    assert_eq!(session.run(search), (0, String::new()));
}

/// VERIFIES saves:saves-are-open-and-tokens-are-closed
/// VERIFIES jail:failed-start-runs-nothing
#[test]
fn state_folder_behind_a_link_to_nothing_stops_the_start() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    fx.mkdir("~/.local");
    let gone = fx.path("disk/gone");
    fx.link(&gone, "~/.local/state");
    let outcome = fx.jail(&project, "echo mark-$((6 * 7))").go().exits(70);
    outcome
        .never_says(&["mark-42"])
        .stderr_says(&["/.local/state"]);
    assert!(!gone.exists(), "the target of the link");
}
