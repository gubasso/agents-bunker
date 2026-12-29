//! The tests of `SPEC-config.md`.

use std::fs::{self, Permissions};
use std::os::unix::fs::PermissionsExt;
use std::time::Duration;

use serde_json::{Value, json};
use toml::Table;

use crate::support::fixture::{Fixture, Outcome, RAN, RUNS};
use crate::support::http::{get, send_json};
use crate::support::process::{throughout, until};
use crate::support::service::{demo, demo_server, token_file};

/// The path of the configuration file.
const FILE: &str = "~/.config/agents-bunker/config.toml";

/// The time that a change needs to reach the gateway: the 5 seconds of the rule,
/// and one for the request.
const APPLIED: Duration = Duration::from_secs(6);

/// The three fields of each line of `config list` and `config get`.
#[track_caller]
fn lines(outcome: Outcome) -> Vec<[String; 3]> {
    let outcome = outcome.exits(0);
    let fields = |line: &str| {
        let fields: Vec<String> = line.split('\t').map(str::to_owned).collect();
        fields
            .try_into()
            .unwrap_or_else(|_| panic!("the line {line:?} has no three fields"))
    };
    outcome.stdout.lines().map(fields).collect()
}

/// The number of the one line of the configuration that holds a text.
#[track_caller]
fn line_of(fx: &Fixture, text: &str) -> usize {
    let file = fx.read(FILE);
    let found: Vec<usize> = file
        .lines()
        .enumerate()
        .filter(|(_, line)| line.contains(text))
        .map(|(index, _)| index + 1)
        .collect();
    assert_eq!(found.len(), 1, "{text:?} is in the lines {found:?}");
    found[0]
}

/// The status of a write of a note through the gateway.
fn note(port: u16, project: &str) -> u16 {
    let path = format!("/api/projects/{}/notes", project.replace('/', "%2F"));
    send_json("POST", port, &path, &json!({})).status
}

/// VERIFIES config:plain-files-on-standard-paths
#[test]
fn plain_files_on_standard_paths() {
    let fx = Fixture::new();
    let folder = |name: &str| format!("version = 1\npersonal_values.folder = \"~/{name}\"\n");
    let shows = |name: &str| {
        let outcome = fx
            .ab(&["config", "get", "personal_values.folder"])
            .go()
            .exits(0);
        assert!(
            outcome
                .stdout
                .ends_with(&format!("\tpersonal_values.folder=\"~/{name}\"\n")),
            "{outcome:?}"
        );
        outcome.stdout
    };

    // Another tool owns the file.
    let store = fx.write("~/store/config.toml", &folder("one"));
    fs::set_permissions(&store, Permissions::from_mode(0o444)).expect("a mode");
    fs::set_permissions(fx.path("~/store"), Permissions::from_mode(0o555)).expect("a mode");
    let file = fx.link(&store, FILE);
    let before = fx.home_state();
    let line = shows("one");
    assert!(
        line.starts_with(&format!("user\t{}:2\t", file.display())),
        "{line}"
    );
    fx.ab(&["config", "list"])
        .go()
        .exits(0)
        .says(&["personal_values.folder=\"~/one\""]);
    assert_eq!(fx.home_state(), before);
    // The fixture must be able to delete the folder.
    fs::set_permissions(fx.path("~/store"), Permissions::from_mode(0o755)).expect("a mode");

    fx.write("~/other/agents-bunker/config.toml", &folder("two"));
    fx.set_env("XDG_CONFIG_HOME", fx.path("~/other"));
    shows("two");

    fx.set_env(
        "AGENTS_BUNKER_CONFIG_FILE",
        fx.write("elsewhere.toml", &folder("three")),
    );
    shows("three");

    fx.set_env("AGENTS_BUNKER_CONFIG_FILE", fx.path("missing.toml"));
    fx.ab(&["config", "list"])
        .go()
        .exits(78)
        .stderr_says(&["missing.toml"]);

    // With no file, each value is the one of an empty configuration.
    let fx = Fixture::new();
    let value = || {
        let get = fx.ab(&["config", "get", "personal_values.folder"]).go();
        get.exits(0).stdout
    };
    let empty = value();
    fs::remove_file(fx.path(FILE)).expect("the file goes");
    assert_eq!(value(), empty);

    // A link to nothing is no missing file.
    for name in ["/config.toml", "/services", ""] {
        let path = format!("~/.config/agents-bunker{name}");
        // The folder is empty when its turn comes.
        let _ = fs::remove_dir(fx.path(&path));
        fx.link("gone", &path);
        let list = fx.ab(&["config", "list"]).go().exits(78);
        list.stderr_says(&[&path[2..]]);
        fs::remove_file(fx.path(&path)).expect("the link goes");
    }
}

