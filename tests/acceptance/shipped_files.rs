//! The tests of `SPEC-shipped-files.md`.

use std::collections::BTreeSet;
use std::path::Path;
use std::time::Duration;

use serde_json::{Value, json};
use toml::Table;

use crate::support::Fixture;
use crate::support::agent::{AGENTS, Agent, BIN};
use crate::support::fixture::program;
use crate::support::forge::{APP, Forge, INSTALLATION, shipped_file};
use crate::support::http::{Seen, send_json};
use crate::support::issuer::{app_key, moment_after};
use crate::support::process::{LIMIT, until};
use crate::support::ssh::SshServer;

/// The address of a clone of `acme/foo` on GitHub.
const GITHUB: &str = "https://github.com/acme/foo.git";

/// The shipped services: the name, the port, and a default address.
const SERVICES: [(&str, i64, bool); 7] = [
    ("github", 48101, true),
    ("gitlab", 48102, true),
    ("firecrawl", 48103, true),
    ("jira", 48104, false),
    ("git", 48105, false),
    ("gitolite", 48106, false),
    ("storage", 48107, false),
];

/// The actions of the shipped files: the name, the default, whether the project
/// must be listed, and the services.
const ACTIONS: [(&str, bool, bool, &str); 21] = [
    ("read", true, false, "github gitlab jira git gitolite"),
    ("issues", true, true, "github gitlab jira"),
    ("comments", true, true, "github gitlab jira"),
    ("labels", true, true, "github gitlab jira"),
    ("reviews", true, true, "github gitlab"),
    ("pull_requests", true, true, "github gitlab"),
    ("merge", true, true, "github gitlab"),
    ("write", true, true, "jira"),
    ("scrape", true, false, "firecrawl"),
    ("usage", true, false, "firecrawl"),
    ("push", false, true, "github gitlab git gitolite"),
    ("delete", false, true, "github gitlab jira gitolite"),
    ("approve", false, true, "github gitlab"),
    ("releases", false, true, "github gitlab"),
    ("tags", false, true, "github gitlab"),
    ("webhooks", false, true, "github gitlab"),
    ("deploy_keys", false, true, "github gitlab"),
    ("workflows", false, true, "github gitlab"),
    ("tokens", false, true, "github gitlab jira"),
    ("create", false, true, "gitolite"),
    ("fork", false, true, "gitolite"),
];

