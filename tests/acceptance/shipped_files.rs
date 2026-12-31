//! The tests of `SPEC-shipped-files.md`.

use std::collections::BTreeSet;
use std::path::Path;
use std::time::Duration;

use serde_json::{Value, json};

use crate::support::Fixture;
use crate::support::agent::{AGENTS, Agent, BIN};
use crate::support::fixture::stops_in_a_folder_of_the_host;
use crate::support::forge::{APP, Forge, INSTALLATION, shipped_file};
use crate::support::http::{Answer, Reply, Seen, Server, send, send_json};
use crate::support::issuer::{app_key, moment_after};
use crate::support::process::{LIMIT, until};
use crate::support::service::token_file;
use crate::support::ssh::SshServer;
use crate::support::storage::{RCLONE, Storage};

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
const ACTIONS: [(&str, bool, bool, &str); 22] = [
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
    ("permissions", false, true, "gitolite"),
];

/// The address of GraphQL on both forges.
const GRAPHQL: &str = "/api/graphql";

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

/// The changes of GraphQL that the file `github` names: the actions, the field
/// that names the object, and the changes.
const CHANGES: [(&str, &str, &[&str]); 19] = [
    ("issues", "repositoryId", &["createIssue"]),
    ("issues", "id", &["updateIssue"]),
    (
        "issues",
        "issueId",
        &[
            "closeIssue",
            "reopenIssue",
            "pinIssue",
            "unpinIssue",
            "updateIssueIssueType",
            "addSubIssue",
            "removeSubIssue",
            "addBlockedBy",
            "removeBlockedBy",
        ],
    ),
    (
        "issues|pull_requests",
        "lockableId",
        &["lockLockable", "unlockLockable"],
    ),
    (
        "issues|pull_requests",
        "assignableId",
        &["replaceActorsForAssignable"],
    ),
    ("comments", "subjectId", &["addComment"]),
    ("comments", "id", &["updateIssueComment"]),
    (
        "labels",
        "labelableId",
        &["addLabelsToLabelable", "removeLabelsFromLabelable"],
    ),
    (
        "reviews",
        "pullRequestId",
        &[
            "addPullRequestReview",
            "requestReviews",
            "requestReviewsByLogin",
        ],
    ),
    ("pull_requests", "repositoryId", &["createPullRequest"]),
    (
        "pull_requests",
        "pullRequestId",
        &[
            "updatePullRequest",
            "closePullRequest",
            "reopenPullRequest",
            "markPullRequestReadyForReview",
            "convertPullRequestToDraft",
        ],
    ),
    (
        "merge",
        "pullRequestId",
        &[
            "mergePullRequest",
            "enablePullRequestAutoMerge",
            "disablePullRequestAutoMerge",
        ],
    ),
    ("push", "branch", &["createCommitOnBranch"]),
    (
        "push",
        "repositoryId",
        &["createRef", "updateRefs", "mergeBranch"],
    ),
    ("push", "refId", &["updateRef"]),
    ("push", "issueId", &["createLinkedBranch"]),
    (
        "push",
        "pullRequestId",
        &["updatePullRequestBranch", "revertPullRequest"],
    ),
    ("delete", "issueId", &["deleteIssue"]),
    ("delete", "id", &["deleteIssueComment"]),
];

/// The changes that name a second repository, and the field of it.
const SECOND: [(&str, &str); 6] = [
    ("addSubIssue", "subIssueId"),
    ("removeSubIssue", "subIssueId"),
    ("addBlockedBy", "blockingIssueId"),
    ("removeBlockedBy", "blockingIssueId"),
    ("closeIssue", "duplicateIssueId"),
    ("createLinkedBranch", "repositoryId"),
];

/// The changes of a project board.
const BOARDS: [&str; 20] = [
    "addProjectV2DraftIssue",
    "addProjectV2ItemById",
    "archiveProjectV2Item",
    "clearProjectV2ItemFieldValue",
    "copyProjectV2",
    "createProjectV2",
    "createProjectV2Field",
    "deleteProjectV2",
    "deleteProjectV2Field",
    "deleteProjectV2Item",
    "linkProjectV2ToRepository",
    "linkProjectV2ToTeam",
    "markProjectV2AsTemplate",
    "unarchiveProjectV2Item",
    "unlinkProjectV2FromRepository",
    "unlinkProjectV2FromTeam",
    "unmarkProjectV2AsTemplate",
    "updateProjectV2",
    "updateProjectV2DraftIssue",
    "updateProjectV2ItemFieldValue",
];

/// The start of the reason for a change of a project board, and its end.
const BOARD: [&str; 2] = [
    "a project board belongs to no repository, so no setting opens it. Only the board did not change.",
    "If this command also creates an issue or a pull request, that one exists already, so do not create it again",
];

/// The value of a field that names an object in the repository `acme/<name>`.
fn id(field: &str, name: &str) -> Value {
    let start = match field {
        "repositoryId" => "R",
        "pullRequestId" => "PR",
        "refId" => "REF",
        "branch" => {
            let whole = format!("acme/{name}");
            return json!({ "repositoryNameWithOwner": whole, "branchName": "main" });
        }
        _ => "I",
    };
    json!(format!("{start}_{name}"))
}

/// The field of `CHANGES` for one change.
fn field_of(change: &str) -> &'static str {
    let found = CHANGES.iter().find(|(.., names)| names.contains(&change));
    found.expect("a change of the list").1
}

/// One change of an object in `acme/<name>`, with more fields in its input.
fn change(name: &str, repository: &str, more: &[(&str, Value)]) -> Value {
    let field = field_of(name);
    let mut input = json!({ field: id(field, repository) });
    for (key, value) in more {
        input[*key] = value.clone();
    }
    mutation(name, &input)
}

/// Each change of the list with one of these actions, in `acme/foo`.
fn changes(actions: &[&str]) -> Vec<Asked> {
    let mut asked = Vec::new();
    for (action, _, names) in CHANGES.iter().filter(|row| actions.contains(&row.0)) {
        for name in *names {
            let optional = ["closeIssue", "createLinkedBranch"].contains(name);
            let second = SECOND.iter().find(|row| row.0 == *name && !optional);
            let mut more: Vec<_> = second
                .map(|row| (row.1, id(row.1, "foo")))
                .into_iter()
                .collect();
            more.push(("projectIds", json!([])));
            asked.push(("POST", GRAPHQL, change(name, "foo", &more), *action));
        }
    }
    asked
}

