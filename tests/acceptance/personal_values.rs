//! The tests of `SPEC-personal-values.md`.

use std::fs::{self, Permissions};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use crate::support::Fixture;

/// The path that the program names for a folder.
fn secrets_path(fx: &Fixture, folder: &Path) -> String {
    let outcome = fx
        .ab(&["project", "secrets-path"])
        .dir(folder)
        .go()
        .exits(0);
    let line = outcome.stdout.strip_suffix('\n').expect("one line");
    assert!(
        line.starts_with('/') && !line.contains('\n'),
        "no absolute path: {line:?}"
    );
    line.to_owned()
}

/// VERIFIES personal-values:visible-values-are-in-the-configuration
#[test]
fn visible_values_are_in_the_configuration() {
    let fx = Fixture::new();
    let foo = fx.repository("~/Projects/foo");
    fx.git(&foo, &["worktree", "add", "-q", "-b", "fix", "../foo@fix"]);
    fx.config("[projects.\"~/Projects/foo\".env]\nTEST_SERVER = \"http://127.0.0.1:9000\"\n");

    for folder in ["~/Projects/foo", "~/Projects/foo@fix"] {
        let outcome = fx
            .jail(fx.path(folder), "echo \"$TEST_SERVER\"")
            .go()
            .exits(0);
        assert_eq!(outcome.stdout, "http://127.0.0.1:9000\n", "in {folder}");
    }
}

/// VERIFIES personal-values:secret-values-are-in-one-folder
#[test]
fn secret_values_are_in_one_folder() {
    let fx = Fixture::new();
    let foo = fx.repository("~/Projects/foo");
    fx.git(
        &foo,
        &["remote", "add", "origin", "https://github.com/acme/foo"],
    );
    let line = format!("PASSWORD={}\n", fx.secret("password"));

    for folder in ["~/.config/project-env", "~/private/values"] {
        fx.write(format!("{folder}/github.com/acme/foo.env"), &line);
        // The parent is open, and the folder stays hidden in it.
        let parent = Path::new(folder).parent().unwrap().display();
        fx.write(format!("{parent}/open"), "open\n");
        fx.config(&format!(
            "[personal_values]\nfolder = \"{folder}\"\n[jail]\nread_only = [\"{parent}\"]\n"
        ));
        let file = format!("cat {folder}/github.com/acme/foo.env");
        let list = format!("ls -A {folder} | grep .");
        let open = format!("cat {parent}/open");
        assert_eq!(
            fx.can(&foo, &[&open, &file, &list]),
            [true, false, false],
            "{folder}"
        );
        fx.jail(&foo, "env; echo end").go().exits(0).says(&["end"]);
    }

    // With no list that shows its parent, the folder is absent.
    fx.config("");
    fx.jail(&foo, "ls ~/.config/project-env")
        .go()
        .exits(2)
        .says(&["No such file or directory"]);
}

/// VERIFIES personal-values:path-command-names-the-file
#[test]
fn path_command_names_the_file() {
    let fx = Fixture::new();
    let foo = fx.repository("~/Projects/foo");
    fx.git(
        &foo,
        &["remote", "add", "origin", "git@github.com:acme/foo.git"],
    );
    let file = format!(
        "{}/.config/project-env/github.com/acme/foo.env",
        fx.home.display()
    );

    assert_eq!(secrets_path(&fx, &foo), file);
    let named = ["project", "secrets-path", foo.to_str().unwrap()];
    assert_eq!(fx.ab(&named).go().exits(0).stdout, format!("{file}\n"));
    let json = || {
        fx.ab(&["project", "secrets-path", "--json"])
            .dir(&foo)
            .go()
            .exits(0)
            .json()
    };
    assert_eq!(
        (json()["path"].as_str(), json()["exists"].as_bool()),
        (Some(&*file), Some(false))
    );

    // A file that nobody can read changes nothing, because nothing reads it.
    fx.write(&file, "API_KEY=1\n");
    fs::set_permissions(&file, Permissions::from_mode(0o000)).expect("a mode");
    assert_eq!(json()["exists"].as_bool(), Some(true));

    fx.config("[personal_values]\nfolder = \"~/private\"\n");
    let other = format!("{}/private/github.com/acme/foo.env", fx.home.display());
    assert_eq!(secrets_path(&fx, &foo), other);
}