/// VERIFIES config:program-never-writes-the-configuration
#[test]
fn program_never_writes_the_configuration() {
    let fx = Fixture::new();
    let (_, token) = token_file(&fx, "github");
    let file = fx.config(&format!(
        "[services.github]\ntoken = {token}\n\n[services.github.allow]\nisues = false\n"
    ));
    let before = fx.home_state();

    fx.ab(&["doctor", "config"])
        .go()
        .exits(78)
        .says(&["isues", "issues", file.to_str().unwrap()])
        .names_line(line_of(&fx, "isues"));

    assert_eq!(fx.home_state(), before);
}

/// VERIFIES config:project-files-change-nothing
#[test]
fn project_files_change_nothing() {
    const OPEN: &str = "[jail]\nread_only = [\"~/private\"]\nwritable = [\"~/private\"]\n";
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    fx.write("~/private/note", "private\n");
    let server = demo_server();
    let demo = demo(&fx, &server);
    fx.config(&demo.table);
    let list = || {
        let list = fx.ab(&["config", "list"]).dir(&project).go();
        list.exits(0).stdout
    };
    let jail = || fx.can(&project, &["ls ~/private", "ls ~/Projects/foo"]);
    let (values, access) = (list(), jail());
    assert_eq!(access, [false, true]);

    let more = format!(
        "version = 1\n{OPEN}[services.demo]\nallow = {{ push = true }}\n[services.demo.projects.\"acme/foo\"]\n"
    );
    for name in [
        "config.toml",
        "agents-bunker.toml",
        ".agents-bunker.toml",
        "agents-bunker/config.toml",
        ".agents-bunker/config.toml",
        ".config/agents-bunker/config.toml",
    ] {
        fx.write(project.join(name), &more);
    }

    assert_eq!(list(), values);
    assert_eq!(jail(), access);
    let _gateway = fx.gateway_with(fx.ab(&["gateway"]).dir(&project), &[demo.port]);
    assert_eq!(note(demo.port, "acme/foo"), 403);
    get(demo.port, "/api/a").is(200);

    // The same lines in the file of the user open the folder.
    fx.config(&format!("{OPEN}{}", demo.table));
    assert_eq!(jail(), [true, true]);
}

/// VERIFIES config:configuration-is-read-only-in-the-jail
#[test]
fn configuration_is_read_only_in_the_jail() {
    folder_of_the_configuration_stays();

    let fx = Fixture::new();
    let project = fx.repository("~/Projects/dots");
    let server = demo_server();
    let demo = demo(&fx, &server);
    fx.config(&format!(
        "{}[services.demo.projects.\"acme/foo\"]\n",
        demo.table
    ));
    // Both files are links to files that the session can write.
    for (path, name) in [
        (FILE, "config.toml"),
        ("~/.config/agents-bunker/services/demo.toml", "demo.toml"),
    ] {
        let target = fx.write(project.join(name), &fx.read(path));
        fx.link(target, path);
    }
    let before = fx.home_state();
    let _gateway = fx.gateway(&[demo.port]);

    let can = fx.can(
        &project,
        &[
            "grep -q version ~/.config/agents-bunker/config.toml",
            "grep -q version ~/.config/agents-bunker/services/demo.toml",
            "touch other && rm other",
            "echo >> ~/.config/agents-bunker/config.toml",
            "echo >> ~/.config/agents-bunker/services/demo.toml",
            "echo >> config.toml",
            "echo >> demo.toml",
            "echo > new && mv -f new config.toml",
            "rm -f demo.toml && test ! -e demo.toml",
            "echo > ~/.config/agents-bunker/services/new.toml",
            "mkdir ~/.config/agents-bunker/agents",
            "rm ~/.config/agents-bunker/config.toml",
        ],
    );

    assert_eq!(can[..3], [true; 3]);
    assert_eq!(can[3..], [false; 9]);
    let after = fx.home_state();
    for (path, state) in &before {
        if path.is_file() {
            assert_eq!(after.get(path), Some(state), "{}", path.display());
        }
    }
    let push = || {
        send_json(
            "POST",
            demo.port,
            "/api/projects/acme%2Ffoo/commits",
            &json!({}),
        )
    };
    push().is(403).says(&["services.demo.allow.push"]);
    assert_eq!(note(demo.port, "acme/foo"), 200);
}