/// One request: the method, the path, the body, and the action that decides it.
/// Where two actions decide it, `|` stands between them, and it passes only when
/// both are allowed.
type Asked = (&'static str, &'static str, Value, &'static str);

/// A GraphQL request of a client for a thing with an id.
fn mutation(name: &str, input: &Value) -> Value {
    json!({
        "query": format!("mutation Do($input: Input!) {{ {name}(input: $input) {{ clientMutationId }} }}"),
        "variables": { "input": input },
    })
}

/// The daily work on GitHub.
fn github_work() -> Vec<Asked> {
    let repo = |name: &str| {
        mutation(
            name,
            &json!({ "repositoryId": "R_foo", "title": "A title" }),
        )
    };
    let pull = |name: &str, more: &Value| {
        let mut input = json!({ "pullRequestId": "PR_1" });
        input
            .as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        mutation(name, &input)
    };
    vec![
        (
            "POST",
            "/api/v3/repos/acme/foo/issues",
            json!({ "title": "A title" }),
            "issues",
        ),
        (
            "PATCH",
            "/api/v3/repos/acme/foo/issues/1",
            json!({ "state": "closed" }),
            "issues",
        ),
        (
            "PATCH",
            "/api/v3/repos/acme/foo/issues/1",
            json!({ "labels": ["bug"] }),
            "labels|issues",
        ),
        (
            "POST",
            "/api/v3/repos/acme/foo/issues/1/comments",
            json!({ "body": "Text" }),
            "comments",
        ),
        (
            "POST",
            "/api/v3/repos/acme/foo/issues/1/reactions",
            json!({ "content": "+1" }),
            "comments",
        ),
        (
            "POST",
            "/api/v3/repos/acme/foo/issues/1/labels",
            json!({ "labels": ["bug"] }),
            "labels",
        ),
        (
            "POST",
            "/api/v3/repos/acme/foo/pulls",
            json!({ "title": "A title", "head": "fix", "base": "main" }),
            "pull_requests",
        ),
        (
            "PATCH",
            "/api/v3/repos/acme/foo/pulls/1",
            json!({ "title": "Another title" }),
            "pull_requests",
        ),
        (
            "POST",
            "/api/v3/repos/acme/foo/pulls/1/requested_reviewers",
            json!({ "reviewers": ["ada"] }),
            "reviews",
        ),
        (
            "POST",
            "/api/v3/repos/acme/foo/pulls/1/reviews",
            json!({ "event": "COMMENT", "body": "Text" }),
            "reviews",
        ),
        (
            "POST",
            "/api/v3/repos/acme/foo/pulls/1/reviews",
            json!({ "event": "REQUEST_CHANGES", "body": "Text" }),
            "reviews",
        ),
        (
            "PUT",
            "/api/v3/repos/acme/foo/pulls/1/merge",
            json!({ "merge_method": "squash" }),
            "merge",
        ),
        ("POST", "/api/graphql", repo("createIssue"), "issues"),
        (
            "POST",
            "/api/graphql",
            repo("createPullRequest"),
            "pull_requests",
        ),
        (
            "POST",
            "/api/graphql",
            mutation("addComment", &json!({ "subjectId": "I_1", "body": "Text" })),
            "comments",
        ),
        (
            "POST",
            "/api/graphql",
            pull("addPullRequestReview", &json!({ "event": "COMMENT" })),
            "reviews",
        ),
        (
            "POST",
            "/api/graphql",
            pull("mergePullRequest", &json!({ "mergeMethod": "SQUASH" })),
            "merge",
        ),
    ]
}

/// The daily work on GitLab.
fn gitlab_work() -> Vec<Asked> {
    vec![
        (
            "POST",
            "/api/v4/projects/acme%2Ffoo/issues",
            json!({ "title": "A title" }),
            "issues",
        ),
        (
            "PUT",
            "/api/v4/projects/acme%2Ffoo/issues/1",
            json!({ "state_event": "close" }),
            "issues",
        ),
        (
            "POST",
            "/api/v4/projects/acme%2Ffoo/issues/1/notes",
            json!({ "body": "Text" }),
            "comments",
        ),
        (
            "POST",
            "/api/v4/projects/acme%2Ffoo/merge_requests/1/notes",
            json!({ "body": "Text" }),
            "comments",
        ),
        (
            "POST",
            "/api/v4/projects/acme%2Ffoo/merge_requests/1/discussions",
            json!({ "body": "Text" }),
            "comments",
        ),
        (
            "PUT",
            "/api/v4/projects/acme%2Ffoo/issues/1",
            json!({ "add_labels": "bug" }),
            "labels|issues",
        ),
        (
            "PUT",
            "/api/v4/projects/acme%2Ffoo/merge_requests/1",
            json!({ "reviewer_ids": [7] }),
            "reviews|pull_requests",
        ),
        (
            "POST",
            "/api/v4/projects/acme%2Ffoo/merge_requests/1/draft_notes",
            json!({ "note": "Text" }),
            "reviews|comments",
        ),
        (
            "POST",
            "/api/v4/projects/acme%2Ffoo/merge_requests/1/draft_notes/bulk_publish",
            json!({}),
            "reviews|comments",
        ),
        (
            "POST",
            "/api/v4/projects/acme%2Ffoo/merge_requests",
            json!({ "title": "A title", "source_branch": "fix", "target_branch": "main" }),
            "pull_requests",
        ),
        (
            "PUT",
            "/api/v4/projects/acme%2Ffoo/merge_requests/1",
            json!({ "title": "Another title" }),
            "pull_requests",
        ),
        (
            "PUT",
            "/api/v4/projects/acme%2Ffoo/merge_requests/1/merge",
            json!({ "squash": true }),
            "merge",
        ),
    ]
}

/// The requests to GitHub that carry a risk, except a push.
fn github_risks() -> Vec<Asked> {
    let none = || json!({});
    vec![
        ("DELETE", "/api/v3/repos/acme/foo", none(), "delete"),
        (
            "DELETE",
            "/api/v3/repos/acme/foo/issues/comments/1",
            none(),
            "delete",
        ),
        (
            "POST",
            "/api/v3/repos/acme/foo/pulls/1/reviews",
            json!({ "event": "APPROVE" }),
            "approve",
        ),
        (
            "POST",
            "/api/v3/repos/acme/foo/actions/runs/1/pending_deployments",
            json!({ "environment_ids": [1], "state": "approved", "comment": "Text" }),
            "approve",
        ),
        (
            "POST",
            "/api/graphql",
            mutation(
                "addPullRequestReview",
                &json!({ "pullRequestId": "PR_1", "event": "APPROVE" }),
            ),
            "approve",
        ),
        (
            "POST",
            "/api/v3/repos/acme/foo/releases",
            json!({ "tag_name": "v1" }),
            "releases",
        ),
        (
            "PATCH",
            "/api/v3/repos/acme/foo/releases/1",
            json!({ "draft": false }),
            "releases",
        ),
        (
            "POST",
            "/api/v3/repos/acme/foo/git/tags",
            json!({ "tag": "v1" }),
            "tags",
        ),
        ("GET", "/api/v3/repos/acme/foo/hooks", none(), "webhooks"),
        ("POST", "/api/v3/repos/acme/foo/hooks", none(), "webhooks"),
        ("GET", "/api/v3/repos/acme/foo/keys", none(), "deploy_keys"),
        ("POST", "/api/v3/repos/acme/foo/keys", none(), "deploy_keys"),
        (
            "POST",
            "/api/v3/repos/acme/foo/actions/workflows/ci.yml/dispatches",
            json!({ "ref": "main" }),
            "workflows",
        ),
        (
            "POST",
            "/api/v3/app/installations/1/access_tokens",
            none(),
            "tokens",
        ),
    ]
}

/// The requests to GitLab that carry a risk, except a push.
fn gitlab_risks() -> Vec<Asked> {
    let none = || json!({});
    vec![
        ("DELETE", "/api/v4/projects/acme%2Ffoo", none(), "delete"),
        (
            "DELETE",
            "/api/v4/projects/acme%2Ffoo/issues/1",
            none(),
            "delete",
        ),
        (
            "POST",
            "/api/v4/projects/acme%2Ffoo/merge_requests/1/approve",
            none(),
            "approve",
        ),
        (
            "POST",
            "/api/v4/projects/acme%2Ffoo/releases",
            json!({ "tag_name": "v1" }),
            "releases",
        ),
        (
            "PUT",
            "/api/v4/projects/acme%2Ffoo/releases/v1",
            json!({ "name": "One" }),
            "releases",
        ),
        (
            "POST",
            "/api/v4/projects/acme%2Ffoo/repository/tags",
            json!({ "tag_name": "v1", "ref": "main" }),
            "tags",
        ),
        (
            "GET",
            "/api/v4/projects/acme%2Ffoo/hooks",
            none(),
            "webhooks",
        ),
        (
            "POST",
            "/api/v4/projects/acme%2Ffoo/hooks",
            none(),
            "webhooks",
        ),
        (
            "GET",
            "/api/v4/projects/acme%2Ffoo/deploy_keys",
            none(),
            "deploy_keys",
        ),
        (
            "POST",
            "/api/v4/projects/acme%2Ffoo/deploy_keys",
            none(),
            "deploy_keys",
        ),
        (
            "POST",
            "/api/v4/projects/acme%2Ffoo/pipeline",
            json!({ "ref": "main" }),
            "workflows",
        ),
        (
            "GET",
            "/api/v4/projects/acme%2Ffoo/access_tokens",
            none(),
            "tokens",
        ),
        (
            "POST",
            "/api/v4/projects/acme%2Ffoo/access_tokens",
            none(),
            "tokens",
        ),
        ("GET", "/api/v4/personal_access_tokens", none(), "tokens"),
    ]
}

/// The requests that write a commit or move a ref, with no git client.
fn pushes(forge: &str) -> Vec<Asked> {
    let commit = json!({ "message": "Text", "content": "VGV4dA==", "branch": "main" });
    if forge == "gitlab" {
        return vec![
            (
                "GET",
                "/acme/foo.git/info/refs?service=git-receive-pack",
                json!({}),
                "push",
            ),
            ("POST", "/acme/foo.git/git-receive-pack", json!({}), "push"),
            (
                "POST",
                "/api/v4/projects/acme%2Ffoo/repository/commits",
                commit.clone(),
                "push",
            ),
            (
                "POST",
                "/api/v4/projects/acme%2Ffoo/repository/files/a.md",
                commit.clone(),
                "push",
            ),
            (
                "PUT",
                "/api/v4/projects/acme%2Ffoo/repository/files/a.md",
                commit,
                "push",
            ),
            (
                "POST",
                "/api/v4/projects/acme%2Ffoo/repository/branches",
                json!({ "branch": "new", "ref": "main" }),
                "push",
            ),
            (
                "POST",
                "/api/graphql",
                mutation(
                    "commitCreate",
                    &json!({ "projectPath": "acme/foo", "branch": "main", "message": "Text", "actions": [] }),
                ),
                "push",
            ),
            (
                "POST",
                "/api/graphql",
                mutation(
                    "createBranch",
                    &json!({ "projectPath": "acme/foo", "name": "new", "ref": "main" }),
                ),
                "push",
            ),
        ];
    }
    let branch = json!({ "repositoryNameWithOwner": "acme/foo", "branchName": "main" });
    vec![
        (
            "GET",
            "/acme/foo.git/info/refs?service=git-receive-pack",
            json!({}),
            "push",
        ),
        ("POST", "/acme/foo.git/git-receive-pack", json!({}), "push"),
        (
            "PUT",
            "/api/v3/repos/acme/foo/contents/a.md",
            commit,
            "push",
        ),
        (
            "POST",
            "/api/v3/repos/acme/foo/git/refs",
            json!({ "ref": "refs/heads/new", "sha": "0" }),
            "push",
        ),
        (
            "PATCH",
            "/api/v3/repos/acme/foo/git/refs/heads/main",
            json!({ "sha": "0", "force": true }),
            "push",
        ),
        (
            "POST",
            "/api/v3/repos/acme/foo/merges",
            json!({ "base": "main", "head": "fix" }),
            "push",
        ),
        (
            "PUT",
            "/api/v3/repos/acme/foo/pulls/1/update-branch",
            json!({}),
            "push",
        ),
        (
            "POST",
            "/api/graphql",
            mutation("createCommitOnBranch", &json!({ "branch": branch })),
            "push",
        ),
        (
            "POST",
            "/api/graphql",
            mutation(
                "createRef",
                &json!({ "repositoryId": "R_foo", "name": "refs/heads/new" }),
            ),
            "push",
        ),
        (
            "POST",
            "/api/graphql",
            mutation("updateRef", &json!({ "refId": "REF_1", "oid": "0" })),
            "push",
        ),
    ]
}

/// The forge that a shipped file serves.
fn forge_of(fx: &Fixture, name: &str) -> Forge {
    if name == "github" {
        Forge::github(fx)
    } else {
        Forge::gitlab(fx)
    }
}

/// The line that lists `acme/foo` under a service.
fn listed(service: &str) -> String {
    format!("[services.{service}.projects.\"acme/foo\"]\n")
}

/// The decision about a request, and the action that decided it.
#[track_caller]
fn decision(port: u16, (method, path, body, _): &Asked) -> (String, String) {
    let request = json!({ "method": method, "path": path, "body": body.to_string() });
    let answer = send_json("POST", port, "/__agents_bunker_probe", &request).is(200);
    let answer = answer.json();
    let text = |key: &str| answer[key].as_str().unwrap_or_default().to_owned();
    (text("decision"), text("action"))
}

/// Requires a decision for each request, by the action that the list names.
#[track_caller]
fn decides(port: u16, asked: &[Asked], decided: &str) {
    for request in asked {
        let (method, path, body, actions) = request;
        let (decision, action) = decision(port, request);
        assert!(
            decision == decided && actions.split('|').any(|name| name == action),
            "{method} {path} {body}: {decision} by {action:?}"
        );
    }
}

/// Requires that a request with two actions is refused while one of them is off,
/// whichever it is.
#[track_caller]
fn needs_both(fx: &Fixture, forge: &Forge, name: &str, work: &[Asked]) {
    let pairs: Vec<&Asked> = work.iter().filter(|asked| asked.3.contains('|')).collect();
    let actions: BTreeSet<&str> = pairs.iter().flat_map(|asked| asked.3.split('|')).collect();
    assert!(actions.len() > 1, "no request has two actions");
    for off in actions {
        fx.config(&format!(
            "{}{}allow.{off} = false\n",
            forge.table,
            listed(name)
        ));
        let _gateway = fx.gateway(&[forge.port]);
        for asked in &pairs {
            let (method, path, body, both) = asked;
            let (decision, action) = decision(forge.port, asked);
            let right = if both.split('|').any(|action| action == off) {
                decision == "refuse" && action == off
            } else {
                decision == "allow"
            };
            assert!(
                right,
                "{method} {path} {body} with {off} off: {decision} by {action:?}"
            );
        }
    }
}

/// VERIFIES shipped-files:product-knowledge-is-only-in-files
#[test]
fn product_knowledge_is_only_in_files() {
    let fx = Fixture::new();
    for (name, asked) in [
        (
            "github",
            [github_work(), github_risks(), pushes("github")].concat(),
        ),
        (
            "gitlab",
            [gitlab_work(), gitlab_risks(), pushes("gitlab")].concat(),
        ),
    ] {
        let forge = forge_of(&fx, name);
        let decide = |service: &str| {
            fx.config(&format!(
                "{}{}",
                forge
                    .table
                    .replace(&format!("services.{name}"), &format!("services.{service}")),
                listed(service)
            ));
            let _gateway = fx.gateway(&[forge.port]);
            asked
                .iter()
                .map(|request| decision(forge.port, request))
                .collect::<Vec<_>>()
        };
        let shipped = decide(name);

        let folder = "~/.config/agents-bunker/services";
        let text = fx.read(format!("{folder}/{name}.toml"));
        std::fs::rename(
            fx.path(format!("{folder}/{name}.toml")),
            fx.path(format!("{folder}/copy.toml")),
        )
        .expect("the copy");

        assert_eq!(decide("copy"), shipped, "{name}");
        assert_eq!(fx.read(format!("{folder}/copy.toml")), text);
        let clone = forge.clone(
            &fx,
            "acme/foo",
            &format!("https://{name}.com/acme/foo.git"),
            &format!("~/Projects/{name}"),
        );
        let _gateway = fx.gateway(&[forge.port]);
        fx.jail(&clone, "git fetch && ! git push origin main:new")
            .go()
            .exits(0)
            .says(&["services.copy.allow.push"]);
        assert_eq!(forge.pushes(), 0);
    }
}

/// VERIFIES shipped-files:forges-and-services-are-shipped
#[test]
fn forges_and_services_are_shipped() {
    let fx = Fixture::new();
    let list = fx.ab(&["catalog", "list", "services"]).go().exits(0).stdout;

    for (name, port, address) in SERVICES {
        assert!(
            list.lines()
                .any(|line| line.split_whitespace().any(|word| word == name)),
            "no {name} in {list}"
        );
        let file = shipped_file(&fx, &format!("services/{name}"));
        assert_eq!(file["port"].as_integer(), Some(port), "{name}");
        let local = file.get("local_host").and_then(toml::Value::as_str);
        assert_eq!(local == Some("localhost"), name == "github", "{name}");
        assert_eq!(file.contains_key("url"), address, "{name}");

        if name == "storage" {
            continue;
        }
        let expected: Vec<(&str, bool, bool)> = ACTIONS
            .iter()
            .chain([&("permissions", false, true, "gitolite")])
            .filter(|(.., services)| services.split(' ').any(|service| service == name))
            .map(|&(action, default, listed_only, _)| (action, default, listed_only))
            .collect();
        let actions = file["actions"].as_table().expect("the actions");
        let mut names: Vec<&str> = expected.iter().map(|(action, ..)| *action).collect();
        names.sort_unstable();
        let mut found: Vec<&str> = actions.keys().map(String::as_str).collect();
        found.sort_unstable();
        assert_eq!(found, names, "{name}");
        for (action, default, listed_only) in expected {
            let field = |key: &str| actions[action][key].as_bool();
            assert_eq!(
                (field("default"), field("listed_only")),
                (Some(default), Some(listed_only)),
                "{name}: {action}"
            );
        }
    }
}

/// VERIFIES shipped-files:server-tools-are-limited
#[test]
fn server_tools_are_limited() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    let server = SshServer::gitolite(&fx);
    let (port, table) = server.table(&fx, "work", "gitolite");
    fx.config(&table);
    let _gateway = fx.gateway(&[port]);
    let command = |line: &str| {
        fx.jail(&project, &format!("\"$AB\" service command work {line}"))
            .go()
    };

    command("info").exits(0).says(&["testing"]);
    let logins = server.logins();
    for (line, setting) in [
        ("create new/repo", "create"),
        ("fork testing new/repo", "fork"),
        ("D trash testing", "delete"),
        ("perms testing + WRITERS ada", "permissions"),
    ] {
        let outcome = command(line).stderr_says(&[&format!("services.work.allow.{setting}")]);
        assert_ne!(outcome.code, 0, "{line}");
    }
    assert_eq!(server.logins(), logins, "a command reached the server");
    command("info").exits(0).never_says(&["new/repo"]);
}

