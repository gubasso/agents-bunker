//! The tests of `SPEC-services.md`.

use std::fmt::Write as _;
use std::fs;
use std::os::unix::fs::PermissionsExt;

use serde_json::{Value, json};

use crate::support::Fixture;
use crate::support::fixture::{Outcome, RAN, RUNS};
use crate::support::forge::{Forge, shipped_file};
use crate::support::http::{Answer, Server, get, send, send_json};
use crate::support::secure::StorageHost;
use crate::support::service::{DEMO, demo, demo_server, service, settings, token_file};
use crate::support::ssh::{SshServer, make_key};
use crate::support::storage::storage_table;

/// Requires that a text names the SSH server as the one that refused, and no
/// setting. The server has the name of its service or its address.
#[track_caller]
fn server_refused(text: &str) {
    let named = text.contains("127.0.0.1")
        || text
            .split(|letter: char| !letter.is_alphanumeric())
            .any(|word| word == "work");
    assert!(named, "no server: {text}");
    assert!(text.contains("refused"), "no refusal: {text}");
    assert!(!text.contains(".allow"), "a setting: {text}");
}

/// Requires a failure, and returns the outcome.
#[track_caller]
fn fails(outcome: Outcome) -> Outcome {
    assert_ne!(outcome.code, 0, "the command passed: {outcome:#?}");
    outcome
}

/// VERIFIES services:service-starts-from-a-template
#[test]
#[ignore = "proves that two services start from one template; needs the shipped GitLab file"]
fn service_starts_from_a_template() {
    let fx = Fixture::new();
    let (_, first) = token_file(&fx, "first");
    let (_, second) = token_file(&fx, "second");
    fx.config(&format!(
        r#"[services.home]
template = "gitlab"
url = "https://gitlab.home.example"
port = 18201
token = {first}

[services.work]
template = "gitlab"
url = "https://gitlab.work.example"
port = 18202
client_settings = false
token = {second}
"#
    ));

    let list = fx.ab(&["service", "list"]).go().exits(0);
    for text in [
        "home",
        "https://gitlab.home.example",
        "18201",
        "work",
        "https://gitlab.work.example",
        "18202",
    ] {
        assert!(
            list.stdout.contains(text),
            "{text} is not in the list: {list:#?}"
        );
    }
    let services = fx.ab(&["service", "list", "--json"]).go().exits(0).json()["services"].clone();
    let services = services.as_array().expect("a list");
    let find = |name: &str| {
        services
            .iter()
            .find(|service| service["name"] == name)
            .expect("the service")
    };
    assert_eq!(services.len(), 2);
    assert_eq!(
        (&find("home")["template"], &find("home")["port"]),
        (&json!("gitlab"), &json!(18201))
    );
    assert_eq!(
        (&find("work")["template"], &find("work")["port"]),
        (&json!("gitlab"), &json!(18202))
    );
    assert_eq!(find("work")["url"], "https://gitlab.work.example");

    // With no `template`, the name of the table is the name of the file.
    let demo = service(&fx, "demo", "http://127.0.0.1:1", "", DEMO);
    fx.config(&demo.table);
    let services = fx.ab(&["service", "list", "--json"]).go().exits(0).json()["services"].clone();
    assert_eq!(
        (&services[0]["template"], &services[0]["port"]),
        (&json!("demo"), &json!(demo.port))
    );
}

/// VERIFIES services:service-values-are-the-users
#[test]
#[ignore = "proves that a missing address of the user is named, and no shipped file holds one; needs the shipped gitolite file"]
fn service_values_are_the_users() {
    let fx = Fixture::new();
    let (_, source) = token_file(&fx, "jira");
    let file = shipped_file(&fx, "services/jira");
    let values = settings(&file, "work");
    fx.config(&format!(
        "[services.work]\ntemplate = \"jira\"\ntoken = {source}\n{values}"
    ));

    fx.ab(&["doctor", "config"])
        .go()
        .exits(78)
        .says(&["services.work.url", "missing"]);

    for name in ["jira", "git", "gitolite"] {
        let file = shipped_file(&fx, &format!("services/{name}"));
        assert_eq!(
            file.get("url"),
            None,
            "services/{name} holds the address of a server"
        );
    }
}

/// VERIFIES services:service-values-are-the-users
#[test]
#[ignore = "proves that an optional value takes its line along; needs optional settings of a service"]
fn value_that_the_user_can_leave_out_takes_its_line_along() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    let more = "settings = [\"app\"]\nsettings_optional = [\"login\", \"board\"]";
    let file = "[[session.files]]\npath = \"~/.config/demo/client\"\n\
                content = \"app: {settings.app}\\nlogin: {settings.login}\\nkind: plain\\nboard: {settings.board}\\n\"\n";
    let url = "http://127.0.0.1:1";
    let demo = service(&fx, "demo", url, more, &format!("{DEMO}\n{file}"));
    for (values, content) in [
        ("app = \"one\"\n", "app: one\nkind: plain\n"),
        (
            "app = \"one\"\nboard = 7\n",
            "app: one\nkind: plain\nboard: 7\n",
        ),
        (
            "app = \"one\"\nlogin = \"ada\"\nboard = 7\n",
            "app: one\nlogin: ada\nkind: plain\nboard: 7\n",
        ),
    ] {
        fx.config(&format!("{}[services.demo.settings]\n{values}", demo.table));
        fx.ab(&["doctor", "config"]).go().exits(0);
        let shown = fx.jail(&project, "cat ~/.config/demo/client").go();
        assert_eq!(shown.exits(0).stdout, content, "{values}");
    }

    // A name that the file does not hold is still an error.
    let other = format!("{}settings.nope = \"a\"\n", demo.table);
    fx.config(&other);
    fx.ab(&["doctor", "config"])
        .go()
        .exits(78)
        .says(&["services.demo.settings.nope"]);
}

/// VERIFIES services:each-action-is-a-setting
#[test]
#[ignore = "proves that a push passes only in the project that allows it; needs git through the gateway and the project permissions"]
fn each_action_is_a_setting() {
    let fx = Fixture::new();
    let forge = Forge::github(&fx);
    forge.repository(&fx, "acme/bar");
    fx.config(&format!(
        "{}[services.github.projects.\"acme/foo\".allow]\npush = true\n[services.github.projects.\"acme/bar\"]\n",
        forge.table
    ));
    let _gateway = fx.gateway(&[forge.port]);
    let push = |name: &str| {
        let origin = format!("https://github.com/acme/{name}.git");
        let clone = forge.clone(
            &fx,
            &format!("acme/{name}"),
            &origin,
            &format!("~/Projects/{name}"),
        );
        fx.jail(
            &clone,
            "git commit -q --allow-empty -m new && git push origin HEAD:refs/heads/new",
        )
        .go()
    };
    push("foo").exits(0);
    fails(push("bar")).stderr_says(&["services.github"]);
    assert_ne!(forge.branch(&fx, "acme/foo", "new"), "");
    assert_eq!(forge.branch(&fx, "acme/bar", "new"), "");
}

