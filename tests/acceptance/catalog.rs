//! The tests of `SPEC-catalog.md`.

use std::fmt::Write as _;
use std::path::Path;

use serde_json::{Value, json};
use toml::Table;

use crate::support::Fixture;
use crate::support::fixture::{RAN, RUNS};
use crate::support::forge::shipped_file;
use crate::support::http::get;
use crate::support::service::{DEMO, demo_server, service, settings, token_file};
use crate::support::storage::Storage;

/// The entries of the catalog.
#[track_caller]
fn entries(fx: &Fixture) -> Vec<Value> {
    let object = fx.ab(&["catalog", "list", "--json"]).go().exits(0).json();
    object["entries"].as_array().expect("the entries").clone()
}

/// The name of an entry, as `catalog view` takes it.
fn full_name(entry: &Value) -> String {
    let text = |key: &str| entry[key].as_str().expect("a text").to_owned();
    format!("{}/{}", text("kind"), text("name"))
}

/// A configuration that enables each shipped service and tool.
fn everything(fx: &Fixture, entries: &[Value]) -> String {
    let (_, token) = token_file(fx, "all");
    let mut text = String::new();
    let tools: Vec<&str> = entries
        .iter()
        .filter(|entry| entry["kind"] == "tools")
        .filter(|entry| shipped_file(fx, &full_name(entry))["kind"].as_str() == Some("tool"))
        .map(|entry| entry["name"].as_str().expect("a name"))
        .collect();
    writeln!(text, "tools = {tools:?}\nagents = [\"claude\", \"codex\"]").expect("a text");
    for entry in entries.iter().filter(|entry| entry["kind"] == "services") {
        let name = entry["name"].as_str().expect("a name");
        let file = shipped_file(fx, &full_name(entry));
        let lines = match name {
            "storage" => {
                text.push_str(&Storage::new(fx, name).table);
                continue;
            }
            "gitolite" => {
                "url = \"ssh://git@git.example:22\"\nkey = \"~/.ssh/id_ed25519\"\n".to_owned()
            }
            _ if file.contains_key("url") => format!("token = {token}\n"),
            _ => format!("url = \"https://{name}.example\"\ntoken = {token}\n"),
        };
        write!(text, "[services.{name}]\n{lines}").expect("a text");
        text.push_str(&settings(&file, name));
    }
    text
}

/// VERIFIES catalog:every-entry-is-a-readable-file
#[test]
fn every_entry_is_a_readable_file() {
    let fx = Fixture::new();
    let shipped = entries(&fx);
    for kind in ["services", "tools", "agents", "checks"] {
        assert!(
            shipped.iter().any(|entry| entry["kind"] == kind),
            "the catalog has no {kind}"
        );
    }
    fx.config(&everything(&fx, &shipped));
    let before = fx.ab(&["service", "list"]).go().exits(0).stdout;

    for entry in &shipped {
        let name = full_name(entry);
        let text = fx.ab(&["catalog", "view", &name]).go().exits(0).stdout;
        let file: Table = text.parse().expect("a TOML file");
        assert_eq!(file["version"].as_integer(), Some(1), "{name}");
        assert!(
            !file["description"].as_str().expect("a text").is_empty(),
            "{name}"
        );
        fx.write(format!("~/.config/agents-bunker/{name}.toml"), &text);
    }

    // Each copy is in use, and the program accepts it.
    for entry in entries(&fx) {
        assert_eq!(entry["origin"], "user", "{entry}");
    }
    fx.ab(&["config", "list"]).go().exits(0);
    assert_eq!(fx.ab(&["service", "list"]).go().exits(0).stdout, before);
}

/// VERIFIES catalog:nothing-is-on-by-default
#[test]
fn nothing_is_on_by_default() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");

    let services = fx.ab(&["service", "list", "--json"]).go().exits(0).json();
    assert_eq!(services["services"], json!([]));
    let shipped = entries(&fx);
    for entry in shipped.iter().filter(|entry| entry["kind"] != "checks") {
        assert_eq!(entry["in_use"], false, "{entry}");
    }

    // No file of the catalog gives a session one of its variables.
    let mut variables = Vec::new();
    for entry in &shipped {
        let file = shipped_file(&fx, &full_name(entry));
        let tables = [
            file.get("env"),
            file.get("session").and_then(|part| part.get("env")),
        ];
        for table in tables
            .into_iter()
            .flatten()
            .filter_map(toml::Value::as_table)
        {
            variables.extend(table.keys().cloned());
        }
    }
    assert_ne!(variables, [""; 0], "no catalog file sets a variable");
    let session = fx.jail(&project, "env").go().exits(0).stdout;
    assert!(session.contains("AGENTS_BUNKER_JAIL=1"), "{session}");
    for name in variables {
        assert!(
            !session.contains(&format!("\n{name}=")),
            "{name}: {session}"
        );
    }
}