/// The daily work on GitHub.
fn github_work() -> Vec<Asked> {
    let mut work = changes(&[
        "issues",
        "issues|pull_requests",
        "comments",
        "labels",
        "reviews",
        "pull_requests",
        "merge",
    ]);
    // A text of `gh issue create` can name the agent of the forge.
    let text = json!("Ask copilot-swe-agent about it");
    work.push((
        "POST",
        GRAPHQL,
        change("createIssue", "foo", &[("body", text)]),
        "issues",
    ));
    // Only the target repository of a pull request counts.
    let head = ("headRepositoryId", id("repositoryId", "bar"));
    work.push((
        "POST",
        GRAPHQL,
        change("createPullRequest", "foo", &[head]),
        "pull_requests",
    ));
    work.extend(github_rest());
    work
}

/// The daily work on GitHub through REST.
fn github_rest() -> Vec<Asked> {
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
        (
            "POST",
            "/api/v3/repos/acme/foo/pulls",
            json!({ "title": "A title", "head": "other:fix", "base": "main" }),
            "pull_requests",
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
    let mut risks = changes(&["delete"]);
    risks.extend(vec![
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
    ]);
    risks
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
                "push|read",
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
                GRAPHQL,
                mutation(
                    "commitCreate",
                    &json!({ "projectPath": "acme/foo", "branch": "main", "message": "Text", "actions": [] }),
                ),
                "push",
            ),
            (
                "POST",
                GRAPHQL,
                mutation(
                    "createBranch",
                    &json!({ "projectPath": "acme/foo", "name": "new", "ref": "main" }),
                ),
                "push",
            ),
        ];
    }
    // The agent of the forge as the assignee can push to a branch.
    let agent = "copilot-swe-agent[bot]";
    let assigned = ("actorLogins", json!([agent]));
    let mut pushes = changes(&["push"]);
    pushes.extend(vec![
        (
            "GET",
            "/acme/foo.git/info/refs?service=git-receive-pack",
            json!({}),
            "push|read",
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
            GRAPHQL,
            change("replaceActorsForAssignable", "foo", &[assigned]),
            "push|issues|pull_requests",
        ),
        (
            "POST",
            "/api/v3/repos/acme/foo/issues/1/assignees",
            json!({ "assignees": [agent] }),
            "push|issues",
        ),
        (
            "POST",
            "/api/v3/repos/acme/foo/issues",
            json!({ "title": "A title", "assignees": [agent] }),
            "push|issues",
        ),
        (
            "PATCH",
            "/api/v3/repos/acme/foo/issues/1",
            json!({ "assignees": [agent] }),
            "push|issues",
        ),
        // The gateway reads a word and not its place.
        (
            "POST",
            "/api/v3/repos/acme/foo/issues",
            json!({ "title": "Ask copilot-swe-agent about it" }),
            "push|issues",
        ),
    ]);
    pushes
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

/// The lines that list `acme/foo` with each action of the service open, except
/// one.
fn opened(service: &str, off: &str) -> String {
    let mut lines = listed(service);
    for (action, _, _, services) in ACTIONS {
        if services.split(' ').any(|name| name == service) {
            let value = action != off;
            lines.extend(["allow.", action, " = ", &value.to_string(), "\n"]);
        }
    }
    lines
}

/// What the probe says about a request.
#[track_caller]
fn probe(port: u16, method: &str, path: &str, body: &Value) -> Value {
    let request = json!({ "method": method, "path": path, "body": body.to_string() });
    let answer = send_json("POST", port, "/__agents_bunker_probe", &request);
    answer.is(200).json()
}

/// The decision about a request, and the action that decided it.
#[track_caller]
fn decision(port: u16, (method, path, body, _): &Asked) -> (String, String) {
    let answer = probe(port, method, path, body);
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
#[ignore = "proves that a renamed copy of a forge file decides the same; needs the API rules in the shipped forge files"]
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

/// Reads a page as a client of Firecrawl does, and prints the answer with its
/// headers.
const SCRAPE: &str = r#"
import os, urllib.request

request = urllib.request.Request(
    os.environ["FIRECRAWL_API_URL"] + "/v2/scrape",
    data=b'{"url": "https://page.example/"}',
    headers={
        "Authorization": "Bearer " + os.environ["FIRECRAWL_API_KEY"],
        "Content-Type": "application/json",
    },
)
with urllib.request.urlopen(request, timeout=20) as answer:
    print(answer.status, answer.headers, answer.read().decode())
"#;

/// VERIFIES gateway:credential-is-added-on-the-host
#[test]
fn firecrawl_works_from_a_session() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    fx.write(project.join("scrape.py"), SCRAPE);
    let server = Server::start(|_| Answer::json(200, &json!({ "markdown": "the page" })));
    let (token, source) = token_file(&fx, "firecrawl");
    let port = fx.port();
    fx.config(&format!(
        "[services.firecrawl]\nurl = \"{}\"\nport = {port}\ntoken = {source}\n",
        server.url
    ));
    let _gateway = fx.gateway(&[port]);

    // The fixture refuses the token in each output, the variables included.
    fx.jail(&project, "env; python3 scrape.py")
        .go()
        .exits(0)
        .says(&["the page"]);
    assert_eq!(server.lines(), ["POST /v2/scrape"]);
    let seen = &server.seen()[0];
    let values: Vec<_> = seen.headers.get_all("authorization").iter().collect();
    assert_eq!(values, [format!("Bearer {token}").as_str()]);
    assert_eq!(seen.text(), "{\"url\": \"https://page.example/\"}");
}