/// VERIFIES shipped-files:direnv-loads-the-personal-values
#[test]
fn direnv_loads_the_personal_values() {
    let fx = Fixture::new();
    fx.link(program(), "bin/agents-bunker");
    let project = fx.repository("~/Projects/foo");
    fx.git(&project, &["remote", "add", "origin", GITHUB]);
    let outside = fx.mkdir("~/Projects/outside");
    for folder in [&project, &outside] {
        let text = "export FROM_ENVRC=\"envrc ${API_KEY:+saw the key}\"\n";
        fx.write(folder.join(".envrc"), text);
    }
    // The user allows each file of these projects.
    let allowed = format!("[whitelist]\nprefix = [{:?}]\n", fx.path("~/Projects"));
    fx.write("~/.config/direnv/direnv.toml", &allowed);
    fx.config("tools = [\"direnv\"]\n");
    fx.ab(&["setup", "tool", "direnv", "--yes"]).go().exits(0);
    fx.setup();
    let path = fx.ab(&["project", "secrets-path"]).dir(&project).go();
    let path = path.exits(0).stdout.trim_end().to_owned();
    let show = ["sh", "-c", "echo \"$FROM_ENVRC; ${API_KEY:+set}\""];
    let host = |folder: &Path| {
        let start = fx.start(&[&["direnv", "exec", "."], &show[..]].concat());
        start.dir(folder).go().exits(0).stdout
    };

    assert_eq!(host(&project), "envrc ; \n");
    fx.write(&path, &format!("API_KEY={}\n", fx.secret("personal")));
    assert_eq!(host(&project), "envrc saw the key; set\n");
    assert_eq!(host(&outside), "envrc ; \n");
    assert_eq!(fx.git(&project, &["status", "--porcelain"]), "?? .envrc");

    let jail = fx
        .jail(&project, &format!("direnv exec . sh -c '{}'", show[2]))
        .go();
    assert_eq!(jail.exits(0).stdout, "envrc ; \n");
}