/// VERIFIES catalog:nothing-is-on-by-default
#[test]
fn gateway_with_no_service_opens_no_port() {
    let fx = Fixture::new();
    fx.gateway_listens_only_on(&[]);
}

/// VERIFIES catalog:user-file-replaces-the-shipped-one
#[test]
#[ignore = "proves that a file of the user replaces the shipped one whole; needs the release rule in the shipped GitHub file"]
fn user_file_replaces_the_shipped_one() {
    let fx = Fixture::new();
    let (_, token) = token_file(&fx, "github");
    fx.config(&format!(
        "tools = [\"uv\"]\n[services.github]\ntoken = {token}\n"
    ));
    let rules = || {
        let list = fx.ab(&["service", "list", "--json"]).go().exits(0).json();
        list["services"][0]["rules"]
            .as_array()
            .expect("the rules")
            .clone()
    };
    let shipped = rules();
    let mut file = shipped_file(&fx, "services/github");
    let list = file["rules"].as_array_mut().expect("the rules");
    let index = list
        .iter()
        .position(|rule| rule["action"].as_str() == Some("releases"))
        .expect("a rule for a release");
    list.remove(index);

    let copy = fx.write(
        "~/.config/agents-bunker/services/github.toml",
        &toml::to_string(&file).expect("a file"),
    );
    fx.catalog(
        "tools/uv",
        "description = \"My uv\"\nkind = \"tool\"\nenv = { MY_UV = \"mine\" }\n",
    );

    let mut expected = shipped;
    expected.remove(index);
    assert_eq!(rules(), expected);
    let line = fx
        .ab(&["config", "get", "services.github.allow.merge"])
        .go()
        .exits(0)
        .stdout;
    assert!(
        line.starts_with(&format!("default\t{}:", copy.display())),
        "{line}"
    );
    let view = |more: &[&str]| {
        let args = [&["catalog", "view", "services/github"], more].concat();
        fx.ab(&args).go().exits(0).stdout
    };
    assert_eq!(view(&[]), fx.read(&copy));
    assert_ne!(view(&["--shipped"]), fx.read(&copy));

    // The program joins no field of the shipped file to the file of the user.
    let project = fx.repository("~/Projects/foo");
    let session = fx.jail(&project, "env").go().exits(0).stdout;
    assert!(session.contains("\nMY_UV=mine\n"), "{session}");
    let shipped = shipped_file(&fx, "tools/uv");
    for name in shipped
        .get("env")
        .and_then(toml::Value::as_table)
        .into_iter()
        .flat_map(Table::keys)
    {
        assert!(
            !session.contains(&format!("\n{name}=")),
            "{name}: {session}"
        );
    }
}

/// VERIFIES catalog:update-keeps-user-files
#[test]
fn update_keeps_user_files() {
    let fx = Fixture::new();
    let (_, token) = token_file(&fx, "github");
    fx.config(&format!("[services.github]\ntoken = {token}\n"));
    let mut file = shipped_file(&fx, "services/github");
    let other = shipped_file(&fx, "services/jira");
    let checksum = |file: &Table| {
        let checksum = file.get("shipped_checksum").and_then(toml::Value::as_str);
        checksum.expect("a copy keeps a checksum").to_owned()
    };
    assert_ne!(checksum(&file), checksum(&other));
    let path = "~/.config/agents-bunker/services/github.toml";
    let status = || {
        let outcome = fx.ab(&["doctor", "config", "--json"]).go().exits(0);
        let object = outcome.json();
        let checks = object["checks"].as_array().expect("the checks");
        let check = checks
            .iter()
            .find(|check| check["id"] == "shipped-file-changed");
        check.map(|check| check["status"].clone())
    };

    let quiet = |file: &Table| {
        fx.write(path, &toml::to_string(file).expect("a file"));
        let status = status();
        assert!(
            status.as_ref().is_none_or(|status| status == "pass"),
            "{status:?} for {file}"
        );
    };

    // The user changed the copy, and the shipped file is still the same.
    file.insert("port".to_owned(), 29_999.into());
    quiet(&file);
    let mut unmarked = file.clone();
    unmarked.remove("shipped_checksum");
    quiet(&unmarked);

    // The copy comes from another shipped file than the current one.
    file.insert("shipped_checksum".to_owned(), checksum(&other).into());
    let text = toml::to_string(&file).expect("a file");
    fx.write(path, &text);

    assert_eq!(status(), Some(json!("warn")));
    fx.ab(&["doctor", "config"])
        .go()
        .exits(0)
        .says(&["shipped-file-changed", "services/github"]);
    assert_eq!(fx.read(path), text);
    let list = fx.ab(&["service", "list", "--json"]).go().exits(0).json();
    assert_eq!(list["services"][0]["port"], 29_999);
}