/// VERIFIES personal-values:file-name-comes-from-the-origin
#[test]
fn file_name_comes_from_the_origin() {
    let fx = Fixture::new();
    // The program reads the address before this rule applies.
    fx.git(
        &fx.home,
        &[
            "config",
            "--global",
            "url.http://127.0.0.1:1/.insteadOf",
            "https://user@gitlab.com/",
        ],
    );
    let origins = [
        "git@gitlab.com:a/b/c.git",
        "ssh://git@GitLab.com:22/a/b/c.git",
        "https://user@gitlab.com/a/b/c",
        "http://gitlab.com/a/b/c.git",
    ];

    for (number, origin) in origins.iter().enumerate() {
        let clone = fx.repository(&format!("~/Projects/clone-{number}"));
        fx.git(&clone, &["remote", "add", "origin", origin]);
        let path = secrets_path(&fx, &clone);
        assert!(
            path.ends_with("/.config/project-env/gitlab.com/a/b/c.env"),
            "{origin}: {path}"
        );
    }
}

/// VERIFIES personal-values:file-name-without-an-origin
#[test]
fn file_name_without_an_origin() {
    let fx = Fixture::new();
    let folder = format!("{}/.config/project-env/local", fx.home.display());

    let notes = fx.repository("~/Projects/notes");
    assert_eq!(
        secrets_path(&fx, &notes),
        format!("{folder}/Projects/notes.env")
    );

    // A folder of the host is no server.
    fx.git(&notes, &["remote", "add", "origin", "../other"]);
    assert_eq!(
        secrets_path(&fx, &notes),
        format!("{folder}/Projects/notes.env")
    );

    let outside = fx.repository("srv/notes");
    assert_eq!(
        secrets_path(&fx, &outside),
        format!("{folder}/root{}.env", outside.display())
    );
}

/// VERIFIES personal-values:worktrees-share-one-file
#[test]
fn worktrees_share_one_file() {
    let fx = Fixture::new();
    let foo = fx.repository("~/Projects/foo");
    fx.git(&foo, &["worktree", "add", "-q", "-b", "fix", "../foo@fix"]);
    let fix = fx.path("~/Projects/foo@fix");

    assert_eq!(secrets_path(&fx, &fix), secrets_path(&fx, &foo));

    fx.git(
        &foo,
        &["remote", "add", "origin", "https://github.com/acme/foo"],
    );
    assert_eq!(secrets_path(&fx, &fix), secrets_path(&fx, &foo));
}

/// VERIFIES personal-values:outside-a-repository-is-an-error
#[test]
fn outside_a_repository_is_an_error() {
    let fx = Fixture::new();
    let notes = fx.mkdir("srv/x");
    let named = ["project", "secrets-path", notes.to_str().unwrap()];

    let outcome = fx.ab(&named).go().exits(64);
    assert_eq!(outcome.stdout, "");
    outcome.stderr_says(&["repository"]);

    let outcome = fx.ab(&[&named[..], &["--json"]].concat()).go().exits(64);
    assert_eq!(outcome.error()["kind"], "not-a-repository");
}

/// VERIFIES personal-values:any-tool-can-load-the-file
#[test]
fn any_tool_can_load_the_file() {
    let fx = Fixture::new();
    let foo = fx.repository("~/Projects/foo");
    fx.write(
        secrets_path(&fx, &foo),
        "API_USER=ada\nAPI_KEY=words-of-a-test\n",
    );
    // Neither the program nor its output loads a value.
    fx.ab(&["project", "secrets-path"])
        .dir(&foo)
        .go()
        .exits(0)
        .never_says(&["words-of-a-test"]);

    let script = r#"set -a; . "$("$AB" project secrets-path)"; set +a; env"#;
    let outcome = fx.start(&["sh", "-c", script]).dir(&foo).go().exits(0);

    outcome.says(&["API_USER=ada\n", "API_KEY=words-of-a-test\n"]);
}

/// VERIFIES personal-values:secret-names-are-removed
#[test]
fn secret_names_are_removed() {
    let fx = Fixture::new();
    let foo = fx.repository("~/Projects/foo");
    let secret = fx.secret("api");
    let file = fx.write(
        secrets_path(&fx, &foo),
        &format!("API_KEY={secret}\nEMPTY=\n"),
    );
    let run = || {
        // The value in the shell differs from the one of the file.
        fx.ab(&["run", "--", "env"])
            .dir(&foo)
            .env("API_KEY", "another value")
            .env("EMPTY", "full")
            .env("API_KEY_NAME", "kept")
            .go()
    };

    let outcome = run().exits(0);
    let lines: Vec<&str> = outcome.stdout.lines().collect();
    assert!(lines.contains(&"API_KEY_NAME=kept"), "{lines:#?}");
    let removed = |line: &&&str| line.starts_with("API_KEY=") || line.starts_with("EMPTY=");
    assert_eq!(lines.iter().find(removed), None);

    fs::set_permissions(&file, Permissions::from_mode(0o000)).expect("a mode");
    run().exits(70).never_says(&["API_KEY_NAME=kept"]);
}