/// VERIFIES services:each-action-is-a-setting
#[test]
fn setting_refuses_what_the_file_allows() {
    const COMMENTS: &str = r#"[actions.comments]
default = true
listed_only = true
covers = "Write a comment"

[[rules]]
action = "comments"
methods = ["POST"]
path = "/repos/{project}/issues/*/comments"
reason = "A comment is daily work"
"#;
    let fx = Fixture::new();
    let server = demo_server();
    let demo = demo(&fx, &server);
    // A file of the user takes the place of the shipped one with this name.
    let github = service(&fx, "github", &server.url, "", COMMENTS);
    fx.config(&format!(
        "{}allow = {{ read = false }}\n[services.demo.projects.\"acme/foo\"]\nallow = {{ notes = false }}\n[services.demo.projects.\"acme/bar\"]\n{}allow = {{ comments = false }}\n[services.github.projects.\"acme/foo\"]\n",
        demo.table, github.table
    ));
    let _gateway = fx.gateway(&[demo.port, github.port]);
    let comment = "/repos/acme/foo/issues/1/comments";
    send_json("POST", github.port, comment, &json!({}))
        .is(403)
        .says(&["services.github.allow.comments"]);
    assert_eq!(server.lines(), [""; 0]);
    get(demo.port, "/api/a")
        .is(403)
        .says(&["services.demo.allow.read"]);
    send_json(
        "POST",
        demo.port,
        "/api/projects/acme/foo/notes",
        &json!({}),
    )
    .is(403);
    send_json(
        "POST",
        demo.port,
        "/api/projects/acme/bar/notes",
        &json!({}),
    )
    .is(200);
}

/// VERIFIES services:reads-pass-by-default
#[test]
#[ignore = "proves that a clone and an API read pass with no listed project; needs the forge API rules in the gateway"]
fn reads_pass_by_default() {
    let fx = Fixture::new();
    let forge = Forge::github(&fx);
    forge.repository(&fx, "other/lib");
    let work = fx.mkdir("~/Projects/work");
    fx.config(&forge.table);
    let _gateway = fx.gateway(&[forge.port]);

    fx.jail(
        &work,
        "git clone https://github.com/other/lib && gh api repos/other/lib/issues",
    )
    .go()
    .exits(0);

    assert_eq!(fx.read(work.join("lib/README.md")), "a project\n");
    assert!(
        forge
            .api
            .lines()
            .contains(&"GET /repos/other/lib/issues".to_owned()),
        "{:?}",
        forge.api.lines()
    );
}

/// VERIFIES services:writes-need-a-listed-project
#[test]
fn writes_need_a_listed_project() {
    let fx = Fixture::new();
    let server = demo_server();
    let demo = demo(&fx, &server);
    fx.config(&format!(
        r#"{}allow = {{ notes = true, push = true }}
[services.demo.projects."acme/*"]
allow = {{ push = false }}
[services.demo.projects."acme/foo"]
allow = {{ push = true }}
[services.demo.projects."acme/bar"]
allow = {{ notes = false }}
"#,
        demo.table
    ));
    let _gateway = fx.gateway(&[demo.port]);
    let write = |project: &str, kind: &str| {
        send_json(
            "POST",
            demo.port,
            &format!("/api/projects/{project}/{kind}"),
            &json!({}),
        )
    };

    write("other/lib", "notes")
        .is(403)
        .says(&["other/lib", "not listed"]);
    write("other/lib", "commits").is(403).says(&["not listed"]);
    write("acme", "notes").is(403).says(&["not listed"]);
    assert_eq!(server.lines(), [""; 0]);

    // For each action, the longest name that sets it wins.
    write("acme/any", "notes").is(200);
    write("acme/any", "commits").is(403);
    write("acme/foo", "commits").is(200);
    write("acme/bar", "commits").is(403);
    write("acme/bar", "notes").is(403);
}

/// VERIFIES services:writes-need-a-listed-project
#[test]
#[ignore = "proves that a change of two projects needs both of them in the list; needs GraphQL rules, a project lookup, and the project permissions in the gateway"]
fn change_of_two_projects_needs_both() {
    // Two rules name the same change, each one with the project of its field.
    let fx = Fixture::new();
    let server = demo_server();
    let rules: String = ["itemId", "otherItemId"]
        .map(|field| {
            format!(
                r#"
[[rules]]
action = "notes"
methods = ["POST"]
path = "/graphql"
graphql = {{ mutations = ["linkItems"] }}
project = {{ id_field = "{field}", lookup = {{ method = "GET", path = "/api/items/{{id}}", body = "", field = "project.name" }} }}
reason = "A link of two items is daily work"
"#
            )
        })
        .concat();
    let demo = service(&fx, "demo", &server.url, "", &format!("{DEMO}{rules}"));
    fx.config(&format!(
        "{}[services.demo.projects.\"acme/foo\"]\n",
        demo.table
    ));
    let _gateway = fx.gateway(&[demo.port]);
    let send = |query: &str, variables: &Value| {
        let body = json!({ "query": query, "variables": variables });
        send_json("POST", demo.port, "/graphql", &body)
    };
    let items = |first: &str, second: &str| json!({ "itemId": first, "otherItemId": second });
    let link = "mutation($input: LinkInput!) { linkItems(input: $input) { id } }";
    let both = "mutation($one: LinkInput!, $two: LinkInput!) { one: linkItems(input: $one) { id } two: linkItems(input: $two) { id } }";
    let in_text = r#"mutation { linkItems(input: { itemId: "7", otherItemId: "9" }) { id } }"#;

    send(link, &json!({ "input": items("7", "9") })).is(200);
    for (first, second) in [("7", "8"), ("8", "7")] {
        send(link, &json!({ "input": items(first, second) }))
            .is(403)
            .says(&["other/lib", "not listed"]);
    }
    for (one, two) in [
        (items("7", "9"), items("7", "8")),
        (items("8", "7"), items("9", "7")),
    ] {
        send(both, &json!({ "one": one, "two": two }))
            .is(403)
            .says(&["other/lib", "not listed"]);
    }
    send(in_text, &json!({}))
        .is(403)
        .says(&["itemId", "variables"]);
    let passed = |line: &&String| *line == "POST /graphql";
    assert_eq!(server.lines().iter().filter(passed).count(), 1);
}

/// VERIFIES services:git-servers-over-ssh-are-served
/// VERIFIES services:test-sends-one-request
#[test]
#[ignore = "proves that a clone and a push work over SSH; needs git servers over SSH in the gateway"]
fn git_servers_over_ssh_are_served() {
    let fx = Fixture::new();
    let server = SshServer::plain(&fx, "");
    let (port, table) = server.table(&fx, "work", "git");
    let work = fx.mkdir("~/Projects/work");
    fx.config(&format!(
        "{table}[services.work.projects.\"acme/foo\".allow]\npush = true\n"
    ));
    let _gateway = fx.gateway(&[port]);

    fx.jail(&work, &format!("git clone {}", server.address("acme/foo")))
        .go()
        .exits(0);
    let clone = work.join("foo");
    assert_eq!(fx.read(clone.join("README.md")), "a project\n");

    let push = "git commit -q --allow-empty -m new && git push origin HEAD:refs/heads/new";
    fx.jail(&clone, push).go().exits(0);
    assert_eq!(
        server.branch(&fx, "acme/foo", "new"),
        fx.git(&clone, &["rev-parse", "HEAD"])
    );

    // The test of the service is a read, and it says nothing about a public
    // repository.
    let test = |name: &str| fx.ab(&["service", "test", "work", "--project", name]).go();
    test("acme/foo.git").exits(0).never_says(&["public"]);

    // The server refuses the key for one repository and has no other one, and then
    // it also refuses a push.
    SshServer::close(&fx, "upload-pack bar.git\nreceive-pack foo.git\n");
    for name in ["acme/bar", "acme/none"] {
        let folder = fx.repository(&format!("~/Projects/work/{name}"));
        fx.git(&folder, &["remote", "add", "origin", &server.address(name)]);
        let fetch = fails(fx.jail(&folder, "git fetch").go());
        assert!(fetch.stderr.contains("403"), "{fetch:#?}");
        server_refused(&fetch.stderr);
        let tested = test(&format!("{name}.git")).exits(69);
        server_refused(&format!("{}{}", tested.stdout, tested.stderr));
    }
    let push = "git commit -q --allow-empty -m more && git push origin HEAD:refs/heads/more";
    let push = fails(fx.jail(&clone, push).go());
    assert!(push.stderr.contains("403"), "{push:#?}");
    server_refused(&push.stderr);
    assert_eq!(server.branch(&fx, "acme/foo", "more"), "");
    fx.jail(&clone, "git fetch").go().exits(0);
}