/// VERIFIES catalog:new-entry-needs-no-new-program
#[test]
fn new_entry_needs_no_new_program() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    let server = demo_server();
    let forgejo = service(&fx, "forgejo", &server.url, "", DEMO);
    fx.catalog(
        "tools/hammer",
        "description = \"A tool\"\nkind = \"tool\"\nshow = [\"~/.hammer/\"]\nenv = { HAMMER = \"steel\" }\n",
    );
    fx.write("~/.hammer/head", "heavy\n");
    fx.catalog(
        "agents/robot",
        "description = \"An agent\"\ncommand = \"robot\"\nargs = [\"--quiet\"]\nenv = { ROBOT = \"yes\" }\n",
    );
    fx.script("bin/robot", "#!/bin/sh\necho \"robot $* $ROBOT\"\n");
    fx.config(&format!(
        "tools = [\"hammer\"]\n[jail]\nshow = [\"{{bin}}/\"]\n{}",
        forgejo.table
    ));

    fx.ab(&["service", "list"]).go().exits(0).says(&[
        "forgejo",
        &server.url,
        &forgejo.port.to_string(),
    ]);
    fx.jail(&project, "cat ~/.hammer/head; echo $HAMMER")
        .go()
        .exits(0)
        .says(&["heavy\nsteel\n"]);
    let outcome = fx.ab(&["run", "--", "robot", "go"]).dir(&project).go();
    assert_eq!(outcome.exits(0).stdout, "robot --quiet go yes\n");
}

/// VERIFIES catalog:new-entry-needs-no-new-program
#[test]
fn new_service_is_served_by_its_rules() {
    let fx = Fixture::new();
    let server = demo_server();
    let forgejo = service(&fx, "forgejo", &server.url, "", DEMO);
    fx.config(&forgejo.table);
    let _gateway = fx.gateway(&[forgejo.port]);

    get(forgejo.port, "/api/a").is(200);
    get(forgejo.port, "/api/tokens/self")
        .is(403)
        .says(&["A token belongs to the user"]);
    assert_eq!(server.lines(), ["GET /api/a"]);
}

/// VERIFIES catalog:list-shows-each-entry
#[test]
fn list_shows_each_entry() {
    let fx = Fixture::new();
    let mine = fx.catalog(
        "tools/mine",
        "description = \"My own tool\"\nkind = \"tool\"\n",
    );
    // A file of the user with the name of a shipped file shows one time.
    let claude = fx.catalog(
        "agents/claude",
        "description = \"My own agent\"\nextends = \"claude\"\n",
    );
    fx.config("tools = [\"mine\", \"uv\"]\n");

    let entries = entries(&fx);
    let named = entries
        .iter()
        .filter(|entry| full_name(entry) == "agents/claude");
    assert_eq!(named.count(), 1, "{entries:?}");

    let of_user: Vec<&Value> = entries
        .iter()
        .filter(|entry| entry["origin"] != "shipped")
        .collect();
    let expected = |kind: &str, name: &str, path: &Path, used: bool| json!({ "kind": kind, "name": name, "origin": "user", "path": path.to_str().unwrap(), "in_use": used });
    let agent = expected("agents", "claude", &claude, false);
    let tool = expected("tools", "mine", &mine, true);
    assert_eq!(of_user.len(), 2, "{of_user:?}");
    assert!(
        of_user.contains(&&agent) && of_user.contains(&&tool),
        "{of_user:?}"
    );
    let used: Vec<String> = entries
        .iter()
        .filter(|entry| entry["in_use"] == true && entry["kind"] != "checks")
        .map(full_name)
        .collect();
    assert_eq!(used.len(), 2, "{used:?}");
    assert!(used.contains(&"tools/uv".to_owned()), "{used:?}");
    let shipped = entries.iter().filter(|entry| entry["origin"] == "shipped");
    for entry in shipped {
        assert_eq!(entry["path"], Value::Null, "{entry}");
    }

    let plain = fx.ab(&["catalog", "list"]).go().exits(0).stdout;
    for entry in &entries {
        let parts = ["kind", "name", "origin"].map(|key| entry[key].as_str().expect("a text"));
        assert!(
            plain
                .lines()
                .any(|line| parts.iter().all(|part| line.contains(part))),
            "no line shows {entry}: {plain}"
        );
    }
    let tools = fx.ab(&["catalog", "list", "tools", "--json"]).go().exits(0);
    let tools = tools.json();
    let expected: Vec<&Value> = entries
        .iter()
        .filter(|entry| entry["kind"] == "tools")
        .collect();
    assert_eq!(
        tools["entries"]
            .as_array()
            .expect("the entries")
            .iter()
            .collect::<Vec<_>>(),
        expected
    );
}