/// VERIFIES shipped-files:forges-and-services-are-shipped
#[test]
#[ignore = "proves that Jira passes only the listed addresses; needs the address rules and the client file in the shipped Jira file"]
fn jira_has_rules_for_its_addresses_only() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    let server = Server::start(|_| Answer::json(200, &json!({})));
    let (_, token) = token_file(&fx, "jira");
    let port = fx.port();
    let table = format!(
        "[services.jira]\nurl = \"{}\"\nport = {port}\ntoken = {token}\n",
        server.url
    );
    fx.config(&table);
    {
        let _gateway = fx.gateway(&[port]);
        for (method, path, status) in [
            ("GET", "/rest/api/2/myself", 200),
            ("POST", "/rest/api/1.0/render", 200),
            ("GET", "/rest/agile/1.0/board", 200),
            ("GET", "/secure/attachment/1/a.txt", 200),
            ("GET", "/rest/other/1.0/list", 403),
            ("GET", "/rest/api/3/myself", 403),
            ("GET", "/rest/api/1.0/render", 403),
            ("GET", "/rest/api/1.0/other", 403),
            ("POST", "/secure/attachment/1/a.txt", 403),
            ("GET", "/rest/pat/latest/tokens", 403),
            ("PUT", "/rest/agile/1.0/sprint/1", 403),
            ("GET", "/", 403),
        ] {
            server.forget();
            send_json(method, port, path, &json!({})).is(status);
            let line = format!("{method} {path}");
            let expected: &[String] = if status == 200 { &[line] } else { &[] };
            assert_eq!(server.lines(), expected, "{method} {path}");
        }
    }

    // The client works without a login name, and its file holds the one that the
    // user gives.
    let show = "cat \"$JIRA_CONFIG_FILE\"";
    let without = fx.jail(&project, show).go().exits(0).stdout;
    let local = |text: &str| {
        text.lines()
            .any(|line| line.starts_with("installation:") && line.contains("Local"))
    };
    assert!(local(&without), "{without}");
    assert!(!without.contains("login"), "{without}");
    fx.config(&format!("{table}settings.login = \"ada-of-jira\"\n"));
    let with = fx.jail(&project, show).go().exits(0).stdout;
    assert!(local(&with) && with.contains("ada-of-jira"), "{with}");
}

/// VERIFIES shipped-files:forges-and-services-are-shipped
#[test]
#[ignore = "proves that each shipped service has its port, address, and permissions; needs the rest of the shipped service files"]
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
        let expected = if name == "github" {
            "127.0.0.3"
        } else {
            "127.0.0.2"
        };
        assert_eq!(local.unwrap_or("127.0.0.2"), expected, "{name}");
        assert_eq!(file.contains_key("url"), address, "{name}");
        if ["git", "gitolite"].contains(&name) {
            let test = &file["test"];
            let path = "/{project}/info/refs?service=git-upload-pack";
            assert_eq!(test["method"].as_str(), Some("GET"), "{name}");
            assert_eq!(test["path"].as_str(), Some(path), "{name}");
            assert_eq!(test["status"].as_integer(), Some(200), "{name}");
        }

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
#[ignore = "proves that gitolite commands that change something are refused; needs `service command` and the shipped gitolite file"]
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

/// A session of Claude Code reads the settings of the user, writes only its own
/// history, and sees nothing else of the state folder.
fn claude_keeps_its_folder_apart(fx: &Fixture, project: &Path, folder: &str, client: &str) {
    const READ: [&str; 13] = [
        "settings.json",
        "CLAUDE.md",
        "skills/one/SKILL.md",
        "agents/one.md",
        "commands/one.md",
        "rules/one.md",
        "plugins/installed_plugins.json",
        "plugins/cache/foo/one/skills/two/SKILL.md",
        "plugins/marketplaces/foo/list.json",
        "output-styles/one.md",
        "hooks/one",
        "statusline-command.sh",
        "statusline.sh",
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
    // The address of a remote in a `.git` folder can hold a token, and a plugin can
    // save one.
    for path in [
        "marketplaces/foo/.git/config",
        "marketplaces/foo/deep/.git/config",
        "cache/foo/one/.git/config",
        "data/one/state",
    ] {
        let token = format!("{}\n", fx.secret("plugin"));
        fx.write(format!("{folder}/plugins/{path}"), &token);
    }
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
    let search = format!("grep -rls 'plante[d]-' {folder}/plugins || true");
    assert_eq!(run(&search), "", "{folder}: a token shows");
    assert_eq!(fx.read(client), own);
}

/// VERIFIES shipped-files:codex-commands-cannot-read-the-login
#[test]
fn codex_gets_an_argument_with_the_folder_of_its_sessions() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    // Codex does not start where the argument names the folder through a link.
    let disk = fx.mkdir("disk/share");
    fx.mkdir("~/.local");
    fx.link(&disk, "~/.local/share");
    let codex = Agent::install(&fx, "codex");
    // Takes the place of Codex, and prints each argument on a line. That the real
    // one then refuses the folder, only a session with a real login can show.
    let command = &codex.command;
    fx.script(
        format!("bin/{command}"),
        "#!/bin/sh\nprintf '%s\\n' \"$@\"\ncd \"$CODEX_HOME\" && pwd -P\n",
    );
    fx.catalog(
        "agents/mine",
        "description = \"Codex of the user\"\nextends = \"codex\"\n\
         login.files = [\"$CODEX_HOME/first.json\", \"$CODEX_HOME/second.json\"]\n",
    );
    let state = Path::new(&codex.state);
    let inside = state
        .strip_prefix("~/.local/share")
        .expect("the data folder");
    let real = disk.join(inside).display().to_string();
    let link = fx.path("~/.local/share").display().to_string();

    // The second configuration shows the link in the session.
    let both = format!("\", \"~/.local\", \"{}\"]", disk.display());
    for (config, linked) in [(BIN.to_owned(), false), (BIN.replace("\"]", &both), true)] {
        fx.config(&config);
        fx.setup();
        for profile in ["codex", "mine"] {
            let args = ["run", "--profile", profile, "--", command, "hello", "you"];
            let outcome = fx.ab(&args).dir(&project).go().exits(0);
            let mut lines: Vec<&str> = outcome.stdout.lines().collect();
            let place = lines.pop().expect("the path in the session");
            let split = lines.len().saturating_sub(2);
            assert_eq!(lines[split..], ["hello", "you"], "{profile}: {lines:?}");
            // The later one of two such arguments replaces the earlier one.
            let named = |line: &&&str| {
                line.split(['"', '\''])
                    .any(|part| part.trim_end_matches('/') == place)
            };
            let count = lines[..split].iter().filter(named).count();
            assert_eq!(count, 1, "{profile}: no {place} in {lines:?}");
            // Codex makes no copy of a shell that a planted file can start.
            let off = "--config=features.shell_snapshot=false";
            assert!(lines[..split].contains(&off), "{profile}: {lines:?}");
            if linked {
                assert_eq!(place, real, "{profile}");
                assert!(!outcome.stdout.contains(&link), "{profile}: {lines:?}");
            }
            for text in ["{$", "$CODEX_HOME", "login_file"] {
                assert!(!outcome.stdout.contains(text), "{profile}: {lines:?}");
            }
        }
    }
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
    for (agent, name) in [(&agents[3], "opencode.db"), (&agents[2], "auth.json")] {
        let file = |files: Vec<String>| {
            let found = files.into_iter().find(|file| file.ends_with(name));
            found.unwrap_or_else(|| panic!("{} names no {name}", agent.command))
        };
        let shown = file(agent.login_files_in_the_jail());
        let file = file(agent.login_files());
        fx.write(&file, "old\n");
        let script = format!("!grep -q old {shown} && echo new > {shown}");
        fx.ab(&["run", "--", &agent.command, &script])
            .dir(&project)
            .go()
            .exits(0);
        assert_eq!(fx.read(&file), "new\n", "{}", agent.command);
    }
}