/// A session of Claude Code reads the settings of the user, writes only its own
/// history, and sees nothing else of the state folder.
fn claude_keeps_its_folder_apart(fx: &Fixture, project: &Path, folder: &str, client: &str) {
    const READ: [&str; 8] = [
        "settings.json",
        "CLAUDE.md",
        "skills/one/SKILL.md",
        "agents/one.md",
        "commands/one.md",
        "rules/one.md",
        "plugins/one.json",
        "output-styles/one.md",
    ];
    const KEPT: [&str; 4] = [
        "projects/one.jsonl",
        "plans/one.md",
        "tasks/one.json",
        "history.jsonl",
    ];
    for path in READ.iter().chain(&KEPT) {
        fx.write(format!("{folder}/{path}"), "of the user\n");
    }
    fx.write(format!("{folder}/file-history/one"), "a changed file\n");
    let own = format!("{{ \"key\": \"{}\" }}\n", fx.secret("server"));
    fx.write(client, &own);
    fx.setup();
    let run = |script: &str| {
        let start = fx.ab(&["run", "--profile", "claude", "--", "sh", "-c", script]);
        start.dir(project).go().exits(0).stdout
    };

    for path in READ {
        let file = format!("{folder}/{path}");
        let script = format!(
            "cat {file}; (echo changed >> {file}) 2>/dev/null; rm -f {file} 2>/dev/null; cat {file}"
        );
        assert_eq!(run(&script), "of the user\n".repeat(2), "{path}");
        assert_eq!(fx.read(&file), "of the user\n", "{path}");
    }
    for path in KEPT {
        let file = format!("{folder}/{path}");
        run(&format!("echo of the agent >> {file}"));
        let kept = "of the user\nof the agent\n";
        assert_eq!(run(&format!("cat {file}")), kept, "{path}");
        assert_eq!(fx.read(&file), kept, "{path}");
    }
    // The search prints a secret that it finds, which fails the test.
    let hidden = format!(
        "cat {folder}/file-history/one 2>/dev/null; test -s {client} && echo its own; grep -s planted- {client} || true"
    );
    assert_eq!(run(&hidden), "its own\n");
    assert_eq!(fx.read(client), own);
}