/// VERIFIES services:git-servers-over-ssh-are-served
#[test]
#[ignore = "proves that a refusal by the SSH server names that server and no setting; needs git servers over SSH in the gateway"]
fn refused_key_is_no_setting() {
    let fx = Fixture::new();
    let server = SshServer::gitolite(&fx);
    let (port, table) = server.table(&fx, "work", "git");
    // The server does not know this key.
    let key = make_key(&fx, "~/keys/other", "").display().to_string();
    fx.config(&table.replace(&server.key.display().to_string(), &key));
    let _gateway = fx.gateway(&[port]);

    let refused = get(port, "/acme/foo.git/info/refs?service=git-upload-pack").is(403);

    server_refused(&refused.text());
    assert_eq!(server.logins(), 0);
}

/// VERIFIES services:locked-key-comes-from-the-ssh-agent
#[test]
#[ignore = "proves that a locked key works through the ssh-agent of the host only; needs git servers over SSH in the gateway"]
fn locked_key_comes_from_the_ssh_agent() {
    let fx = Fixture::new();
    let phrase = fx.secret("passphrase");
    let server = SshServer::plain(&fx, &phrase);
    let (port, table) = server.table(&fx, "work", "git");
    let clone = fx.path("~/Projects/foo");
    fx.git(
        &fx.root,
        &[
            "clone",
            "-q",
            "ssh/repositories/acme/foo.git",
            clone.to_str().unwrap(),
        ],
    );
    fx.git(
        &clone,
        &["remote", "set-url", "origin", &server.address("acme/foo")],
    );
    fx.config(&table);
    let socket = fx.runtime.join("agent");
    let mut agent = fx
        .start(&["ssh-agent", "-D", "-a", socket.to_str().unwrap()])
        .command();
    let agent = agent
        .stdout(std::process::Stdio::null())
        .spawn()
        .expect("the ssh-agent starts");
    let _agent = crate::support::process::Running(agent);
    crate::support::until(
        crate::support::process::LIMIT,
        "the ssh-agent answers",
        || socket.exists().then_some(()),
    );
    fx.write(
        "systemd/environment",
        &format!("SSH_AUTH_SOCK={}\n", socket.display()),
    );
    let start = fx.ab(&["gateway", "run"]).env("SSH_AUTH_SOCK", &socket);
    let _gateway = fx.gateway_with(start, &[port]);

    let command = format!("ssh-add {}", server.key.display());
    fails(fx.jail(&clone, "git fetch").go()).stderr_says(&["work", "locked", &command]);
    get(port, "/acme/foo.git/info/refs?service=git-upload-pack")
        .is(503)
        .says(&["work", "locked", &command]);
    assert_eq!(server.logins(), 0);

    let ask = fx.script("ask", &format!("#!/bin/sh\necho '{phrase}'\n"));
    fx.start(&["sh", "-c", &command])
        .env("SSH_AUTH_SOCK", &socket)
        .env("SSH_ASKPASS", &ask)
        .env("SSH_ASKPASS_REQUIRE", "force")
        .go()
        .exits(0);
    fx.jail(&clone, "git fetch")
        .env("SSH_AUTH_SOCK", &socket)
        .go()
        .exits(0);
    assert_ne!(server.logins(), 0);
    let search = format!(
        "test -z \"$SSH_AUTH_SOCK\" -a ! -e {} && echo closed",
        socket.display()
    );
    let outcome = fx
        .jail(&clone, &search)
        .env("SSH_AUTH_SOCK", &socket)
        .go()
        .exits(0);
    assert_eq!(outcome.stdout, "closed\n");
}

/// VERIFIES services:refused-push-never-reaches-an-ssh-server
#[test]
#[ignore = "proves that a refused push never reaches the SSH server; needs git servers over SSH in the gateway"]
fn refused_push_never_reaches_an_ssh_server() {
    let fx = Fixture::new();
    let server = SshServer::plain(&fx, "");
    let (port, table) = server.table(&fx, "work", "git");
    let work = fx.mkdir("~/Projects/work");
    fx.config(&format!("{table}[services.work.projects.\"acme/foo\"]\n"));
    let _gateway = fx.gateway(&[port]);
    fx.jail(&work, &format!("git clone {}", server.address("acme/foo")))
        .go()
        .exits(0);

    let push = "git commit -q --allow-empty -m new && git push origin HEAD:refs/heads/new";
    fails(fx.jail(work.join("foo"), push).go()).stderr_says(&["services.work.allow.push"]);
    // A client can also skip the first request of a push.
    send_json("POST", port, "/acme/foo.git/git-receive-pack", &json!({})).is(403);

    let commands = server.commands();
    assert!(
        commands.contains("upload-pack"),
        "the clone did not reach the server: {commands}"
    );
    assert!(
        !commands.contains("receive-pack"),
        "the push reached the server: {commands}"
    );
    assert_eq!(server.branch(&fx, "acme/foo", "new"), "");
}

/// VERIFIES services:server-commands-pass-by-name
#[test]
#[ignore = "proves that only a listed command reaches a git server; needs `service command` for git servers over SSH"]
fn server_commands_pass_by_name() {
    let fx = Fixture::new();
    let server = SshServer::plain(&fx, "");
    let work = fx.mkdir("~/Projects/work");
    let mut file = shipped_file(&fx, "services/git");
    file.insert("commands".to_owned(), toml::toml! { info = "read" }.into());
    fx.write(
        "~/.config/agents-bunker/services/mine.toml",
        &toml::to_string(&file).expect("a file"),
    );
    let (port, table) = server.table(&fx, "work", "mine");
    fx.config(&table);
    let gateway = fx.gateway(&[port]);

    let command = |text: &str| {
        fx.jail(&work, &format!("\"$AB\" service command work {text}"))
            .go()
    };
    assert_eq!(command("info").exits(0).stdout, "acme/foo\n");
    assert_eq!(server.commands(), "info\n");
    for refused in ["reboot", "'info; reboot'", "-- reboot"] {
        fails(command(refused)).stderr_says(&["reboot"]);
    }
    assert_eq!((server.commands().as_str(), server.logins()), ("info\n", 1));
    // The same holds on the host.
    assert_eq!(
        fx.ab(&["service", "command", "work", "info"])
            .go()
            .exits(0)
            .stdout,
        "acme/foo\n"
    );

    drop(gateway);
    fx.config(&format!("{table}allow = {{ read = false }}\n"));
    let _gateway = fx.gateway(&[port]);
    fails(fx.ab(&["service", "command", "work", "info"]).go())
        .stderr_says(&["services.work.allow.read"]);
}