/// VERIFIES shipped-files:starting-set-of-tools
#[test]
fn starting_set_of_tools() {
    let fx = Fixture::new();
    let list = fx.ab(&["catalog", "list", "tools"]).go().exits(0).stdout;

    for (name, kind) in [
        ("direnv", "tool"),
        ("nix", "tool"),
        ("uv", "tool"),
        ("cargo", "tool"),
        ("prek", "tool"),
        ("just", "tool"),
        ("git-annex", "large-files"),
        ("rclone", "large-files"),
    ] {
        assert!(
            list.lines()
                .any(|line| line.split_whitespace().any(|word| word == name)),
            "no {name} in {list}"
        );
        let file = shipped_file(&fx, &format!("tools/{name}"));
        assert_eq!(file["kind"].as_str(), Some(kind), "{name}");
    }
    let file = shipped_file(&fx, "tools/git-annex");
    for (key, value) in [
        ("annex.security.allowed-ip-addresses", "127.0.0.2 127.0.0.3"),
        ("annex.cachecreds", "false"),
    ] {
        assert_eq!(file["git_config"][key].as_str(), Some(value), "{key}");
    }
}

/// VERIFIES shipped-files:starting-set-of-tools
#[test]
fn caches_with_programs_belong_to_the_sessions() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    // What the host has: caches, interpreters, and programs.
    let folders = [
        "~/.cache/uv",
        "~/.local/share/uv",
        "~/.cargo",
        "~/.cache/prek",
        "~/.cache/nix",
    ];
    for folder in folders {
        fx.write(format!("{folder}/of-the-host"), "content\n");
    }
    let shown = [
        "~/.local/share/uv/python/one/bin/python",
        "~/.cargo/bin/one",
        "~/.cargo/config.toml",
        "~/.rustup/toolchains/one/bin/rustc",
        "~/.config/nix/nix.conf",
    ];
    for file in shown {
        fx.write(file, "# content\n");
    }
    let host = || {
        let mut state = fx.home_state();
        let folders = folders.map(|folder| fx.path(folder));
        let toolchains = fx.path("~/.rustup");
        state.retain(|path, _| {
            path.starts_with(&toolchains) || folders.iter().any(|folder| path.starts_with(folder))
        });
        state
    };
    let before = host();
    fx.config("tools = [\"uv\", \"cargo\", \"prek\", \"nix\"]\n");
    let names = [
        "UV_CACHE_DIR",
        "UV_TOOL_DIR",
        "CARGO_HOME",
        "PREK_HOME",
        "NIX_CACHE_HOME",
    ];

    let writes = names
        .map(|name| format!("mkdir -p \"${name}/bin\" && echo {name} > \"${name}/bin/{name}\""));
    let mut session = fx.session(&project);
    for write in &writes {
        assert_eq!(session.run(write), (0, String::new()), "{write}");
    }
    let own = fx.path("~/.cache/agents-bunker");
    for name in names {
        let (_, folder) = session.run(&format!("echo \"${name}\""));
        assert!(Path::new(folder.trim_end()).starts_with(&own), "{folder}");
    }
    let downloads = session.run("echo \"$UV_PYTHON_DOWNLOADS\"");
    assert_eq!(downloads, (0, "never\n".to_owned()));
    // A write to a place of the host fails, or stays in the private home folder.
    for folder in folders {
        let write = format!(
            "mkdir -p {folder}/bin; echo x > {folder}/bin/new; echo x > {folder}/of-the-host; true"
        );
        session.run(&write);
    }
    for file in shown {
        assert!(session.can(&format!("grep -q content {file}")), "{file}");
        assert!(!session.can(&format!("echo x >> {file}")), "{file}");
    }
    drop(session);

    assert_eq!(host(), before);
    let mut next = fx.session(&project);
    for name in names {
        let read = format!("cat \"${name}/bin/{name}\"");
        assert_eq!(next.run(&read), (0, format!("{name}\n")), "{name}");
    }
}

/// VERIFIES shipped-files:starting-set-of-tools
#[test]
fn login_of_a_tool_that_comes_later_stays_hidden() {
    // The other tools of this kind keep no login in a file of the home folder.
    for name in ["nix", "uv", "cargo"] {
        later_login_stays_hidden(name, |_| format!("tools = [\"{name}\"]\n"));
    }

    // A line of the user opens such a file.
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    fx.write(UV_SETTINGS, "opened\n");
    fx.config(&format!(
        "tools = [\"uv\"]\n[jail]\nshow = [\"{UV_SETTINGS}\"]\n"
    ));
    let read = format!("cat {UV_SETTINGS}");
    assert_eq!(fx.jail(&project, &read).go().exits(0).stdout, "opened\n");
}

/// The settings of uv, where the address of an index can hold a password.
const UV_SETTINGS: &str = "~/.config/uv/uv.toml";

/// VERIFIES shipped-files:starting-set-of-tools
#[test]
fn login_of_a_large_files_tool_that_comes_later_stays_hidden() {
    // git-annex keeps no login in a file of the home folder.
    later_login_stays_hidden("rclone", |fx| {
        format!(
            "[projects.\"~/Projects/foo\"]\n\
             large_files = {{ tool = \"rclone\", storage = \"nextcloud\" }}\n{}",
            Storage::new(fx, "nextcloud").table
        )
    });
}