/// VERIFIES catalog:broken-entry-is-named
#[test]
fn broken_entry_is_named() {
    let fx = Fixture::new();
    let path = "~/.config/agents-bunker/services/demo.toml";
    let text = "version = 1\ndescription = \"A service\"\nport = 20001\nurl = \"http://demo.example\"\n\
        credential = { header = \"Authorization\", form = \"Bearer {token}\" }\n\
        test = { method = \"GET\", path = \"/\", status = 200 }\n\
        actions.read = { default = true, listed_only = false, covers = \"Each read\" }\n\n\
        [[rules]]\naction = \"read\"\nmethods = [\"GET\"]\npath = \"/**\"\n";
    let second =
        "[[rules]]\naction = \"never\"\nmethods = [\"delete\"]\npath = \"/**\"\nreason = \"No\"\n";
    let both = format!("{text}{second}");
    assert_eq!(both.lines().nth(8), Some("[[rules]]"));
    assert_eq!(both.lines().nth(14), Some("methods = [\"delete\"]"));
    fx.write(path, &both);
    let (_, token) = token_file(&fx, "demo");
    let table = format!("[services.demo]\ntoken = {token}\n");

    // No part of the configuration uses the file.
    fx.ab(&["config", "list"]).go().exits(0);

    fx.config(&table);
    let first = fx
        .ab(&["doctor", "config"])
        .go()
        .exits(78)
        .says(&["services/demo.toml", "reason"])
        .names_line(9);
    // One run can show both errors, or it says that it did not look at all.
    if !first.stdout.to_lowercase().contains("more checks follow") {
        first.names_line(15);
    }
    let project = fx.repository("~/Projects/foo");
    fx.jail(&project, RUNS)
        .go()
        .exits(78)
        .stderr_says(&["services/demo.toml", "reason"])
        .never_says(&[RAN])
        .names_line(9);

    // The user corrects the first error, and the next one shows.
    let next = format!("{text}reason = \"A read is open\"\n{second}");
    assert_eq!(next.lines().nth(15), Some("methods = [\"delete\"]"));
    fx.write(path, &next);
    fx.ab(&["doctor", "config"])
        .go()
        .exits(78)
        .says(&["services/demo.toml", "capital"])
        .names_line(16);

    fx.write(path, &next.replace("delete", "DELETE"));
    fx.ab(&["doctor", "config"]).go().exits(0);
}

/// VERIFIES catalog:broken-entry-is-named
#[test]
fn hosts_with_no_socket_is_an_error() {
    let fx = Fixture::new();
    let (_, token) = token_file(&fx, "demo");
    fx.config(&format!("[services.demo]\ntoken = {token}\n"));
    let doctor = |socket: &str| {
        let text = format!(
            "version = 1\ndescription = \"A service\"\nport = 20001\nurl = \"http://demo.example\"\n\
            hosts = {{ \"api.example.com\" = \"/api\" }}\n{socket}\
            credential = {{ header = \"Authorization\", form = \"Bearer {{token}}\" }}\n\
            test = {{ method = \"GET\", path = \"/\", status = 200 }}\n\
            actions.read = {{ default = true, listed_only = false, covers = \"Each read\" }}\n\n\
            [[rules]]\naction = \"read\"\nmethods = [\"GET\"]\npath = \"/**\"\nreason = \"Open\"\n"
        );
        fx.write("~/.config/agents-bunker/services/demo.toml", &text);
        fx.ab(&["doctor", "config"]).go()
    };

    for socket in ["", "socket = false\n"] {
        doctor(socket)
            .exits(78)
            .says(&["services/demo.toml", "hosts", "socket"])
            .names_line(5);
    }
    doctor("socket = true\n").exits(0);
}