/// A command cannot rename the folder of the file behind the link.
fn folder_of_the_configuration_stays() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/dots");
    let open = fx.mkdir("~/open");
    let closed = fx.mkdir("~/closed");
    fx.config("[jail]\nwritable = [\"~/open\"]\n");
    let text = fx.read(FILE);
    let target = fx.write(project.join("conf/config.toml"), &text);
    fx.link(&target, FILE);

    let mut session = fx.session(&project);
    fx.stays_in_place(&mut session, project.join("conf"));
    let new = text.replace("~/open", "~/closed");
    let write = format!("mkdir -p conf && echo '{new}' > conf/config.toml");
    assert!(!session.can(&write), "a write of a new file passed");
    drop(session);
    assert_eq!(fx.read(&target), text);

    let commands = ["echo a > ~/open/a", "echo a > ~/closed/a"];
    assert_eq!(fx.can(&project, &commands), [true, false]);
    assert!(open.join("a").exists() && !closed.join("a").exists());

    // A second link on the way stops the start.
    let real = fx.write(project.join("real.toml"), &text);
    fx.link(&real, &target);
    fx.jail(&project, "echo ran > ran")
        .go()
        .exits(78)
        .stderr_says(&["dots/conf/config.toml"]);
    assert!(!project.join("ran").exists(), "the command ran");
}

/// VERIFIES config:most-specific-level-wins
#[test]
fn most_specific_level_wins() {
    let fx = Fixture::new();
    let server = demo_server();
    let demo = demo(&fx, &server);
    let gateway = |user: &str, foo: &str| {
        fx.config(&format!(
            "{}{user}[services.demo.projects.\"acme/foo\"]\n{foo}[services.demo.projects.\"acme/bar\"]\n",
            demo.table
        ));
        let _gateway = fx.gateway(&[demo.port]);
        [note(demo.port, "acme/foo"), note(demo.port, "acme/bar")]
    };

    assert_eq!(gateway("", ""), [200, 200]);
    assert_eq!(gateway("allow.notes = false\n", ""), [403, 403]);
    assert_eq!(
        gateway("allow.notes = false\n", "allow.notes = true\n"),
        [200, 403]
    );
    assert_eq!(gateway("", "allow.notes = false\n"), [403, 200]);
}

/// VERIFIES config:unknown-key-is-an-error
#[test]
fn unknown_key_is_an_error() {
    let fx = Fixture::new();
    let (_, token) = token_file(&fx, "github");
    let planted = fx.secret("value");
    let github = format!("[services.github]\ntoken = {token}\n");

    fx.config(&format!(
        "tools = [\"uv\"]\n\n[jail]\nread_only = [\"~/docs\"]\n\n[services.github]\ntoken = {token}\n\n[services.github.allow]\nmerge = false\nisues = false\n"
    ));
    assert_eq!(line_of(&fx, "isues"), 12);
    for command in [&["config", "list"][..], &["service", "list"]] {
        fx.ab(command)
            .go()
            .exits(78)
            .stderr_says(&["isues", "config.toml", "agents-bunker doctor config"])
            .names_line(12);
    }
    let project = fx.repository("~/Projects/foo");
    fx.jail(&project, RUNS)
        .go()
        .exits(78)
        .stderr_says(&["isues"])
        .never_says(&[RAN]);

    // A mark, the words that the message names, and the text of the line. The
    // program never repeats the planted value.
    let cases = [
        ("nope", "nope", "nope = 1\n".to_owned()),
        (
            "projects = 1",
            "jail.projects",
            "[jail]\nprojects = 1\n".to_owned(),
        ),
        (
            "port =",
            "integer",
            format!("[services.github]\nport = \"{planted}\"\ntoken = {token}\n"),
        ),
        (
            "merge =",
            "boolean",
            format!("{github}allow.merge = \"{planted}\"\n"),
        ),
        (
            "port =",
            "services.github.port",
            format!("[services.github]\nport = 80\ntoken = {token}\n"),
        ),
        (
            "write_projects",
            "docs/relative",
            "[jail]\nwrite_projects = [\"docs/relative\"]\n".to_owned(),
        ),
        (
            "tools",
            "no-such-tool",
            "tools = [\"no-such-tool\"]\n".to_owned(),
        ),
        (
            "[services.work]",
            "services.work.url",
            format!("[services.work]\ntemplate = \"jira\"\ntoken = {token}\n"),
        ),
    ];
    for (mark, words, text) in cases {
        fx.config(&text);
        fx.ab(&["config", "list"])
            .go()
            .exits(78)
            .stderr_says(&[words, "config.toml", "agents-bunker doctor config"])
            .names_line(line_of(&fx, mark));
    }

    fx.config(&github);
    fx.ab(&["config", "list"]).go().exits(0);
}