/// Requires that a session of the tool finds no login that the host creates later.
#[track_caller]
fn later_login_stays_hidden(name: &str, config: impl Fn(&Fixture) -> String) {
    // The logins of uv, cargo, and rclone, and the tokens that the user keeps in a
    // file beside the settings of Nix.
    let logins = [
        "~/.local/share/uv/credentials/credentials.toml",
        "~/.cargo/credentials.toml",
        RCLONE,
        "~/.config/nix/tokens.conf",
        UV_SETTINGS,
    ];
    // The logins can exist before the session.
    for exists in [true, false] {
        let fx = Fixture::new();
        let project = fx.repository("~/Projects/foo");
        if exists {
            for login in logins {
                fx.write(login, &format!("{}\n", fx.secret("login")));
            }
        }
        fx.config(&config(&fx));
        let mut session = fx.session(&project);
        assert!(session.can("true"), "{name}");
        for login in logins {
            fx.replace(login, &format!("{}\n", fx.secret("login")));
        }
        fx.follow(&project, &mut session);
        let check = stops_in_a_folder_of_the_host();
        let search = format!("{check}; grep -rls 'plante[d]-' ~ /tmp /run || true");
        assert_eq!(session.run(&search), (0, String::new()), "{name}, {exists}");
    }
}

/// VERIFIES shipped-files:direnv-trust-stays-in-the-jail
#[test]
fn direnv_trust_stays_in_the_jail() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    fx.write("~/Projects/bar/.envrc", "export WHO=neighbor\n");
    // A line of the configuration shows this folder outside the projects.
    fx.write("~/shown/.envrc", "export WHO=shown\n");
    let settings = "~/.config/direnv";
    fx.write(format!("{settings}/direnvrc"), "export RC=loaded\n");
    fx.write(format!("{settings}/lib/one.sh"), "export LIB=loaded\n");
    let secret = format!("{}\n", fx.secret("private"));
    fx.write(format!("{settings}/private"), &secret);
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
    fx.config("tools = [\"direnv\"]\n[jail]\nshow = [\"~/shown/\"]\n");
    fx.setup();
    let trust = || {
        let mut state = fx.home_state();
        let folders = ["~/.local/share/direnv", "~/.config/direnv"].map(|folder| fx.path(folder));
        state.retain(|path, _| folders.iter().any(|folder| path.starts_with(folder)));
        state
    };
    let before = trust();
    assert!(!before.is_empty());

    let script = "echo 'export WHO=agent' > .envrc; direnv exec . sh -c 'echo $WHO'
                  direnv exec ../bar sh -c 'echo $WHO'
                  direnv exec ~/shown sh -c 'echo $WHO'";
    let session = fx.jail(&project, script).go().exits(0);
    assert_eq!(session.stdout, "agent\nneighbor\nshown\n");

    // Only these two kinds of files of the user load, and the variables of the
    // caller keep their values.
    let names = [
        "user", "file", "f", "dir", "lib", "layout", "config", "name",
    ];
    let script = "direnv exec . env; cat ~/.config/direnv/private || true";
    let start = names.iter().fold(fx.jail(&project, script), |start, name| {
        start.env(name, "of the caller")
    });
    let session = start.go().exits(0).says(&["RC=loaded\n", "LIB=loaded\n"]);
    for name in names {
        let line = format!("{name}=of the caller");
        let mut lines = session.stdout.lines();
        assert!(lines.any(|other| other == line), "no {name}: {session:#?}");
    }

    assert_eq!(trust(), before);
    let blocked = host().stderr_says(&["blocked", "direnv allow"]);
    assert_ne!(blocked.code, 0, "{blocked:#?}");
}

/// VERIFIES shipped-files:starting-set-of-tools
#[test]
fn layouts_of_direnv_belong_to_the_sessions() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    let other = fx.repository("~/Projects/bar");
    // The user keeps the layouts of direnv outside the projects, one for each.
    let layouts = "~/.cache/direnv/layouts";
    fx.write(
        "~/.config/direnv/direnvrc",
        &format!("direnv_layout_dir() {{ echo {layouts}/${{PWD##*/}}; }}\n"),
    );
    fx.write(format!("{layouts}/foo/program"), "of the host\n");
    for folder in [&project, &other] {
        fx.write(
            folder.join(".envrc"),
            "export LAYOUT=$(direnv_layout_dir)\nmkdir -p \"$LAYOUT\"\n",
        );
    }
    let host = || {
        let mut state = fx.home_state();
        state.retain(|path, _| path.starts_with(fx.path("~/.cache/direnv")));
        state
    };
    let before = host();
    fx.config("tools = [\"direnv\"]\n");
    fx.setup();

    let direnv = |folder: &Path, script: &str| {
        let script = format!("direnv exec . sh -c '{script}'");
        fx.jail(folder, &script).go().exits(0).stdout
    };
    let write = "echo of the session > \"$LAYOUT/program\"";
    direnv(&project, write);

    let read = "cat \"$LAYOUT/program\" || echo none";
    assert_eq!(direnv(&project, read), "of the session\n");
    assert_eq!(direnv(&other, read), "none\n");
    assert_eq!(host(), before);
}

/// Merges a pull request that the forge refuses, in a listed project and in
/// another one, through both parts of the API.
#[track_caller]
fn merges_reach_the_forge_only_on_a_listed_project(github: &Forge) {
    github.forget();
    let merge = |name: &str| {
        let path = format!("/api/v3/repos/acme/{name}/pulls/1/merge");
        let change = change("mergePullRequest", name, &[]);
        [
            send_json("PUT", github.port, &path, &json!({})),
            send_json("POST", github.port, GRAPHQL, &change),
        ]
    };
    let sent = || {
        let merges = |seen: &&Seen| {
            seen.path.ends_with("/merge") || seen.text().contains("mergePullRequest")
        };
        github.api.seen().iter().filter(merges).count()
    };
    for (reply, status) in merge("foo").into_iter().zip([405, 200]) {
        reply
            .is(status)
            .says(&["At least 1 approving review is required"]);
    }
    assert_eq!(sent(), 2);
    for reply in merge("bar") {
        reply.is(403).says(&["acme/bar", "not listed"]);
    }
    assert_eq!(sent(), 2);
}