/// VERIFIES services:clones-stay-unchanged
#[test]
fn plain_push_of_a_new_branch_passes() {
    let fx = Fixture::new();
    let remote = fx.mkdir("~/remote.git");
    fx.git(&remote, &["init", "--quiet", "--bare"]);
    let clone = fx.repository("~/Projects/foo");
    let address = remote.to_str().expect("a path in UTF-8");
    fx.git(&clone, &["remote", "add", "origin", address]);
    let before = fx.read(clone.join(".git/config"));
    let tool = |more: &str| {
        let text = format!(
            "description = \"A tool\"\nkind = \"tool\"\n\
             git_config = {{ \"demo.tool\" = \"of the tool\"{more} }}\n"
        );
        fx.catalog("tools/demo", &text);
    };
    let list = "tools = [\"demo\"]\n[jail]\nwrite = [\"~/remote.git/\"]\n";
    // Tells whether a plain push of the new branch passes, and what git reads.
    let push = |branch: &str, pairs: &[(&str, &str)]| {
        let script = format!(
            "git switch --quiet --create {branch} && git commit --quiet --allow-empty -m {branch}
             if git push --quiet; then echo pushed; else echo refused; fi
             for key in user.name demo.tool demo.user; do git config $key || echo none; done"
        );
        let mut start = fx
            .jail(&clone, &script)
            .env("GIT_CONFIG_COUNT", pairs.len().to_string());
        for (number, (key, value)) in pairs.iter().enumerate() {
            start = start
                .env(&format!("GIT_CONFIG_KEY_{number}"), key)
                .env(&format!("GIT_CONFIG_VALUE_{number}"), value);
        }
        let outcome = start.go().exits(0);
        let own = fx.git(&clone, &["rev-parse", branch]);
        let there = fx.git(
            &remote,
            &["for-each-ref", "--format=%(refname) %(objectname)"],
        );
        let line = format!("refs/heads/{branch} {own}");
        let pushed = outcome.stdout.starts_with("pushed\n");
        assert_eq!(there.lines().any(|other| other == line), pushed, "{there}");
        assert_eq!(fx.read(clone.join(".git/config")), before, "{branch}");
        outcome.stdout
    };
    let name = ("user.name", "Of The Caller");
    let nothing = ("Push.Default", "nothing");
    tool("");
    fx.config(list);

    let passes = "pushed\nOf The Caller\nof the tool\nnone\n";
    assert_eq!(push("one", &[name]), passes);
    let refused = "refused\nOf The Caller\nof the tool\nnone\n";
    assert_eq!(push("two", &[name, nothing]), refused);

    // The pairs of the configuration replace those of the caller, and no other one.
    fx.config(&format!(
        "{list}[jail.env]\nGIT_CONFIG_COUNT = \"1\"\n\
         GIT_CONFIG_KEY_0 = \"demo.user\"\nGIT_CONFIG_VALUE_0 = \"of the user\"\n"
    ));
    let passes = "pushed\nAda Tester\nof the tool\nof the user\n";
    assert_eq!(push("three", &[name, nothing]), passes);

    // A pair of a tool file wins over the one of the program.
    fx.config(list);
    tool(", \"push.default\" = \"nothing\"");
    assert_eq!(push("four", &[name]), refused);
}

/// VERIFIES services:clones-stay-unchanged
#[test]
#[ignore = "proves that git in a session uses the gateway and changes no clone; needs git through the gateway"]
fn clones_stay_unchanged() {
    let fx = Fixture::new();
    let forge = Forge::github(&fx);
    let clone = forge.clone(
        &fx,
        "acme/foo",
        "git@github.com:acme/foo.git",
        "~/Projects/foo",
    );
    fx.catalog(
        "tools/demo",
        "description = \"A tool\"\nkind = \"tool\"\ngit_config = { \"demo.tool\" = \"from the tool\" }\n",
    );
    fx.config(&format!("tools = [\"demo\"]\n{}", forge.table));
    let _gateway = fx.gateway(&[forge.port]);
    let before = fx.read(clone.join(".git/config"));

    let script = "git fetch && git config demo.caller && git config demo.tool && git config user.name
git remote set-url --add origin https://github.com/acme/foo && git ls-remote https://github.com/acme/foo main
git ls-remote ssh://git@github.com/acme/foo.git main";
    let outcome = fx
        .jail(&clone, script)
        .env("GIT_CONFIG_COUNT", "1")
        .env("GIT_CONFIG_KEY_0", "demo.caller")
        .env("GIT_CONFIG_VALUE_0", "from the caller")
        .go()
        .exits(0);

    outcome.says(&[
        "from the caller\nfrom the tool\nAda Tester\n",
        "refs/heads/main",
    ]);
    assert_eq!(fx.read(clone.join(".git/config")), before);
    assert!(
        forge.web.lines().len() >= 3,
        "a request went another way: {:?}",
        forge.web.lines()
    );
}

/// VERIFIES services:session-gets-only-enabled-services
#[test]
fn session_gets_only_enabled_services() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    let names = |entry: &str| -> Vec<String> {
        let file = shipped_file(&fx, entry);
        let env = file
            .get("session")
            .and_then(|session| session.get("env"))
            .and_then(toml::Value::as_table);
        env.into_iter()
            .flat_map(|env| env.keys().cloned())
            .collect()
    };
    // The configuration does not enable this one.
    let lantern = format!("{DEMO}\n[session.env]\nLANTERN = \"lit\"\n");
    service(&fx, "lantern", "http://127.0.0.1:1", "", &lantern);
    let (token, source) = token_file(&fx, "firecrawl");
    let port = fx.port();
    let table = format!("[services.firecrawl]\nport = {port}\ntoken = {source}\n");
    fx.config(&table);

    let outcome = fx.ab(&["run", "--", "env"]).dir(&project).go().exits(0);
    let value = |name: &str| {
        outcome
            .stdout
            .lines()
            .find_map(|line| line.strip_prefix(&format!("{name}=")))
    };
    assert!(
        value("FIRECRAWL_API_URL").is_some_and(|url| url.contains(&port.to_string())),
        "{outcome:#?}"
    );
    assert!(
        value("FIRECRAWL_API_KEY").is_some_and(|key| !key.is_empty() && key != token),
        "{outcome:#?}"
    );
    for name in names("services/firecrawl") {
        assert!(value(&name).is_some(), "{name} is not set: {outcome:#?}");
    }
    // The shipped file of GitHub can have no variables yet.
    let others = names("services/github");
    for name in others.iter().map(String::as_str).chain(["LANTERN"]) {
        assert_eq!(value(name), None, "{name} is set");
    }

    fx.config(&format!("{table}client_settings = false\n"));
    let outcome = fx.ab(&["run", "--", "env"]).dir(&project).go().exits(0);
    let outcome = outcome.says(&["AGENTS_BUNKER_JAIL=1"]);
    assert!(!outcome.stdout.contains("FIRECRAWL"), "{outcome:#?}");
}

/// VERIFIES services:session-gets-only-enabled-services
#[test]
fn client_file_is_in_the_jail_only() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    let demo = service(
        &fx,
        "demo",
        "http://127.0.0.1:1",
        "",
        &format!(
            "{DEMO}\n[[session.files]]\npath = \"~/.config/demo/client\"\ncontent = \"{{gateway_url}} {{gateway_host}}\"\n\
             [session.env]\nDEMO_URL = \"{{gateway_url}}\"\nDEMO_HOST = \"{{gateway_host}}\"\n"
        ),
    );
    fx.write("~/.config/demo/client", "the login of the user\n");
    fx.config(&demo.table);
    let script = "cat ~/.config/demo/client; echo; echo \"$DEMO_URL $DEMO_HOST\"";
    let outcome = fx.jail(&project, script).go().exits(0);
    let host = format!("127.0.0.2:{}", demo.port);
    let line = format!("http://{host} {host}\n");
    assert_eq!(outcome.stdout, line.repeat(2));
    assert_eq!(fx.read("~/.config/demo/client"), "the login of the user\n");
}