/// VERIFIES config:secret-in-the-configuration-is-an-error
#[test]
fn secret_in_the_configuration_is_an_error() {
    let fx = Fixture::new();
    let planted = fx.secret("pasted");
    let token = format!("token = {}\n", token_file(&fx, "jira").1);

    for (service, key, value, more) in [
        ("github", "token", planted.clone(), ""),
        ("github", "signing_key", planted.clone(), ""),
        (
            "jira",
            "url",
            format!("https://ada:{planted}@jira.example"),
            &token,
        ),
        (
            "jira",
            "url",
            format!("https://jira.example/?key={planted}"),
            &token,
        ),
        (
            "jira",
            "url",
            format!("https://jira.example/#{planted}"),
            &token,
        ),
        (
            "storage",
            "remote",
            format!("cloud,pass={planted}:backup"),
            "",
        ),
    ] {
        fx.config(&format!(
            "[services.{service}]\n{key} = \"{value}\"\n{more}"
        ));
        for command in [["doctor", "config"], ["config", "list"]] {
            fx.ab(&command)
                .go()
                .exits(78)
                .says(&[&format!("services.{service}.{key}"), "file", "command"])
                .names_line(3);
        }
    }

    // The contract refuses these forms, and the error shows only the place.
    let github = format!(
        "[services.github]\ntoken = {}\n",
        token_file(&fx, "github").1
    );
    let project = |name: &str| format!("{github}[services.github.projects.\"{name}\"]\n");
    for text in [
        format!("[services.storage]\nremote = \"cloud://{planted}\"\n"),
        project(&format!("https://ada:{planted}@git.example/acme/foo")),
        project(&format!("git.example:{planted}/foo")),
    ] {
        fx.config(&text);
        for command in [["doctor", "config"], ["config", "list"]] {
            fx.ab(&command)
                .go()
                .exits(78)
                .says(&["config.toml"])
                .names_line(line_of(&fx, &planted));
        }
    }

    // These values are visible by choice.
    let address = "https://ada:word@git.example/?key=word#word";
    fx.config(&format!(
        "[jail.env]\nA = \"{address}\"\n[projects.\"~/Projects/foo\".env]\nB = \"{address}\"\n\
         {github}push_help = \"{address}\"\n"
    ));
    fx.ab(&["config", "list"]).go().exits(0);

    // A token of digits with no quotes is a number that TOML cannot hold.
    let digits = "73829104658203947561029384756";
    fx.guard(&digits[..8]);
    fx.guard(&digits[digits.len() - 8..]);
    fx.config(&format!("[services.github]\ntoken = {digits}\n"));
    for command in [["doctor", "config"], ["config", "list"]] {
        fx.ab(&command).go().exits(78);
    }
}

/// VERIFIES config:gateway-applies-a-change-at-once
#[test]
fn gateway_applies_a_change_at_once() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    let server = demo_server();
    let demo = demo(&fx, &server);
    let text = |allow: bool| {
        format!(
            "version = 1\n{}[services.demo.projects.\"acme/foo\"]\nallow.notes = {allow}\n",
            demo.table
        )
    };
    fx.write(FILE, &text(true));
    let mut gateway = fx.gateway(&[demo.port]);
    let mut session = fx.session(&project);
    assert_eq!(note(demo.port, "acme/foo"), 200);
    let becomes = |status: u16, what: &str| {
        until(APPLIED, what, || {
            (note(demo.port, "acme/foo") == status).then_some(())
        });
    };

    fx.write(FILE, &text(false));
    becomes(403, "the gateway refuses the note");
    assert!(session.can("true"), "the session ended");

    // An editor writes a new file and puts it in place of the old one.
    let new = fx.write("~/.config/agents-bunker/new", &text(true));
    fs::rename(new, fx.path(FILE)).expect("a new file");
    becomes(200, "the gateway passes the note");

    // A configuration manager moves a link to another file.
    fx.link(fx.write("~/store/one", &text(false)), FILE);
    becomes(403, "the gateway follows the link");
    fx.link(fx.write("~/store/two", &text(true)), FILE);
    becomes(200, "the gateway follows the new link");

    let file = "~/.config/agents-bunker/services/demo.toml";
    let changed = fx.read(file).replace(
        "/api/projects/{project}/notes",
        "/api/projects/{project}/remarks",
    );
    fx.write(file, &changed);
    becomes(403, "the gateway reads the service file");
    assert!(session.can("true"), "the session ended");
    assert!(gateway.process.ended().is_none(), "the gateway ended");
}