/// Creates an issue with a project board: the issue exists, and the board does
/// not change.
#[track_caller]
fn board_stays_closed(fx: &Fixture, github: &Forge, clone: &Path) {
    let gateway = fx.gateway(&[github.port]);
    github.forget();
    let command = "gh issue create --title Title --body Text --project Roadmap";
    let outcome = fx.jail(clone, command).go();
    outcome.stderr_says(&BOARD);
    let sent = |name: &str| {
        let holds = |seen: &&Seen| seen.text().contains(name);
        github.api.seen().iter().filter(holds).count()
    };
    assert_eq!(sent("createIssue"), 1, "{:?}", github.api.seen());
    assert_eq!(sent("addProjectV2ItemById"), 0);
    assert!(
        !gateway.log().contains("unnamed mutation"),
        "{}",
        gateway.log()
    );
}

/// Requires that a change of two repositories passes only where both are listed.
#[track_caller]
fn second_repository_counts(fx: &Fixture, github: &Forge) {
    fx.config(&format!(
        "{}{}allow.push = true\n",
        github.table,
        listed("github")
    ));
    let _gateway = fx.gateway(&[github.port]);
    let ask = |body: &Value| {
        let answer = probe(github.port, "POST", GRAPHQL, body);
        answer["decision"].as_str().expect("a decision").to_owned()
    };
    for (name, field) in SECOND {
        for (first, second, decided) in [
            ("foo", "foo", "allow"),
            ("foo", "bar", "refuse"),
            ("bar", "foo", "refuse"),
        ] {
            let body = change(name, first, &[(field, id(field, second))]);
            assert_eq!(ask(&body), decided, "{name} of {first} and {second}");
        }
    }
    // This change has no way to name a duplicate, and `closeIssue` is the way.
    for second in ["I_foo", "I_bar"] {
        let state = json!({ "value": "CLOSED", "duplicateIssueId": second });
        let body = change("updateIssue", "foo", &[("stateInput", state)]);
        assert_eq!(ask(&body), "refuse", "updateIssue with {second}");
    }
}

/// Requires that no setting opens the changes with the action `never`.
#[track_caller]
fn never_opens(fx: &Fixture, github: &Forge) {
    fx.config(&format!("{}{}", github.table, opened("github", "")));
    let gateway = fx.gateway(&[github.port]);
    let never = |body: &Value| {
        let answer = probe(github.port, "POST", GRAPHQL, body);
        assert_eq!(answer["decision"], "refuse", "{body}: {answer:#}");
        assert_eq!(answer["action"], "never", "{body}: {answer:#}");
        answer["reason"].as_str().expect("a reason").to_owned()
    };

    for (name, field, value) in [
        ("createIssue", "parentIssueId", json!("I_foo")),
        (
            "addSubIssue",
            "subIssueUrl",
            json!("https://github.com/acme/foo/issues/2"),
        ),
        ("createIssue", "projectV2Ids", json!(["PVT_1"])),
        ("updateIssue", "projectV2Ids", json!(["PVT_1"])),
        (
            "createIssue",
            "agentAssignment",
            json!({ "baseRef": "main" }),
        ),
        (
            "updateIssue",
            "agentAssignment",
            json!({ "baseRef": "main" }),
        ),
        (
            "replaceActorsForAssignable",
            "agentAssignment",
            json!({ "baseRef": "main" }),
        ),
    ] {
        // A text that only quotes the field is refused too, and REST takes it.
        let quote = json!(format!("The field {field} is new"));
        for more in [(field, value), ("body", quote.clone())] {
            let mut more = vec![more];
            if name == "addSubIssue" {
                more.push(("subIssueId", id("subIssueId", "foo")));
            }
            let reason = never(&change(name, "foo", &more));
            assert!(
                reason.contains(field) && reason.contains("REST"),
                "{name}: {reason}"
            );
        }
        let path = "/api/v3/repos/acme/foo/issues";
        let answer = probe(github.port, "POST", path, &json!({ "body": quote }));
        assert_eq!(answer["decision"], "allow", "{field}: {answer:#}");
    }

    for name in BOARDS {
        let body = mutation(
            name,
            &json!({ "projectId": "PVT_1", "repositoryId": "R_foo" }),
        );
        let reason = never(&body);
        for part in BOARD {
            assert!(reason.contains(part), "{name}: {reason}");
        }
        send_json("POST", github.port, GRAPHQL, &body).is(403);
    }
    assert!(
        !gateway.log().contains("unnamed mutation"),
        "{}",
        gateway.log()
    );

    // The file does not open a move to another repository.
    let body = mutation(
        "transferIssue",
        &json!({ "issueId": "I_foo", "repositoryId": "R_foo" }),
    );
    let answer = probe(github.port, "POST", GRAPHQL, &body);
    assert_eq!(answer["decision"], "refuse", "{answer:#}");
}

/// VERIFIES services:session-gets-only-enabled-services
#[test]
#[ignore = "proves that a `gh` alias lasts, and the host settings stay out; needs the client folder for `gh`"]
fn setting_of_gh_stays_for_the_next_session() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    let github = Forge::github(&fx);
    fx.config(&github.table);
    let login = fx.secret("login");
    let own = [
        (
            "hosts.yml",
            format!("github.com:\n    oauth_token: {login}\n"),
        ),
        ("config.yml", "aliases:\n    mine: issue list\n".to_owned()),
    ];
    for (name, text) in &own {
        fx.write(format!("~/.config/gh/{name}"), text);
    }
    let run = |script: &str| fx.jail(&project, script).go().exits(0).stdout;

    // `gh` has the alias `co` from the start, so this one has another name.
    run("gh alias set look 'pr view'");
    let list = run("gh alias list");

    assert!(list.contains("look:") && list.contains("pr view"), "{list}");
    assert!(!list.contains("mine"), "a setting of the host: {list}");
    for (name, text) in &own {
        assert_eq!(&fx.read(format!("~/.config/gh/{name}")), text, "{name}");
    }
}

/// VERIFIES shipped-files:daily-work-passes-by-default
#[test]
#[ignore = "proves that issues, comments, and merges pass on a listed project; needs the API rules in the shipped forge files"]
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

        merges_reach_the_forge_only_on_a_listed_project(&github);
    }

    board_stays_closed(&fx, &github, &clone);
    second_repository_counts(&fx, &github);
    never_opens(&fx, &github);
    needs_both(&fx, &github, "github", &github_work());
    needs_both(&fx, &gitlab, "gitlab", &gitlab_work());
}