/// A service whose client file has the path and the content.
fn with_client_file(fx: &Fixture, name: &str, path: &str, content: &str) -> String {
    let file = format!("[[session.files]]\npath = \"{path}\"\ncontent = \"{content}\"\n");
    let body = format!("{DEMO}\n{file}");
    service(fx, name, "http://127.0.0.1:1", "", &body).table
}

/// VERIFIES services:session-gets-only-enabled-services
/// VERIFIES jail:links-stay-links
#[test]
fn client_file_behind_a_link_is_shown() {
    // The link stands in the home folder, and then in a project that is not the one of
    // the session. No list names the folder behind it.
    for folder in ["~/.config/demo", "~/Projects/foo/conf"] {
        let fx = Fixture::new();
        fx.repository("~/Projects/foo");
        let project = fx.repository("~/Projects/bar");
        let host = fx.write("~/dotfiles/demo/client", "of the user");
        fx.link(fx.path("~/dotfiles/demo"), folder);
        let file = format!("{folder}/client");
        fx.config(&with_client_file(&fx, "demo", &file, "of the service"));

        let outcome = fx.jail(&project, &format!("cat {file}")).go().exits(0);

        assert_eq!(outcome.stdout, "of the service", "{folder}");
        let outcome = outcome.never_says(&["dotfiles", &file[1..]]);
        assert!(outcome.stderr.lines().count() <= 1, "{outcome:#?}");
        assert_eq!(fx.read(host), "of the user", "{folder}");
    }

    // A folder that the session can write, with no file in it, and then behind a link
    // with a file of the user.
    for (folder, real) in [("~/.tool", "~/.tool"), ("~/linked", "~/.tool")] {
        let fx = Fixture::new();
        let project = fx.repository("~/Projects/foo");
        fx.mkdir(real);
        if folder != real {
            fx.link(fx.path(real), folder);
            fx.write(format!("{real}/client"), "of the user");
        }
        let table = with_client_file(&fx, "demo", &format!("{folder}/client"), "of the service");
        fx.config(&format!("{table}[jail]\nwrite = [\"{real}/\"]\n"));
        let before = fx.home_state();

        let mut outcome = fx.jail(&project, RUNS).go().exits(78).never_says(&[RAN]);
        outcome = outcome.stderr_says(&[&format!("{}/client", &folder[1..]), &real[1..]]);
        if folder != real {
            outcome.names_file_and_folder(&folder[1..], "client");
        }
        let place = fx.path(format!("{real}/client"));
        assert_eq!(fx.home_state().get(&place), before.get(&place), "{folder}");
    }
}

/// VERIFIES services:one-service-sets-the-client
#[test]
fn two_services_give_one_client_file_the_same_content() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    // Both paths lead to one file.
    let one = with_client_file(&fx, "one", "~/.config/demo/client", "first");
    let show = || fx.jail(&project, "cat ~/.config/demo/client").go();
    let two = |content: &str| with_client_file(&fx, "two", "$XDG_CONFIG_HOME/demo/client", content);

    fx.config(&format!("{one}{}", two("second")));
    let outcome = show().exits(78);
    assert_eq!(outcome.stdout, "");
    outcome.stderr_says(&["one", "two", "demo/client", "client_settings = false"]);

    fx.config(&format!("{one}{}client_settings = false\n", two("second")));
    assert_eq!(show().exits(0).stdout, "first");
    fx.config(&format!("{one}{}", two("first")));
    assert_eq!(show().exits(0).stdout, "first");
}

/// VERIFIES services:session-gets-only-enabled-services
/// VERIFIES gateway:one-local-port-per-service
#[test]
#[ignore = "proves that a session gets the local address that the service file picks; needs the git address of a service in the session"]
fn session_gets_the_local_address_of_the_service_file() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    // A service with no client settings does not use the address of its file.
    let renamed = service(
        &fx,
        "renamed",
        "http://127.0.0.1:1",
        "local_host = \"127.0.0.3\"",
        &format!(
            "{DEMO}\n[git]\naddresses = [\"https://renamed.example/\"]\n[session.env]\nRENAMED = \"{{gateway_url}}\"\n"
        ),
    );
    let script = "echo \"$RENAMED\"; git ls-remote --get-url https://renamed.example/a";
    for (more, local) in [
        ("", "127.0.0.3"),
        ("client_settings = false\n", "127.0.0.2"),
    ] {
        fx.config(&format!("{}{more}", renamed.table));
        let url = format!("http://{local}:{}", renamed.port);
        let variable = if more.is_empty() { url.as_str() } else { "" };
        let outcome = fx.jail(&project, script).go().exits(0);
        assert_eq!(outcome.stdout, format!("{variable}\n{url}/a\n"));
    }
}

/// VERIFIES services:session-gets-only-enabled-services
/// VERIFIES jail:links-stay-links
#[test]
#[ignore = "proves that a client file keeps the settings of a session; needs the client folders of a service"]
fn client_file_in_a_folder_of_the_sessions_stays_or_comes_new() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    let demo = service(
        &fx,
        "demo",
        "http://127.0.0.1:1",
        "",
        &format!(
            "{DEMO}\n[session.folders]\nDEMO_DIR = \"conf\"\n\
             [[session.files]]\npath = \"$DEMO_DIR/config.yml\"\n\
             content = \"url: {{gateway_url}}\\nmode: plain\\nhosts:\\n  local:\\n    user: robot\\n\"\n\
             [[session.files]]\npath = \"$DEMO_DIR/sub/more.yml\"\ncontent = \"kind: more\\n\"\n"
        ),
    );
    fx.config(&demo.table);
    let content = |port: u16| {
        format!("url: http://127.0.0.2:{port}\nmode: plain\nhosts:\n  local:\n    user: robot\n")
    };
    let folder = fx.path("~/.local/share/agents-bunker/clients/demo/conf");
    let run = |script: &str| fx.jail(&project, script).go().exits(0).stdout;
    let show = "cat \"$DEMO_DIR/config.yml\"";

    let first = run(&format!("echo \"$DEMO_DIR\"; {show}"));
    let own = content(demo.port);
    assert_eq!(first, format!("{}\n{own}", folder.display()));
    let mode = folder.metadata().expect("the folder").permissions().mode();
    assert_eq!(mode & 0o777, 0o700, "the mode of the folder");
    assert_eq!(fx.read(folder.join("sub/more.yml")), "kind: more\n");

    // The file stays where each key of the program holds its value, also in
    // another order and beside a setting of the session.
    let port = demo.port;
    let kept = format!(
        "aliases:\n    co: pr checkout\nmode: plain\nhosts:\n    local:\n        user: robot\nurl: http://127.0.0.2:{port}\n"
    );
    run(&format!("printf '%s' '{kept}' > \"$DEMO_DIR/config.yml\""));
    for _ in 0..2 {
        assert_eq!(run(show), kept, "a setting of the session is gone");
    }

    // In each other case, the next session finds the whole file new.
    let target = fx.write(project.join("own.yml"), &kept);
    let alias = "echo 'extra: 1' >> config.yml;";
    for (case, change) in [
        ("another value", "sed -i 's/plain/other/' config.yml"),
        ("another inner value", "sed -i 's/robot/other/' config.yml"),
        ("no key", "sed -i '/^mode/d' config.yml"),
        ("an empty file", ": > config.yml"),
        ("no file", "rm config.yml"),
        ("no settings", "echo '{[ no: settings' > config.yml"),
        ("a large file", "truncate -s 64M config.yml"),
        ("a closed file", "chmod 000 config.yml"),
        ("a pipe", "rm config.yml; mkfifo config.yml"),
        ("a link", "ln -sf ~/Projects/foo/own.yml config.yml"),
        ("a link to nothing", "ln -sf ~/Projects/foo/gone config.yml"),
    ] {
        run(&format!("cd \"$DEMO_DIR\"; {alias} {change}"));
        assert_eq!(run(show), own, "{case}");
        let kind = fs::symlink_metadata(folder.join("config.yml")).expect("the file");
        assert!(kind.is_file(), "{case}: {kind:?}");
        assert_eq!(fx.read(&target), kept, "{case}: the file of the project");
        assert!(!fx.exists(project.join("gone")), "{case}: a new file");
    }

    // The program writes nothing through a link on the way to the file.
    let inner = fx.mkdir(project.join("inner"));
    run("cd \"$DEMO_DIR\"; rm sub/more.yml; rmdir sub; ln -s ~/Projects/foo/inner sub");
    run("true");
    let count = fs::read_dir(&inner).expect("the folder").count();
    assert_eq!(count, 0, "a new file in the project");

    // A new value of the program.
    run(&format!("cd \"$DEMO_DIR\"; {alias}"));
    let other = fx.port();
    fx.config(&demo.table.replace(&port.to_string(), &other.to_string()));
    assert_eq!(run(show), content(other));
}