/// VERIFIES config:broken-change-keeps-the-last-good
#[test]
fn broken_change_keeps_the_last_good() {
    let fx = Fixture::new();
    let server = demo_server();
    let demo = demo(&fx, &server);
    let good = format!(
        "{}[services.demo.projects.\"acme/foo\"]\n[services.demo.projects.\"acme/bar\"]\nallow.notes = false\n",
        demo.table
    );
    fx.config(&good);
    let _gateway = fx.gateway(&[demo.port]);
    let decisions = || [note(demo.port, "acme/foo"), note(demo.port, "acme/bar")];
    assert_eq!(decisions(), [200, 403]);

    let broken = fx.config(&format!("{good}[jail]\nhidden = [\"~/open\n"));

    // A change needs up to 5 seconds, so a wrong one shows after that time.
    throughout(
        APPLIED + Duration::from_secs(1),
        "the decisions stay",
        || decisions() == [200, 403],
    );
    fx.ab(&["doctor", "config"])
        .go()
        .exits(78)
        .says(&[broken.to_str().unwrap()])
        .names_line(line_of(&fx, "~/open"));
}

/// VERIFIES config:jail-change-applies-to-the-next-session
#[test]
fn jail_change_applies_to_the_next_session() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    fx.mkdir("~/notes");
    let write = "echo text > ~/notes/new";
    let mut session = fx.session(&project);
    assert!(!session.can(write));

    fx.config("[jail]\nwritable = [\"~/notes\"]\n");

    let mut next = fx.session(&project);
    assert!(next.can(write), "the next session cannot write");
    assert_eq!(fx.read("~/notes/new"), "text\n");
    assert!(!session.can("echo more >> ~/notes/new"));
    assert_eq!(fx.read("~/notes/new"), "text\n");
}

/// VERIFIES config:list-shows-values-and-sources
#[test]
fn list_shows_values_and_sources() {
    let fx = Fixture::new();
    let (_, token) = token_file(&fx, "github");
    fx.catalog(
        "tools/hammer",
        "description = \"A tool\"\nkind = \"tool\"\n\n[env]\nHAMMER = \"steel\"\n",
    );
    let file = fx.config(&format!(
        "tools = [\"hammer\"]\n\n[jail.env]\nEDITOR = \"vi\"\n\n[services.github]\ntoken = {token}\n\n\
         [services.github.allow]\nissues = false\n\n[services.github.projects.\"acme/foo\".allow]\npush = true\n"
    ));
    let user = |text: &str| format!("{}:{}", file.display(), line_of(&fx, text));

    let args = ["config", "list", "--project", "acme/foo"];
    let found = lines(fx.ab(&args).go());

    let has = |level: &str, origin: &str, value: &str| {
        let line = [level, origin, value].map(str::to_owned);
        assert!(found.contains(&line), "no line {line:?}: {found:#?}");
    };
    has(
        "user",
        &user("issues"),
        "services.github.allow.issues=false",
    );
    has("project", &user("push"), "services.github.allow.push=true");
    has("user", &user("EDITOR"), "jail.env.EDITOR=\"vi\"");
    has("session", &user("EDITOR"), "session.env.EDITOR=\"vi\"");
    has(
        "default",
        "-",
        "personal_values.folder=\"~/.config/project-env\"",
    );
    has("default", "-", "services.github.key_created=<unset>");
    let hammer = fx.path("~/.config/agents-bunker/tools/hammer.toml");
    has(
        "session",
        &format!("{}:6", hammer.display()),
        "session.env.HAMMER=\"steel\"",
    );
    let merge: Vec<_> = found
        .iter()
        .filter(|[_, _, value]| value.starts_with("services.github.allow.merge="))
        .collect();
    assert_eq!(merge.len(), 1, "{merge:?}");
    assert_eq!(
        (merge[0][0].as_str(), merge[0][2].as_str()),
        ("default", "services.github.allow.merge=true")
    );
    let (name, line) = merge[0][1].split_once(':').expect("a file and a line");
    let shipped = fx.ab(&["catalog", "view", name]).go().exits(0).stdout;
    let line: usize = line.parse().expect("a line");
    assert_eq!(name, "services/github");
    assert!((1..=shipped.lines().count()).contains(&line));

    // The settings come first, each group in the order of its keys.
    let groups: Vec<bool> = found.iter().map(|[level, ..]| level == "session").collect();
    assert!(groups.is_sorted(), "{found:#?}");
    for group in [false, true] {
        let keys: Vec<Vec<&str>> = found
            .iter()
            .filter(|[level, ..]| (level == "session") == group)
            .map(|[_, _, value]| value.split('=').next().expect("a key").split('.').collect())
            .collect();
        assert!(keys.is_sorted(), "{keys:#?}");
    }

    // The two forms hold the same lines.
    let object = fx
        .ab(&[&args[..], &["--json"]].concat())
        .go()
        .exits(0)
        .json();
    assert_eq!(
        object["context"],
        json!({ "project": null, "repository": "acme/foo", "service": null })
    );
    let mut same = Vec::new();
    for (table, session) in [("settings", false), ("session_env", true)] {
        for entry in object[table].as_array().expect("a list") {
            let text = |key: &str| entry[key].as_str().map(str::to_owned);
            let origin = match (text("origin"), entry["line"].as_u64()) {
                (None, _) => "-".to_owned(),
                (Some(origin), None) => origin,
                (Some(origin), Some(line)) => format!("{origin}:{line}"),
            };
            let level = if session {
                "session".to_owned()
            } else {
                assert_eq!(entry["secret"], false, "{entry}");
                text("level").expect("a level")
            };
            same.push([level, origin, text("key").expect("a key")]);
        }
    }
    let plain: Vec<[String; 3]> = found
        .iter()
        .map(|[level, origin, value]| {
            let key = value.split('=').next().expect("a key");
            [level.clone(), origin.clone(), key.to_owned()]
        })
        .collect();
    assert_eq!(same, plain);
    let value = |table: &str, key: &str| {
        let entries = object[table].as_array().expect("a list");
        let entry = entries.iter().find(|entry| entry["key"] == key);
        entry.map(|entry| entry["value"].clone())
    };
    assert_eq!(
        [
            value("settings", "services.github.allow.push"),
            value("settings", "services.github.key_created"),
            value("session_env", "session.env.HAMMER"),
        ],
        [Some(json!(true)), Some(Value::Null), Some(json!("steel"))]
    );

    // A prefix is one or more whole parts of a key.
    let part = lines(fx.ab(&["config", "list", "services.github.allow"]).go());
    assert!(
        !part.is_empty()
            && part
                .iter()
                .all(|[_, _, value]| value.starts_with("services.github.allow.")),
        "{part:?}"
    );
    fx.ab(&["config", "list", "jai"])
        .go()
        .exits(64)
        .stderr_says(&["agents-bunker config options"]);
}