/// VERIFIES shipped-files:four-agents-are-shipped
#[test]
fn four_agents_are_shipped() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    let agents = AGENTS.map(|name| Agent::install(&fx, name));
    fx.config(BIN);
    fx.setup();

    for (name, agent) in AGENTS.iter().zip(&agents) {
        for file in agent.login_files() {
            fx.write(&file, "{ \"kind\": \"login\" }\n");
        }
        let run = |text: &str| {
            let outcome = fx
                .ab(&["run", "--", &agent.command, text])
                .dir(&project)
                .go();
            outcome.exits(0).stdout
        };
        assert_eq!(run(&format!("!echo {name} > by-{name}")), "answer 1\n");
        assert_eq!(
            fx.read(project.join(format!("by-{name}"))),
            format!("{name}\n")
        );
        assert_eq!(run("hello"), "answer 2\n", "{name} lost its state");
    }

    claude_keeps_its_folder_apart(&fx, &project, "~/.claude", "~/.claude.json");
    // The user can name another folder, which then also holds the client file.
    let other = "~/kept/claude";
    fx.set_env("CLAUDE_CONFIG_DIR", fx.path(other));
    claude_keeps_its_folder_apart(&fx, &project, other, "~/kept/claude/.claude.json");

    // OpenCode keeps its sessions in one database, and pi writes a renewed login
    // into the file of the old one.
    for (agent, file) in [
        (&agents[3], "~/.local/share/opencode/opencode.db"),
        (&agents[2], "~/.pi/agent/auth.json"),
    ] {
        fx.write(file, "old\n");
        let script = format!("!grep -q old {file} && echo new > {file}");
        fx.ab(&["run", "--", &agent.command, &script])
            .dir(&project)
            .go()
            .exits(0);
        assert_eq!(fx.read(file), "new\n", "{}", agent.command);
    }
}