/// VERIFIES catalog:broken-entry-is-named
#[test]
fn pattern_with_two_projects_is_an_error() {
    let fx = Fixture::new();
    let doctor = |path: &str| {
        let rule = format!(
            "[[rules]]\naction = \"read\"\nmethods = [\"GET\"]\npath = \"{path}\"\nreason = \"Open\"\n"
        );
        let demo = service(&fx, "demo", "http://demo.example", "", &rule);
        fx.config(&demo.table);
        let file = fx.read("~/.config/agents-bunker/services/demo.toml");
        let line = file.lines().position(|line| line.contains(path));
        let outcome = fx.ab(&["doctor", "config"]).go();
        (outcome, line.expect("the pattern") + 1)
    };

    let (outcome, line) = doctor("/projects/{project}/links/{project}");
    outcome
        .exits(78)
        .says(&["services/demo.toml", "{project}", "one time"])
        .names_line(line);
    doctor("/projects/{project}/links/*").0.exits(0);
}

/// VERIFIES catalog:broken-entry-is-named
#[test]
fn write_that_needs_no_listed_project_is_an_error() {
    let fx = Fixture::new();
    // It also gives the line of the action.
    let doctor = |projects: &str, listed_only: &str| {
        let body = format!(
            "[actions.write]\ndefault = true\n{listed_only}covers = \"Each write\"\n\n\
             [[rules]]\naction = \"write\"\nmethods = [\"POST\"]\npath = \"/items\"\nreason = \"Open\"\n"
        );
        let demo = service(&fx, "demo", "http://demo.example", projects, &body);
        fx.config(&demo.table);
        let file = fx.read("~/.config/agents-bunker/services/demo.toml");
        let head = file.lines().position(|line| line == "[actions.write]");
        let outcome = fx.ab(&["doctor", "config"]).go();
        (outcome, head.expect("the action") + 1)
    };
    let names = ["services/demo.toml", "write", "listed_only"];

    let (outcome, head) = doctor("", "listed_only = false\n");
    outcome
        .exits(78)
        .says(&names)
        .says(&["listed_only = true", "projects = false"])
        .names_line(head + 2);
    doctor("projects = false", "listed_only = false\n")
        .0
        .exits(0);
    let (outcome, head) = doctor("projects = false", "listed_only = true\n");
    outcome
        .exits(78)
        .says(&names)
        .says(&["only in a service with projects"])
        .names_line(head + 2);
    let (outcome, head) = doctor("projects = false", "");
    outcome.exits(78).says(&names).names_line(head);
}

/// VERIFIES catalog:broken-entry-is-named
#[test]
fn broken_agent_file_stops_each_command() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    fx.write(
        "~/.config/agents-bunker/agents/foo.toml",
        "version = 1\ndescription = \"An agent\"\nnope = true\ncommand = \"foo\"\n",
    );
    // No session of this user uses the file, a plain command included.
    for args in [
        &["run", "--", "sh", "-c", RUNS][..],
        &["run", "--profile", "claude", "--", "sh", "-c", RUNS],
        &["run", "--profile", "foo", "--", "sh", "-c", RUNS],
    ] {
        let outcome = fx.ab(args).dir(&project).go().exits(78);
        let outcome = outcome.never_says(&[RAN]).names_line(3);
        outcome.stderr_says(&["agents/foo.toml", "nope", "agents-bunker doctor config"]);
    }
    // The same holds for each other command that reads the configuration.
    let outcome = fx.ab(&["config", "list"]).go().exits(78).names_line(3);
    outcome.stderr_says(&["agents/foo.toml", "nope"]);
    // The diagnosis still runs, and names the error in its output.
    let outcome = fx.ab(&["doctor", "config"]).go().exits(78).names_line(3);
    outcome.says(&["agents/foo.toml", "nope"]);
}