/// VERIFIES config:context-comes-from-the-folder
#[test]
fn context_comes_from_the_folder() {
    const PUSH: &str = "services.github.allow.push";
    let fx = Fixture::new();
    let (_, token) = token_file(&fx, "both");
    fx.config(&format!(
        "[services.github]\ntoken = {token}\n[services.github.projects.\"acme/foo\"]\nallow.push = true\n\
         [services.gitlab]\ntoken = {token}\n[services.gitlab.projects.\"acme/foo\"]\nallow.push = true\n"
    ));
    let clone = fx.repository("~/Projects/foo");
    let origin = "https://github.com/acme/foo.git";
    fx.git(&clone, &["remote", "add", "origin", origin]);
    let other = fx.repository("~/Projects/other");
    let get = |folder: &std::path::Path, key: &str, more: &[&str]| {
        let args = [&["config", "get", key], more].concat();
        let line = fx.ab(&args).dir(folder).go().exits(0).stdout;
        line.trim_end()
            .rsplit('=')
            .next()
            .expect("a value")
            .to_owned()
    };

    assert_eq!(get(&clone, PUSH, &[]), "true");
    assert_eq!(get(&clone, PUSH, &["--general"]), "false");
    assert_eq!(get(&other, PUSH, &[]), "false");
    let folder = clone.to_str().unwrap();
    for project in [folder, "~/Projects/foo", "../foo", "acme/foo"] {
        assert_eq!(
            get(&other, PUSH, &["--project", project]),
            "true",
            "{project}"
        );
    }
    assert_eq!(get(&clone, PUSH, &["--project", "."]), "true");
    assert_eq!(get(&clone, PUSH, &["--project", "acme/bar"]), "false");

    // The name counts in each service, and the folder in one.
    let gitlab = "services.gitlab.allow.push";
    assert_eq!(get(&clone, gitlab, &[]), "false");
    assert_eq!(get(&clone, gitlab, &["--project", "acme/foo"]), "true");

    let context = |more: &[&str]| {
        let args = [&["config", "list", "--json"], more].concat();
        fx.ab(&args).dir(&clone).go().exits(0).json()["context"].clone()
    };
    assert_eq!(
        context(&[]),
        json!({ "project": folder, "repository": "acme/foo", "service": "github" })
    );
    assert_eq!(
        context(&["--general"]),
        json!({ "project": null, "repository": null, "service": null })
    );

    // A git hook has this variable, and the folder decides.
    let list = fx.ab(&["config", "list", "--json"]).dir(&clone);
    let list = list.env("GIT_DIR", other.join(".git")).go().exits(0);
    assert_eq!(list.json()["context"], context(&[]));

    fx.write("~/Projects/broken/.git", "gitdir: ../gone\n");
    for more in [
        &["--project", "~/Projects/none"][..],
        &["--project", "~/Projects/broken"],
        &["--project", "github.com:acme/foo"],
        &["--project", "acme/foo", "--general"],
    ] {
        for command in [
            &["config", "list"][..],
            &["config", "get", PUSH],
            &["doctor", "config"],
        ] {
            fx.ab(&[command, more].concat()).dir(&clone).go().exits(64);
        }
    }
}