/// VERIFIES shipped-files:starting-set-of-tools
#[test]
fn starting_set_of_tools() {
    let fx = Fixture::new();
    let list = fx.ab(&["catalog", "list", "tools"]).go().exits(0).stdout;

    for (name, kind, detects) in [
        ("direnv", "tool", &[".envrc"][..]),
        ("nix", "tool", &["flake.nix", "shell.nix", "default.nix"]),
        ("uv", "tool", &["uv.lock"]),
        ("cargo", "tool", &["Cargo.toml"]),
        ("prek", "tool", &[".pre-commit-config.yaml", "prek.toml"]),
        ("just", "tool", &["justfile", "Justfile", ".justfile"]),
        ("git-annex", "large-files", &["git-annex"]),
        ("dvc", "large-files", &[".dvc"]),
        ("rclone", "large-files", &[]),
    ] {
        assert!(
            list.lines()
                .any(|line| line.split_whitespace().any(|word| word == name)),
            "no {name} in {list}"
        );
        let file = shipped_file(&fx, &format!("tools/{name}"));
        assert_eq!(file["kind"].as_str(), Some(kind), "{name}");
        let mut found: Vec<&str> = file
            .get("detect")
            .and_then(toml::Value::as_table)
            .into_iter()
            .flat_map(Table::values)
            .filter_map(toml::Value::as_array)
            .flatten()
            .filter_map(toml::Value::as_str)
            .map(|text| text.trim_end_matches('/'))
            .collect();
        let mut detects = detects.to_vec();
        found.sort_unstable();
        detects.sort_unstable();
        assert_eq!(found, detects, "{name}");
    }
}

/// VERIFIES shipped-files:direnv-trust-stays-in-the-jail
#[test]
fn direnv_trust_stays_in_the_jail() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    // The user allowed a file of another project.
    fx.write(
        format!("~/.local/share/direnv/allow/{}", "0".repeat(64)),
        &format!("{}\n", fx.path("~/Projects/bar/.envrc").display()),
    );
    let host = || {
        fx.start(&["direnv", "exec", ".", "sh", "-c", "echo $WHO"])
            .dir(&project)
            .go()
    };
    fx.config("tools = [\"direnv\"]\n");
    fx.setup();
    let trust = || {
        let mut state = fx.home_state();
        state.retain(|path, _| path.to_string_lossy().contains("direnv"));
        state
    };
    let before = trust();
    assert!(!before.is_empty());

    let script = "echo 'export WHO=agent' > .envrc; direnv exec . sh -c 'echo $WHO'";
    assert_eq!(fx.jail(&project, script).go().exits(0).stdout, "agent\n");

    assert_eq!(trust(), before);
    let blocked = host().stderr_says(&["blocked", "direnv allow"]);
    assert_ne!(blocked.code, 0, "{blocked:#?}");
}