/// Sends the bytes of a JSON body.
#[track_caller]
fn send_text(port: u16, path: &str, body: &str) -> Reply {
    let kind = [("content-type", "application/json")];
    send("POST", port, path, &kind, body.to_owned())
}

/// The bodies of a GraphQL request that hold one change in each form: alone,
/// under an alias, in a fragment, as the second one, and with JSON escapes.
fn forms_of(name: &str, input: &Value) -> [String; 5] {
    let body = |query: &str| {
        let comment = json!({ "subjectId": "I_foo", "body": "Text" });
        let variables = json!({ "input": input, "comment": comment });
        json!({ "query": query, "variables": variables }).to_string()
    };
    let call = format!("{name}(input: $input) {{ clientMutationId }}");
    let head = "mutation Do($input: Input!, $comment: AddCommentInput!)";
    let first = "addComment(input: $comment) { clientMutationId }";
    let alone = body(&format!("{head} {{ {call} }}"));
    // Each letter of the name and of the value of an approval, as an escape.
    let mut escaped = alone.clone();
    for word in [name, "APPROVE"] {
        let letters = word
            .bytes()
            .map(|sign| format!("\\u{sign:04x}"))
            .collect::<Vec<_>>();
        escaped = escaped.replace(word, &letters.concat());
    }
    [
        alone,
        body(&format!("{head} {{ addComment: {call} }}")),
        body(&format!(
            "{head} {{ ...Part }} fragment Part on Mutation {{ {call} }}"
        )),
        body(&format!("{head} {{ {first} {call} }}")),
        escaped,
    ]
}