/// VERIFIES services:list-names-each-rule
#[test]
fn list_names_each_rule() {
    let fx = Fixture::new();
    let server = demo_server();
    let demo = demo(&fx, &server);
    let (_, github) = token_file(&fx, "github");
    let (_, jira) = token_file(&fx, "jira");
    let values = settings(&shipped_file(&fx, "services/jira"), "jira");
    fx.config(&format!(
        "{}[services.github]\ntoken = {github}\n[services.jira]\nurl = \"https://jira.example\"\ntoken = {jira}\n{values}",
        demo.table
    ));

    let list = fx.ab(&["service", "list"]).go().exits(0);
    for text in [
        "github",
        "48101",
        "github.com",
        "jira",
        "48104",
        "https://jira.example",
        "A push is the user's",
    ] {
        assert!(
            list.stdout.contains(text),
            "{text} is not in the list: {list:#?}"
        );
    }

    let services = fx
        .ab(&["service", "list", "jira", "--json"])
        .go()
        .exits(0)
        .json()["services"]
        .clone();
    assert_eq!(services.as_array().map(Vec::len), Some(1));
    assert_eq!(
        (&services[0]["name"], &services[0]["url"]),
        (&json!("jira"), &json!("https://jira.example"))
    );
    let rules = services[0]["rules"].as_array().expect("the rules");
    assert!(!rules.is_empty(), "jira has no rule");
    for rule in rules {
        let filled = |field: &str| rule[field].as_str().is_some_and(|text| !text.is_empty());
        assert!(
            filled("reason") && filled("action") && filled("path"),
            "{rule}"
        );
    }
}

/// VERIFIES services:list-names-each-rule
#[test]
fn list_names_each_address_and_source() {
    let fx = Fixture::new();
    // With no service, the list says so.
    let none = fx.ab(&["service", "list"]).go().exits(0).stdout;
    assert!(none.to_lowercase().contains("no service"), "{none}");
    let none = fx.ab(&["service", "list", "--json"]).go().exits(0).json();
    assert_eq!(none["services"], json!([]));

    let server = demo_server();
    let demo = demo(&fx, &server);
    let (_, token) = token_file(&fx, "github");
    let (port, storage) = storage_table(&fx, "photos", "vault:some/photos", "encrypted = false\n");
    fx.config(&format!(
        "{}[services.github]\ntoken = {token}\n{storage}",
        demo.table
    ));
    // The addresses, the parts, and the sources of the shipped file.
    let file = shipped_file(&fx, "services/github");
    let texts = |list: &str, field: &str| -> Vec<String> {
        let tables = file.get(list).and_then(toml::Value::as_array);
        let texts = tables.into_iter().flatten().filter_map(|table| {
            let text = table.get(field)?.as_str()?;
            Some(text.to_owned())
        });
        texts.collect()
    };
    let url = file["url"].as_str().expect("an address");
    let parts = texts("upstreams", "url");
    assert!(
        parts.iter().any(|part| part != url),
        "one address: {file:#?}"
    );
    let sources = texts("rules", "source");
    assert!(!sources.is_empty(), "no source: {file:#?}");

    let list = fx.ab(&["service", "list"]).go().exits(0).stdout;
    let own = [url, &server.url, "vault:some/photos", &port.to_string()].map(str::to_owned);
    for text in own.iter().chain(&parts).chain(&sources) {
        assert!(list.contains(text), "{text} is not in the list: {list}");
    }
    let refuses = |line: &str| line.contains("refuse") && line.contains("other request");
    assert!(
        list.to_lowercase().lines().any(refuses),
        "no refusal: {list}"
    );

    let services = fx.ab(&["service", "list", "--json"]).go().exits(0).json();
    let services = services["services"].as_array().expect("the services");
    let named = |name: &str| {
        let found = services.iter().find(|service| service["name"] == name);
        found.unwrap_or_else(|| panic!("no {name}: {services:#?}"))
    };
    let github = named("github");
    assert_eq!(github["url"], url);
    assert_eq!(github["remote"], Value::Null);
    let of_list = |list: &str, field: &str| -> Vec<&str> {
        let entries = github[list].as_array().expect("a list");
        entries
            .iter()
            .filter_map(|entry| entry[field].as_str())
            .collect()
    };
    for part in &parts {
        assert!(
            of_list("upstreams", "url").contains(&part.as_str()),
            "{part}"
        );
    }
    assert_eq!(of_list("rules", "source"), sources);
    let photos = named("photos");
    assert_eq!(photos["url"], Value::Null);
    assert_eq!(photos["remote"], "vault:some/photos");
    assert_eq!(photos["port"], port);
    assert_eq!(photos["upstreams"], json!([]));
    assert_eq!(named("demo")["url"], server.url);
}

/// VERIFIES services:explain-decides-without-sending
#[test]
#[ignore = "proves that the user learns a decision and no request goes out; needs `service explain` and the forge API rules"]
fn explain_decides_without_sending() {
    let fx = Fixture::new();
    let server = demo_server();
    let demo = demo(&fx, &server);
    let (_, github) = token_file(&fx, "github");
    fx.config(&format!(
        "{}[services.demo.projects.\"acme/foo\".allow]\nnotes = false\n[services.github]\ntoken = {github}\n[services.github.projects.\"acme/foo\"]\n",
        demo.table
    ));
    let explain = |args: &[&str]| {
        fx.ab(&[&["service", "explain"], args].concat())
            .go()
            .exits(0)
    };

    let release = ["POST", "https://github.com/acme/foo/releases"];
    explain(&release).says(&["refused", "services.github.allow.releases", "default"]);
    let object = explain(&[&release[..], &["--json"]].concat()).json();
    for (field, value) in [
        ("service", "github"),
        ("decision", "refuse"),
        ("action", "releases"),
        ("setting", "services.github.allow.releases"),
        ("level", "default"),
        ("project", "acme/foo"),
    ] {
        assert_eq!(object[field], value, "{field}: {object:#}");
    }
    assert!(
        object["remediation"]
            .as_str()
            .is_some_and(|text| text.contains("releases")),
        "{object:#}"
    );

    let note = format!("{}/api/projects/acme/foo/notes", server.url);
    let object = explain(&["POST", &note, "--json"]).json();
    assert_eq!(
        (&object["decision"], &object["level"]),
        (&json!("refuse"), &json!("project"))
    );
    let read = format!("{}/api/a", server.url);
    assert_eq!(
        explain(&["GET", &read, "--json"]).json()["decision"],
        "allow"
    );
    let by_body = format!("{}/api/notes", server.url);
    let body = json!({ "target": { "project": "acme/foo" } }).to_string();
    let object = explain(&["POST", &by_body, "--body", &body, "--json"]).json();
    assert_eq!(
        (&object["decision"], &object["project"]),
        (&json!("refuse"), &json!("acme/foo"))
    );
    let object = explain(&["GET", "https://unknown.example/a", "--json"]).json();
    assert_eq!(
        (&object["decision"], &object["service"]),
        (&json!("none"), &json!(null))
    );

    assert_eq!(server.lines(), [""; 0]);
}