/// VERIFIES config:get-shows-replaced-values
#[test]
fn get_shows_replaced_values() {
    let fx = Fixture::new();
    let (_, token) = token_file(&fx, "github");
    fx.config(&format!(
        "[jail.env]\nEDITOR = \"vi\"\nPAGER = \"cat\"\n[services.github]\ntoken = {token}\n[services.github.allow]\nmerge = false # user\n\
         [services.github.projects.\"acme/*\".allow]\nmerge = true # each\n\
         [services.github.projects.\"acme/foo\".allow]\nmerge = false # foo\n"
    ));
    let get = |key: &str, more: &[&str]| {
        lines(fx.ab(&[&["config", "get", key], more].concat()).go())
            .into_iter()
            .map(|[level, origin, value]| {
                let line = origin.rsplit(':').next().expect("a line").parse::<usize>();
                (level, line.ok(), value)
            })
            .collect::<Vec<_>>()
    };
    let key = "services.github.allow.merge";
    let line = |level: &str, text: &str, value: &str| {
        (
            level.to_owned(),
            Some(line_of(&fx, text)),
            format!("{key}={value}"),
        )
    };

    let all = get(key, &["--all-levels", "--project", "acme/foo"]);

    assert_eq!(all.len(), 4, "{all:?}");
    assert_eq!(
        all[..3],
        [
            line("project", "# foo", "false"),
            line("project", "# each", "true"),
            line("user", "# user", "false"),
        ]
    );
    assert_eq!(
        (all[3].0.as_str(), all[3].2.as_str()),
        ("default", "services.github.allow.merge=true")
    );
    assert_eq!(get(key, &["--project", "acme/foo"]), all[..1]);
    let bar = get(key, &["--project", "acme/bar"]);
    assert_eq!(bar, [line("project", "# each", "true")]);

    let object = fx
        .ab(&[
            "config",
            "get",
            key,
            "--all-levels",
            "--project",
            "acme/foo",
            "--json",
        ])
        .go()
        .exits(0)
        .json();
    let levels: Vec<&Value> = object["settings"]
        .as_array()
        .expect("the settings")
        .iter()
        .map(|entry| &entry["level"])
        .collect();
    assert_eq!(levels, ["project", "project", "user", "default"]);
    assert_eq!(object["session_env"], json!([]));

    let table = get("jail.env", &[]);
    let values: Vec<&str> = table.iter().map(|(_, _, value)| value.as_str()).collect();
    assert_eq!(values, ["jail.env.EDITOR=\"vi\"", "jail.env.PAGER=\"cat\""]);
    let table = get("session.env.EDITOR", &[]);
    assert_eq!(table[0].2, "session.env.EDITOR=\"vi\"");
    fx.config("");
    let empty = fx.ab(&["config", "get", "jail.env"]).go().exits(0).stdout;
    assert_eq!(empty, "default\t-\tjail.env={}\n");
    for key in ["jail.nope", "services.jira.port", "session.env.NOPE"] {
        fx.ab(&["config", "get", key])
            .go()
            .exits(64)
            .stderr_says(&["agents-bunker config options"]);
    }
}