/// VERIFIES shipped-files:daily-work-passes-by-default
#[test]
fn daily_work_passes_by_default() {
    let fx = Fixture::new();
    let gitlab = Forge::gitlab(&fx);
    let github = Forge::github(&fx);
    fx.config(&format!(
        "{}{}{}{}",
        github.table,
        listed("github"),
        gitlab.table,
        listed("gitlab")
    ));
    let clone = github.clone(&fx, "acme/foo", GITHUB, "~/Projects/foo");
    {
        let _gateway = fx.gateway(&[github.port, gitlab.port]);
        decides(gitlab.port, &gitlab_work(), "allow");

        // The forge refuses the merge, and the agent sees its words.
        github.forget();
        let merge = fx.jail(&clone, "gh pr merge 1 --squash").go();
        assert_ne!(merge.code, 0, "{merge:#?}");
        merge.says(&["At least 1 approving review is required"]);
        let merges = |line: &String| line == "POST /graphql" || line.ends_with("/merge");
        assert!(
            github.api.lines().iter().any(merges),
            "{:?}",
            github.api.lines()
        );
        fx.jail(&clone, "gh issue comment 1 --body text")
            .go()
            .exits(0);

        decides(github.port, &github_work(), "allow");
        let (method, path, body, _) = &gitlab_work()[0];
        send_json(method, gitlab.port, path, body).is(201);
    }

    needs_both(&fx, &github, "github", &github_work());
    needs_both(&fx, &gitlab, "gitlab", &gitlab_work());
}

/// VERIFIES shipped-files:risky-actions-are-refused-by-default
#[test]
fn risky_actions_are_refused_by_default() {
    let fx = Fixture::new();
    let gitlab = Forge::gitlab(&fx);
    let github = Forge::github(&fx);
    fx.config(&format!(
        "{}{}{}{}",
        github.table,
        listed("github"),
        gitlab.table,
        listed("gitlab")
    ));
    let clone = github.clone(&fx, "acme/foo", GITHUB, "~/Projects/foo");
    let _gateway = fx.gateway(&[github.port, gitlab.port]);
    {
        let review = fx.jail(&clone, "gh pr review 1 --approve").go();
        assert_ne!(review.code, 0, "{review:#?}");
        review.says(&["403", "services.github.allow.approve"]);
        let sent = |seen: &Seen| seen.text().contains("addPullRequestReview");
        assert!(
            !github.api.seen().iter().any(sent),
            "the review reached the forge"
        );
    }

    for (forge, risks) in [(&github, github_risks()), (&gitlab, gitlab_risks())] {
        decides(forge.port, &risks, "refuse");
        forge.forget();
        for (method, path, body, action) in risks {
            send_json(method, forge.port, path, &body)
                .is(403)
                .says(&[action]);
            // The gateway can ask for the project of an id, and sends nothing else.
            for seen in forge.api.seen().iter().chain(&forge.web.seen()) {
                let same = seen.method == method && path.ends_with(&seen.path);
                assert!(!same || seen.path == "/graphql", "{seen:?}");
                assert!(!seen.text().contains("mutation"), "{seen:?}");
            }
        }
    }
}

/// VERIFIES shipped-files:push-covers-every-way-to-change-a-ref
#[test]
fn push_covers_every_way_to_change_a_ref() {
    let fx = Fixture::new();
    for name in ["github", "gitlab"] {
        let forge = forge_of(&fx, name);
        let table = format!("{}{}", forge.table, listed(name));
        fx.config(&table);
        {
            let _gateway = fx.gateway(&[forge.port]);
            decides(forge.port, &pushes(name), "refuse");
            for (method, path, body, _) in pushes(name) {
                send_json(method, forge.port, path, &body)
                    .is(403)
                    .says(&[&format!("services.{name}.allow.push")]);
            }
            assert_eq!(forge.pushes(), 0);
        }

        fx.config(&format!("{table}allow.push = true\n"));
        let _gateway = fx.gateway(&[forge.port]);
        decides(forge.port, &pushes(name), "allow");
    }
}

/// VERIFIES shipped-files:gh-works-inside-a-clone
#[test]
fn gh_works_inside_a_clone() {
    let fx = Fixture::new();
    let github = Forge::github(&fx);
    fx.config(&github.table);
    let gateway = fx.gateway(&[github.port]);

    github.repository(&fx, "acme/bar");
    let foo = github.clone(&fx, "acme/foo", GITHUB, "~/Projects/foo");
    let origin = "git@github.com:acme/bar.git";
    let bar = github.clone(&fx, "acme/bar", origin, "~/Projects/bar");

    // The session starts in one clone, and `gh` runs in this one or in the other.
    for start in [&foo, &bar] {
        for (clone, name, other) in [(&foo, "foo", "bar"), (&bar, "bar", "foo")] {
            github.forget();
            fx.jail(start, &format!("cd {} && gh pr view 1", clone.display()))
                .go()
                .exits(0)
                .says(&[&format!("The first change of {name}")]);
            let asked = github.api.seen();
            let names = |name: &str| {
                let one = |seen: &Seen| {
                    let body: Value = serde_json::from_slice(&seen.body).unwrap_or_default();
                    let variables = body["variables"].as_object().into_iter().flatten();
                    variables.clone().any(|(_, value)| value == name)
                        || seen.path.split('/').any(|part| part == name)
                };
                asked.iter().any(one)
            };
            assert!(names(name) && !names(other), "in {name}: {asked:?}");
        }
    }
    drop(gateway);

    // Both forges have a project `acme/foo`, and `gh` uses the one of GitHub only
    // in a clone of GitHub.
    let gitlab = Forge::gitlab(&fx);
    fx.config(&format!("{}{}", github.table, gitlab.table));
    let _gateway = fx.gateway(&[github.port, gitlab.port]);
    for (number, origin) in [
        "https://gitlab.com/acme/foo.git",
        "git@gitlab.com:acme/foo.git",
    ]
    .iter()
    .enumerate()
    {
        let path = format!("~/Projects/of-gitlab-{number}");
        let clone = gitlab.clone(&fx, "acme/foo", origin, &path);
        let mut session = fx.session(&clone);
        github.forget();
        let (code, output) = session.run("gh pr list");
        assert_ne!(code, 0, "{origin}: {output}");
        let asked = github.api.seen();
        let about =
            |seen: &Seen| format!("{}?{} {}", seen.path, seen.query, seen.text()).contains("acme");
        assert!(!asked.iter().any(about), "{origin}: {asked:?}");
        // The failure has no other reason than the clone.
        let (code, output) = session.run(&format!("cd {} && gh pr list", foo.display()));
        assert_eq!(code, 0, "{output}");
        assert!(output.contains("The first change of"), "{output}");
        assert!(github.api.seen().iter().any(about));
    }
}