/// VERIFIES services:test-sends-one-request
#[test]
#[ignore = "proves that `service test` sends one read and names a refused token; needs `service test` and the gateway"]
fn test_sends_one_request() {
    let fx = Fixture::new();
    let server = demo_server();
    let demo = demo(&fx, &server);
    let refuses =
        Server::start(|_| Answer::json(401, &json!({ "message": "the token is expired" })));
    let (_, jira) = token_file(&fx, "jira");
    let port = fx.port();
    let values = settings(&shipped_file(&fx, "services/jira"), "jira");
    fx.config(&format!(
        "{}[services.jira]\nurl = \"{}\"\nport = {port}\ntoken = {jira}\n{values}",
        demo.table, refuses.url
    ));
    let _gateway = fx.gateway(&[demo.port, port]);

    fx.ab(&["service", "test", "demo"]).go().exits(0);
    assert_eq!(server.lines(), ["GET /api/ping"]);
    assert_eq!(
        server.seen()[0].header("authorization"),
        format!("Bearer {}", demo.token)
    );
    let object = fx
        .ab(&["service", "test", "demo", "--json"])
        .go()
        .exits(0)
        .json();
    assert_eq!(
        (&object["service"], &object["result"]),
        (&json!("demo"), &json!("pass"))
    );
    assert_eq!(
        (&object["expected"], &object["got"]),
        (&json!(200), &json!(200))
    );

    fx.ab(&["service", "test", "jira"])
        .go()
        .exits(69)
        .says(&["jira", "refused the token"]);
    assert_eq!(refuses.lines().len(), 1);

    // No other service takes a project.
    server.forget();
    fx.ab(&["service", "test", "demo", "--project", "acme/foo"])
        .go()
        .exits(64)
        .stderr_says(&["no project", "agents-bunker service test demo"])
        .never_says(&["service test demo --project"]);
    assert_eq!(server.lines(), [""; 0]);
}

/// VERIFIES services:test-sends-one-request
#[test]
#[ignore = "proves that the test of a git server reads one repository; needs `service test` and `gateway run`"]
fn test_of_a_git_server_reads_one_repository() {
    let fx = Fixture::new();
    let server = StorageHost::start(&fx, "0000");
    let table = |name: &str, more: &str| {
        let (_, token) = token_file(&fx, name);
        let port = fx.port();
        let url = &server.url;
        let table = format!(
            "[services.{name}]\ntemplate = \"git\"\nurl = \"{url}\"\nport = {port}\ntoken = {token}\n{more}"
        );
        (port, table)
    };
    let (work, first) = table("work", "");
    let (shut, second) = table("shut", "client_settings = false\nallow.read = false\n");
    fx.config(&format!("{first}{second}"));
    let start = fx
        .ab(&["gateway", "run"])
        .env("SSL_CERT_FILE", &server.authority);
    let _gateway = fx.gateway_with(start, &[work, shut]);
    let test =
        |name: &str, project: &str| fx.ab(&["service", "test", name, "--project", project]).go();

    fx.ab(&["service", "test", "work"])
        .go()
        .exits(64)
        .stderr_says(&["agents-bunker service test work --project"]);
    // The gateway refuses this one, and not the service.
    test("shut", "files/foo.git")
        .exits(69)
        .says(&["services.shut.allow.read", "gateway refused"]);
    assert_eq!(server.seen(), []);

    test("work", "files/foo.git").exits(0).says(&["public"]);
    let path = "/files/foo.git/info/refs?service=git-upload-pack";
    let paths: Vec<String> = server.seen().into_iter().map(|(path, _)| path).collect();
    assert_eq!(paths, [path]);

    for name in ["closed/bar.git", "missing/bar.git"] {
        test("work", name)
            .exits(69)
            .says(&[name, "exist"])
            .never_says(&[".allow"]);
    }
    test("work", "unknown/bar.git")
        .exits(69)
        .says(&["work", "refused the token"]);
}

/// VERIFIES services:one-service-sets-the-client
#[test]
#[ignore = "proves that only one service of a template sets the client; needs the shipped GitLab file"]
fn one_service_sets_the_client() {
    let fx = Fixture::new();
    let first = Forge::gitlab(&fx);
    let second = Forge::gitlab(&fx);
    // Both use the shipped file, each with the address of its own server.
    let shipped = toml::to_string(&shipped_file(&fx, "services/gitlab")).expect("a file");
    fx.write("~/.config/agents-bunker/services/gitlab.toml", &shipped);
    let (_, token) = token_file(&fx, "both");
    let both = fx.read("secrets/both").trim().to_owned();
    for forge in [&first, &second] {
        forge.tokens.lock().expect("the tokens").push(both.clone());
    }
    let table = |name: &str, forge: &Forge| {
        format!(
            "[services.{name}]\ntemplate = \"gitlab\"\nurl = \"{}\"\nport = {}\ntoken = {token}\n",
            forge.web.url, forge.port
        )
    };
    let clone = |name: &str, forge: &Forge| {
        forge.clone(
            &fx,
            "acme/foo",
            &format!("{}/acme/foo.git", forge.web.url),
            &format!("~/Projects/{name}"),
        )
    };
    let (home, work) = (clone("home", &first), clone("work", &second));

    fx.config(&format!(
        "{}{}",
        table("one", &first),
        table("two", &second)
    ));
    let outcome = fx.jail(&home, RUNS).go().exits(78);
    outcome
        .stderr_says(&["one", "two", "client_settings"])
        .never_says(&[RAN]);

    fx.config(&format!(
        "{}{}client_settings = false\n",
        table("one", &first),
        table("two", &second)
    ));
    let _gateway = fx.gateway(&[first.port, second.port]);
    fx.jail(&home, "glab api user").go().exits(0).says(&["ada"]);
    assert!(
        first.web.lines().contains(&"GET /api/v4/user".to_owned()),
        "{:?}",
        first.web.lines()
    );
    assert_eq!(second.web.lines(), [""; 0]);
    fx.jail(&home, "git fetch").go().exits(0);
    fx.jail(&work, "git fetch").go().exits(0);
    assert!(
        second
            .web
            .lines()
            .contains(&"GET /acme/foo.git/info/refs".to_owned()),
        "{:?}",
        second.web.lines()
    );

    // Later the user lets both of them set the client.
    fx.config(&format!(
        "{}{}client_settings = true\n",
        table("one", &first),
        table("two", &second)
    ));
    fx.ab(&["run", "--", "true"])
        .dir(&home)
        .go()
        .exits(78)
        .stderr_says(&["one", "two"]);
}