/// Tries each form of an approval and of a delete on GitHub, a text that only
/// quotes one, and a body with no clear action.
#[track_caller]
fn forms_of_a_risk(github: &Forge) {
    let review = "/api/v3/repos/acme/foo/pulls/1/reviews";
    let comments = "/api/v3/repos/acme/foo/issues/1/comments";
    let approves = "services.github.allow.approve";
    github.forget();
    let refused = |path: &str, body: &str, word: &str| {
        send_text(github.port, path, body).is(403).says(&[word]);
        let changed = |seen: &Seen| {
            let question = seen.path == "/graphql" && !seen.text().contains("mutation");
            seen.method != "GET" && !question
        };
        let seen = github.api.seen();
        assert!(!seen.iter().any(changed), "{body}: {seen:?}");
    };

    for body in [r#"{"event":"APPROVE"}"#, r#"{"event":"\u0041PPROV\u0045"}"#] {
        refused(review, body, approves);
    }
    let input = json!({ "pullRequestId": "PR_foo", "event": "APPROVE" });
    for body in forms_of("addPullRequestReview", &input) {
        refused(GRAPHQL, &body, approves);
    }
    let id = json!({ "id": "PR_foo" });
    for query in [
        "mutation($id: ID!) { addPullRequestReview(input: {pullRequestId: $id, event: APPROVE}) { clientMutationId } }",
        "mutation($id: ID!, $event: PullRequestReviewEvent = APPROVE) { addPullRequestReview(input: {pullRequestId: $id, event: $event}) { clientMutationId } }",
    ] {
        let body = json!({ "query": query, "variables": id }).to_string();
        refused(GRAPHQL, &body, approves);
    }
    let input = json!({ "workflowRunId": "WFR_1", "environmentIds": ["EN_1"] });
    for body in forms_of("approveDeployments", &input) {
        refused(GRAPHQL, &body, "approve");
    }

    let deletes = "services.github.allow.delete";
    for body in forms_of("deleteIssue", &json!({ "issueId": "I_foo" })) {
        refused(GRAPHQL, &body, deletes);
    }

    // No clear action.
    for (path, body) in [
        (review, r#"{"event":"#),
        (GRAPHQL, r#"{"query":"#),
        (GRAPHQL, r#"{"query":"mutation { addComment("}"#),
        (GRAPHQL, r#"{"variables":{}}"#),
    ] {
        refused(path, body, "agents-bunker");
    }
    assert_eq!(github.web.lines(), [""; 0]);

    // A text that only quotes the word of an approval or of a delete.
    let comment = |text: &str| change("addComment", "foo", &[("body", json!(text))]);
    let quoted = json!({ "event": "COMMENT", "body": "Say APPROVE" });
    refused(GRAPHQL, &comment("APPROVE").to_string(), approves);
    refused(review, &quoted.to_string(), approves);
    send_json("POST", github.port, comments, &json!({ "body": "APPROVE" })).is(201);
    send_json("POST", github.port, GRAPHQL, &comment("deleteIssue")).is(200);
    let seen = github.api.seen();
    let holds = |text: &str| seen.iter().any(|seen| seen.text().contains(text));
    assert!(holds("APPROVE") && holds("deleteIssue"), "{seen:?}");
}

/// VERIFIES shipped-files:risky-actions-are-refused-by-default
#[test]
#[ignore = "proves that approvals and other risky actions are refused; needs the API rules in the shipped forge files"]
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

    forms_of_a_risk(&github);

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
#[ignore = "proves that no API request avoids the push permission; needs the API rules in the shipped forge files"]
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
            if name == "github" {
                let more = ("agentAssignment", json!({ "baseRef": "main" }));
                let body = change("createIssue", "foo", &[more]);
                send_json("POST", forge.port, GRAPHQL, &body)
                    .is(403)
                    .says(&["agentAssignment"]);
            }
            assert_eq!(forge.pushes(), 0);
        }

        fx.config(&format!("{table}allow.push = true\n"));
        let _gateway = fx.gateway(&[forge.port]);
        decides(forge.port, &pushes(name), "allow");
    }
}

/// The commands of a text for GitLab, and the action of each one.
const COMMANDS: [(&str, &str); 9] = [
    ("/approve", "approve"),
    ("/submit_review requested_changes", "approve"),
    ("/tag v1.0.0", "tags"),
    ("/run_pipeline", "workflows"),
    ("/rebase", "push"),
    ("/create_merge_request fix", "push"),
    ("/merge", "merge"),
    ("/move acme/bar", "never"),
    ("/clone acme/bar", "never"),
];

/// Requires that each command counts as its action, in each text of GitLab.
#[track_caller]
fn commands_have_their_actions(fx: &Fixture, gitlab: &Forge) {
    let texts = [
        ("POST", "issues", "description"),
        ("PUT", "issues/1", "description"),
        ("POST", "merge_requests", "description"),
        ("PUT", "merge_requests/1", "description"),
        ("POST", "issues/1/notes", "body"),
        ("PUT", "issues/1/notes/2", "body"),
        ("POST", "merge_requests/1/notes", "body"),
        ("PUT", "merge_requests/1/notes/2", "body"),
        ("POST", "issues/1/discussions", "body"),
        ("POST", "merge_requests/1/discussions", "body"),
        ("POST", "merge_requests/1/discussions/3/notes", "body"),
        ("POST", "merge_requests/1/draft_notes", "note"),
        ("PUT", "merge_requests/1/draft_notes/2", "note"),
        ("POST", "repository/commits/main/comments", "note"),
    ];
    // Everything is open except the one action.
    for off in ["approve", "tags", "workflows", "push", "merge", "never"] {
        fx.config(&format!("{}{}", gitlab.table, opened("gitlab", off)));
        let _gateway = fx.gateway(&[gitlab.port]);
        for (method, place, field) in texts {
            let path = format!("/api/v4/projects/acme%2Ffoo/{place}");
            for (command, action) in COMMANDS {
                let body = json!({ field: format!("Text\n{command}") });
                let answer = probe(gitlab.port, method, &path, &body);
                let refused = action == off || action == "never";
                let decided = if refused { "refuse" } else { "allow" };
                assert_eq!(
                    answer["decision"], decided,
                    "{method} {place} {command} with {off} off: {answer:#}"
                );
                assert!(
                    !refused || answer["action"] == action,
                    "{method} {place} {command}: {answer:#}"
                );
            }
            let body = json!({ field: "Text\n/merged /approve" });
            let answer = probe(gitlab.port, method, &path, &body);
            assert_eq!(answer["decision"], "allow", "{method} {place}: {answer:#}");
        }
        // REST does the work of these changes.
        for name in [
            "createNote",
            "updateNote",
            "createDiscussion",
            "createDiffNote",
            "createImageDiffNote",
            "createLatestDiffNote",
            "updateImageDiffNote",
            "workItemCreate",
            "workItemUpdate",
            "createIssue",
            "updateIssue",
            "mergeRequestCreate",
            "mergeRequestUpdate",
        ] {
            let input = json!({ "projectPath": "acme/foo", "body": "Text" });
            let answer = probe(gitlab.port, "POST", GRAPHQL, &mutation(name, &input));
            assert_eq!(answer["decision"], "refuse", "{name}: {answer:#}");
        }
    }
}

/// VERIFIES shipped-files:gitlab-commands-count-as-actions
#[test]
#[ignore = "proves that a command in a GitLab comment needs its permission; needs the comment rules in the shipped GitLab file"]
fn gitlab_commands_count_as_actions() {
    let fx = Fixture::new();
    let gitlab = Forge::gitlab(&fx);
    fx.config(&format!("{}{}", gitlab.table, listed("gitlab")));
    let notes = "/api/v4/projects/acme%2Ffoo/issues/1/notes";
    let json = "application/json";
    let form = "application/x-www-form-urlencoded";
    {
        let _gateway = fx.gateway(&[gitlab.port]);
        let comment = |path: &str, kind: &str, body: &str| {
            let headers = [("content-type", kind)];
            send("POST", gitlab.port, path, &headers, body.to_owned())
        };
        let in_query = format!("{notes}?body=%2Fapprove");
        let part =
            "--x\r\ncontent-disposition: form-data; name=\"body\"\r\n\r\n/approve\r\n--x--\r\n";
        for (path, kind, body) in [
            (notes, json, r#"{"body":"/approve"}"#),
            (notes, json, r#"{"body":"\u002fappr\u006fve"}"#),
            (&in_query, json, "{}"),
            (notes, form, "body=%2Fapprove"),
            (notes, json, r#"{"body":"Text\n/approve"}"#),
            (notes, json, r#"{"body":"Text\r/approve"}"#),
            (notes, form, "body=Text%0D%0A%2Fapprove"),
            (notes, json, r#"{"body":" \t /approve"}"#),
            (notes, json, r#"{"body":"/APPROVE"}"#),
            (notes, "multipart/form-data; boundary=x", part),
        ] {
            comment(path, kind, body).is(403);
        }
        assert_eq!(gitlab.web.lines(), [""; 0]);

        // The spaces and the escapes stand there for the comparison.
        for (kind, body) in [
            (json, r#"{ "body":  "See docs\u002fapprove" }"#),
            (json, r#"{ "body":  "docs/approve" }"#),
            (
                json,
                r#"{"body": "https://gitlab.com/acme/foo/-/tags/v1" }"#,
            ),
            (json, r#"{"body": "Do not write /approve here" }"#),
            (json, r#"{"body": "/merged yesterday" }"#),
            (form, "body=docs%2fapprove+it"),
        ] {
            gitlab.forget();
            comment(notes, kind, body).is(201);
            let seen = gitlab.web.seen();
            assert_eq!(seen.last().expect("a comment").text(), body);
        }
    }
    commands_have_their_actions(&fx, &gitlab);
}

/// VERIFIES shipped-files:gh-works-inside-a-clone
#[test]
#[ignore = "proves that `gh` picks the repository of the clone; needs the GraphQL rules in the shipped GitHub file"]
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
#[ignore = "proves that a GitHub App gets a new token at each start; needs the renewal with a signing key"]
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
#[ignore = "proves that GitLab replaces its token at the start; needs `setup token` and the rotation of tokens"]
fn gitlab_token_is_rotated() {
    const TWO_WEEKS: Duration = Duration::from_hours(14 * 24);
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    let gitlab = Forge::gitlab(&fx);
    fx.config(&format!(
        "[services.gitlab]\nport = {}\nrotate = true\n",
        gitlab.port
    ));
    let before = moment_after(TWO_WEEKS);
    fx.ab(&["setup", "token", "gitlab"])
        .stdin(&format!("{}\n", gitlab.token))
        .go()
        .exits(0);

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