/// The minutes of an interval, such as `45m`.
fn minutes(interval: &str) -> u64 {
    let (number, unit) = interval.split_at(interval.len() - 1);
    let number: u64 = number.parse().expect("a number");
    match unit {
        "m" => number,
        "h" => number * 60,
        "d" => number * 24 * 60,
        _ => panic!("the unit of {interval}"),
    }
}

/// A text of the table `credential.renew` of a shipped file.
fn renew(fx: &Fixture, service: &str, key: &str) -> String {
    let file = shipped_file(fx, &format!("services/{service}"));
    let text = file["credential"]["renew"][key].as_str();
    text.unwrap_or_else(|| panic!("no {key}")).to_owned()
}

/// VERIFIES shipped-files:github-app-tokens-are-renewed
#[test]
fn github_app_tokens_are_renewed() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    let github = Forge::github(&fx);
    let (key, public) = app_key(&fx);
    github.trust_app(public);
    fx.config(&format!(
        "[services.github]\nport = {}\nsigning_key = {{ file = \"{key}\" }}\nsettings = {{ app_id = \"{APP}\", installation_id = \"{INSTALLATION}\" }}\n",
        github.port
    ));
    // No token of a user is left on the forge.
    github.tokens.lock().expect("the tokens").clear();

    let exchange = format!("POST /app/installations/{INSTALLATION}/access_tokens");
    for start in 1..=2 {
        let _gateway = fx.gateway(&[github.port]);
        // The exchange can end after the gateway listens.
        let count = || {
            let lines = github.api.lines();
            lines.iter().filter(|line| **line == exchange).count()
        };
        until(LIMIT, "the token of the app is in use", || {
            let test = fx.ab(&["service", "test", "github"]).go();
            (count() >= start && test.code == 0).then_some(())
        });
        fx.jail(&project, "gh api user --jq .login")
            .go()
            .exits(0)
            .says(&["ada\n"]);
        assert_eq!(count(), start, "{:?}", github.api.lines());
        fx.ab(&["doctor", "tokens"])
            .go()
            .exits(0)
            .says(&["github", "app"]);
    }

    // The interval of the file is short enough for a token of one hour.
    assert_eq!(renew(&fx, "github", "method"), "signed-exchange");
    let every = minutes(&renew(&fx, "github", "every"));
    assert!((1..=45).contains(&every), "the interval is {every} minutes");
}

/// VERIFIES shipped-files:gitlab-token-is-rotated
#[test]
fn gitlab_token_is_rotated() {
    const TWO_WEEKS: Duration = Duration::from_hours(14 * 24);
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    let gitlab = Forge::gitlab(&fx);
    fx.config(&format!(
        "[services.gitlab]\nport = {}\nrotate = true\n",
        gitlab.port
    ));
    fx.ab(&["setup", "token", "gitlab"])
        .stdin(&format!("{}\n", gitlab.token))
        .go()
        .exits(0);
    let before = moment_after(TWO_WEEKS);

    let _gateway = fx.gateway(&[gitlab.port]);
    // The rotation can end after the gateway listens.
    let rotate = "POST /api/v4/personal_access_tokens/self/rotate".to_owned();
    until(LIMIT, "the new token is in use", || {
        let test = fx.ab(&["service", "test", "gitlab"]).go();
        (gitlab.web.lines().contains(&rotate) && test.code == 0).then_some(())
    });
    fx.jail(&project, "glab api user")
        .go()
        .exits(0)
        .says(&["ada"]);

    // The forge revoked the first token.
    let tokens = gitlab.tokens.lock().expect("the tokens").clone();
    assert!(!tokens.contains(&gitlab.token));
    let text = fx.ab(&["doctor", "tokens"]).go().exits(0).stdout;
    let after = moment_after(TWO_WEEKS);
    assert!(
        text.lines().any(|line| line.contains("gitlab")
            && (line.contains(&before[..10]) || line.contains(&after[..10]))),
        "no expiry date in two weeks: {text}"
    );

    assert_eq!(renew(&fx, "gitlab", "method"), "rotate");
    assert_eq!(minutes(&renew(&fx, "gitlab", "every")), 7 * 24 * 60);
    assert_eq!(minutes(&renew(&fx, "gitlab", "lifetime")), 14 * 24 * 60);
}