/// VERIFIES services:project-names-compare-loosely
#[test]
fn project_names_compare_loosely() {
    let fx = Fixture::new();
    let server = demo_server();
    let demo = demo(&fx, &server);
    fx.config(&format!(
        "{}[services.demo.projects.\"acme/*\"]\nallow = {{ push = true }}\n[services.demo.projects.\"acme/foo\"]\nallow = {{ push = false }}\n[services.demo.projects.\"Acme/Bar\"]\n",
        demo.table
    ));
    let _gateway = fx.gateway(&[demo.port]);
    let push = |project: &str| {
        send_json(
            "POST",
            demo.port,
            &format!("/api/projects/{project}/commits"),
            &json!({}),
        )
        .status
    };

    for spelling in [
        "acme/foo",
        "Acme/Foo.git",
        "ACME/FOO",
        "acme/foo.git",
        "acme/foo/.git",
        "acme/foo.git.git",
    ] {
        assert_eq!(push(spelling), 403, "{spelling}");
    }
    assert_eq!(server.lines(), [""; 0]);
    for spelling in ["acme/bar", "Acme/Bar.git"] {
        assert_eq!(push(spelling), 200, "{spelling}");
    }
}

/// VERIFIES services:writes-need-a-listed-project
/// VERIFIES services:project-names-compare-loosely
#[test]
fn refusal_holds_below_a_project() {
    const READ: &str = "services.work.projects.\"acme/foo\".allow.read";
    const BAR: &str = "services.work.projects.\"acme/bar/*\".allow.delete";
    let fx = Fixture::new();
    let (server, second) = (demo_server(), demo_server());
    // Each service allows `acme/*` and has its own further settings.
    let services = [
        ("work", &server, &WORK[..]),
        ("spelled", &second, &[("Acme/Foo.git", false)]),
        (
            "starred",
            &second,
            &[("acme/foo", false), ("acme/foo/*", true)],
        ),
    ]
    .map(|(name, server, settings)| deletes(&fx, name, server, settings));
    let ports = services.each_ref().map(|(port, _)| *port);
    fx.config(&services.map(|(_, table)| table).concat());
    let _gateway = fx.gateway(&ports);
    let [work, spelled, starred] = ports;
    let delete = |port: u16, name: &str| send("DELETE", port, &format!("/repos/{name}"), &[], "");

    for port in [work, spelled] {
        for name in SPELLINGS {
            let deeper = format!("{}/hooks/1", name.trim_end_matches('/'));
            delete(port, name).is(403).says(&["allow.delete"]);
            delete(port, &deeper).is(403).says(&["allow.delete"]);
        }
    }
    // A `true` holds only for the name as the user wrote it.
    for (port, name, reason) in [
        (work, "acme/foo/hooks/1", FOO),
        (work, "Acme/Foo.git/hooks/1", FOO),
        (work, "acme/foo.git/hooks/2", FOO),
        (work, "acme/bar/hooks/1", BAR),
        (work, "acme/bar.git/hooks/1", BAR),
        (starred, "acme/foo", "allow.delete"),
        (starred, "acme/foo.git/hooks/1", "allow.delete"),
    ] {
        delete(port, name).is(403).says(&[reason]);
    }
    get(work, "/repos/acme/foo/hooks/1").is(403).says(&[READ]);
    for server in [&server, &second] {
        assert_eq!(server.lines(), [""; 0]);
    }

    // Another project can start with the same letters.
    for (port, name) in [
        (work, "acme/foo/hooks/2"),
        (work, "acme/foobar/hooks/1"),
        (work, "Acme/baz"),
        (spelled, "acme/foobar"),
        (spelled, "Acme/bar"),
        (starred, "acme/foo/hooks/1"),
    ] {
        delete(port, name).is(200);
    }
    assert_eq!((server.lines().len(), second.lines().len()), (3, 3));
}

/// VERIFIES services:writes-need-a-listed-project
#[test]
#[ignore = "proves that the user learns which refused project stands above a path; needs `service explain`"]
fn explain_names_the_refused_project() {
    let fx = Fixture::new();
    let server = demo_server();
    let (_, table) = deletes(&fx, "work", &server, &WORK);
    fx.config(&table);
    let address = format!("{}/repos/acme/foo/hooks/1", server.url);
    fx.ab(&["service", "explain", "DELETE", &address])
        .go()
        .exits(0)
        .says(&["refused", FOO]);
    assert_eq!(server.lines(), [""; 0]);
}

/// The settings of the service `work`, beside the one for `acme/*`.
const WORK: [(&str, bool); 3] = [
    ("acme/foo", false),
    ("acme/foo/hooks/2", true),
    ("acme/bar/*", false),
];

/// The setting that refuses each path below `acme/foo`.
const FOO: &str = "services.work.projects.\"acme/foo\".allow.delete";

/// Writes the file of a service whose projects can be deleted and read, and gives its
/// port and its table. The table allows `acme/*`, and then sets each further name.
fn deletes(fx: &Fixture, name: &str, server: &Server, settings: &[(&str, bool)]) -> (u16, String) {
    const DELETES: &str = r#"[actions.delete]
default = false
listed_only = true
covers = "Each delete"

[[rules]]
action = "delete"
methods = ["DELETE"]
path = "/repos/{project}"
reason = "A delete is the user's"

[[rules]]
action = "read"
methods = ["GET"]
path = "/repos/{project}"
reason = "A read is open"
"#;
    let service = service(fx, name, &server.url, "", DELETES);
    let mut table = service.table;
    for (project, open) in [&[("acme/*", true)], settings].concat() {
        let allow = format!("allow = {{ delete = {open}, read = {open} }}");
        writeln!(table, "[services.{name}.projects.\"{project}\"]\n{allow}").expect("a text");
    }
    (service.port, table)
}

/// Other ways to write the name `acme/foo` in a path.
const SPELLINGS: [&str; 11] = [
    "acme/foo",
    "acme/Foo",
    "ACME/foo",
    "acme/foo.git",
    "acme/Foo.git/",
    "Acme/Foo.git",
    "acme/foo.git.git",
    "acme/foo/.git",
    "acme%2Ffoo",
    "acme%2ffoo",
    "acme/fo%6F",
];

/// VERIFIES services:ssh-server-is-verified
#[test]
#[ignore = "proves that a wrong or unknown host key stops the connection; needs git servers over SSH in the gateway"]
fn ssh_server_is_verified() {
    let fx = Fixture::new();
    let server = SshServer::plain(&fx, "");
    let (port, table) = server.table(&fx, "work", "git");
    let work = fx.mkdir("~/Projects/work");
    fx.config(&table);
    let _gateway = fx.gateway(&[port]);
    let known = fx.read("~/.ssh/known_hosts");
    let list = format!("git ls-remote {} main", server.address("acme/foo"));

    let other = make_key(&fx, "other-host", "").with_extension("pub");
    server.trust(&fx, &fx.read(other));
    fails(fx.jail(&work, &list).go()).stderr_says(&["host key", "work"]);
    fx.write("~/.ssh/known_hosts", "");
    fails(fx.jail(&work, &list).go()).stderr_says(&["host key", "work"]);
    assert_eq!((server.logins(), server.commands().as_str()), (0, ""));
    assert_eq!(
        fx.read("~/.ssh/known_hosts"),
        "",
        "the gateway added the key by itself"
    );

    fx.write("~/.ssh/known_hosts", &known);
    fx.jail(&work, &list)
        .go()
        .exits(0)
        .says(&["refs/heads/main"]);
}