/// VERIFIES config:options-lists-every-setting
#[test]
fn options_lists_every_setting() {
    const JAIL: [&str; 10] = [
        "jail.env",
        "jail.hidden",
        "jail.masked",
        "jail.projects",
        "jail.protected",
        "jail.protected_project_files",
        "jail.read_only",
        "jail.remove_env",
        "jail.writable",
        "jail.write_projects",
    ];
    const OTHERS: [&str; 27] = [
        "version",
        "agents",
        "tools",
        "projects.\"<folder>\".env",
        "projects.\"<folder>\".large_files.tool",
        "projects.\"<folder>\".large_files.storage",
        "personal_values.folder",
        "doctor.credential_paths",
        "doctor.socket_paths",
        "doctor.secret_names",
        "services.<name>.template",
        "services.<name>.url",
        "services.<name>.port",
        "services.<name>.allow.<action>",
        "services.<name>.projects.\"<project>\".allow.<action>",
        "services.<name>.client_settings",
        "services.<name>.push_help",
        "services.<name>.settings.<key>",
        "services.<name>.token",
        "services.<name>.signing_key",
        "services.<name>.rotate",
        "services.<name>.key",
        "services.<name>.key_created",
        "services.<name>.remote",
        "services.<name>.rclone_config",
        "services.<name>.encrypted",
        "services.<name>.permanent_delete",
    ];
    let fx = Fixture::new();
    let options = |more: &[&str]| {
        let text = fx
            .ab(&[&["config", "options"], more].concat())
            .go()
            .exits(0)
            .stdout;
        text.lines()
            .map(|line| line.split('\t').map(str::to_owned).collect::<Vec<_>>())
            .collect::<Vec<_>>()
    };
    let keys = |lines: &[Vec<String>]| lines.iter().map(|line| line[0].clone()).collect::<Vec<_>>();

    let jail = options(&["jail"]);
    let all = options(&[]);

    assert_eq!(keys(&jail), JAIL);
    // The order is the one of each part of the key.
    let mut expected: Vec<&str> = [&JAIL[..], &OTHERS].concat();
    expected.sort_by_key(|key| key.split('.').collect::<Vec<_>>());
    assert_eq!(keys(&all), expected);
    for line in &all {
        assert_eq!(line.len(), 5, "{line:?}");
        assert!(line.iter().all(|field| !field.is_empty()), "{line:?}");
        assert!(line[1] != "-" && line[4] != "-", "{line:?}");
    }
    let projects = &jail[3];
    assert_eq!(projects[3], "[\"~/Projects\"]");

    let object = fx.ab(&["config", "options", "--json"]).go().exits(0).json();
    let entries = object["options"].as_array().expect("the options");
    let same: Vec<&str> = entries
        .iter()
        .filter_map(|entry| entry["key"].as_str())
        .collect();
    assert_eq!(same, keys(&all));
    for entry in entries {
        assert_eq!(entry["secret"], false, "{entry}");
        for key in ["type", "description"] {
            assert!(
                entry[key].as_str().is_some_and(|text| !text.is_empty()),
                "{entry}"
            );
        }
        for key in ["accepted", "default"] {
            assert!(entry.get(key).is_some(), "{entry} has no {key}");
        }
    }

    // An argument can hold a real name, and an entry selects its table.
    assert_eq!(
        keys(&options(&["services.github.port"])),
        ["services.<name>.port"]
    );
    assert_eq!(keys(&options(&["jail.env.FOO"])), ["jail.env"]);
    for wrong in ["jai", "session.env"] {
        fx.ab(&["config", "options", wrong])
            .go()
            .exits(64)
            .stderr_says(&["agents-bunker config options"]);
    }
}

/// VERIFIES config:reads-work-on-both-sides
#[test]
fn reads_work_on_both_sides() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    let origin = "https://github.com/acme/foo.git";
    fx.git(&project, &["remote", "add", "origin", origin]);
    let (_, token) = token_file(&fx, "github");
    fx.config(&format!(
        "tools = [\"uv\"]\n[jail.env]\nEDITOR = \"vi\"\n[services.github]\ntoken = {token}\n\
         [services.github.projects.\"acme/foo\".allow]\npush = true\n"
    ));
    fx.setup();

    for command in [
        "config list --json",
        "config list",
        "config get services.github.allow.push --all-levels",
        "config options",
        "config migrate",
        "service list --json",
        "service explain POST https://github.com/acme/foo.git/git-receive-pack --json",
        "catalog list --json",
        "catalog view services/github",
    ] {
        let words: Vec<&str> = command.split(' ').collect();
        let host = fx.ab(&words).dir(&project).go().exits(0).stdout;
        assert_ne!(host, "", "{command}");
        let jail = fx.jail(&project, &format!("\"$AB\" {command}")).go();
        assert_eq!(jail.exits(0).stdout, host, "{command}");
    }
}

/// VERIFIES config:migrate-prints-the-current-format
#[test]
fn migrate_prints_the_current_format() {
    let fx = Fixture::new();
    let (_, token) = token_file(&fx, "github");
    fx.config(&format!(
        "tools = [\"uv\"]\n[jail]\nhidden = [\"~/docs\"]\n[services.github]\ntoken = {token}\n\
         [services.github.projects.\"acme/foo\".allow]\npush = true\n"
    ));
    let text = fx.read(FILE);
    fx.link(fx.write("~/store/config.toml", &text), FILE);
    let before = fx.home_state();

    // The current format is the first one, so no older file exists.
    let outcome = fx.ab(&["config", "migrate"]).go().exits(0);

    assert_eq!(fx.home_state(), before);
    let parse = |text: &str| text.parse::<Table>().expect("a TOML file");
    assert_eq!(parse(&outcome.stdout), parse(&text));
    let list = || fx.ab(&["config", "list"]).go().exits(0).stdout;
    let old = list();
    fx.write("~/store/config.toml", &outcome.stdout);
    let values = |text: &str| {
        text.lines()
            .map(|line| line.rsplit('\t').next().expect("a value").to_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(values(&list()), values(&old));
}
