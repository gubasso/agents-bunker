//! A fake forge: an API that a test can read back, and a real git server over
//! HTTP. The shipped service files reach it through a copy with its addresses.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};
use toml::Table;

use super::Fixture;
use super::fixture::base64_forms;
use super::http::{Answer, Seen, Server};
use super::issuer::{check_signed, moment_after};
use super::service::token_file;

/// The tokens that a forge accepts.
pub type Tokens = Arc<Mutex<Vec<String>>>;

/// Tells whether a header of the request carries the token, plain or in Basic
/// authentication.
pub fn carries(seen: &Seen, token: &str) -> bool {
    let forms = base64_forms(token);
    seen.headers.values().any(|value| {
        let value = String::from_utf8_lossy(value.as_bytes());
        value.contains(token) || forms.iter().any(|form| value.contains(form))
    })
}

/// What a forge needs to give a new token.
#[derive(Clone, Default)]
struct Renewal {
    /// The public key of the app `APP`, or nothing.
    public: Arc<Mutex<String>>,
    /// The tokens that nobody got yet.
    next: Tokens,
}

/// A forge with one server for its API and one for its git side.
pub struct Forge {
    pub api: Server,
    pub web: Server,
    pub port: u16,
    pub token: String,
    pub tokens: Tokens,
    /// The table of the service in the configuration, with no line for a
    /// permission.
    pub table: String,
    repositories: PathBuf,
    renewal: Renewal,
}

/// The number of an app and of its installation on the fake GitHub.
pub const APP: &str = "7";
pub const INSTALLATION: &str = "77";

impl Forge {
    /// A GitHub that the shipped file `github` serves.
    pub fn github(fx: &Fixture) -> Self {
        Self::start(fx, "github", github_api)
    }

    /// The same GitHub, where `first` answers each API request that it knows.
    pub fn github_with(
        fx: &Fixture,
        first: impl Fn(&Seen) -> Option<Answer> + Clone + Send + Sync + 'static,
    ) -> Self {
        Self::start(fx, "github", move |seen| {
            first(seen).unwrap_or_else(|| github_api(seen))
        })
    }

    /// A GitLab that the shipped file `gitlab` serves.
    pub fn gitlab(fx: &Fixture) -> Self {
        Self::start(fx, "gitlab", gitlab_api)
    }

    fn start(
        fx: &Fixture,
        name: &str,
        api: impl Fn(&Seen) -> Answer + Clone + Send + Sync + 'static,
    ) -> Self {
        let (token, source) = token_file(fx, name);
        let tokens: Tokens = Arc::new(Mutex::new(vec![token.clone()]));
        let port = fx.port();
        let repositories = fx.mkdir(format!("{name}-{port}"));
        let git = GitServer::new(fx, &repositories);
        let of_api = api.clone();
        let answer = move |seen: &Seen| {
            if seen.path.starts_with("/api/") {
                of_api(seen)
            } else {
                git.answer(seen)
            }
        };
        let renewal = Renewal::default();
        *renewal.next.lock().expect("the tokens") = (0..5).map(|_| fx.secret("renewed")).collect();
        let web = Server::start(guarded(&tokens, &renewal, answer));
        // GitHub has a second address for its API, and GitLab has one for both.
        let api = if name == "github" {
            Server::start(guarded(&tokens, &renewal, api))
        } else {
            web.clone()
        };
        let forge = Self {
            table: format!("[services.{name}]\nport = {port}\ntoken = {source}\n"),
            api,
            web,
            port,
            token,
            tokens,
            repositories,
            renewal,
        };
        forge.adapt(fx, name, name, |_| ());
        forge.repository(fx, "acme/foo");
        forge
    }

    /// Writes the shipped service file under a name of the user, with the
    /// addresses of this forge in place of the public ones.
    pub fn adapt(&self, fx: &Fixture, shipped: &str, name: &str, edit: impl FnOnce(&mut Table)) {
        let mut file = shipped_file(fx, &format!("services/{shipped}"));
        let hosts = match shipped {
            "github" => [
                ("https://api.github.com", &self.api.url),
                ("https://uploads.github.com", &self.api.url),
                ("https://github.com", &self.web.url),
            ]
            .to_vec(),
            _ => vec![("https://gitlab.com", &self.web.url)],
        };
        pin_addresses(&mut file, shipped);
        for address in addresses(&mut file) {
            if let Some((start, url)) = hosts.iter().find(|(start, _)| address.starts_with(start)) {
                *address = address.replacen(start, url, 1);
            }
        }
        edit(&mut file);
        let text = toml::to_string(&file).expect("a service file");
        fx.write(
            format!("~/.config/agents-bunker/services/{name}.toml"),
            &text,
        );
    }

    /// Makes a repository on the forge with one commit on `main`.
    pub fn repository(&self, fx: &Fixture, name: &str) -> PathBuf {
        let source = fx.repository(&format!("{}/sources/{name}", self.repositories.display()));
        let target = self.repositories.join(format!("{name}.git"));
        let paths = [source.to_str().unwrap(), target.to_str().unwrap()];
        fx.git(
            &fx.root,
            &["clone", "--quiet", "--bare", paths[0], paths[1]],
        );
        target
    }

    /// Clones a repository to `path` with no use of the gateway, as if the user
    /// did it on the host with the address `origin`.
    pub fn clone(&self, fx: &Fixture, name: &str, origin: &str, path: &str) -> PathBuf {
        let source = self.repositories.join(format!("{name}.git"));
        let folder = fx.path(path);
        fx.git(
            &fx.root,
            &[
                "clone",
                "--quiet",
                source.to_str().unwrap(),
                folder.to_str().unwrap(),
            ],
        );
        fx.git(&folder, &["remote", "set-url", "origin", origin]);
        folder
    }

    /// Accepts the requests that the app signs with the private key.
    pub fn trust_app(&self, public: String) {
        *self.renewal.public.lock().expect("the key") = public;
    }

    /// The commit of a branch on the forge, or nothing.
    pub fn branch(&self, fx: &Fixture, name: &str, branch: &str) -> String {
        let folder = self.repositories.join(format!("{name}.git"));
        fx.git(
            folder,
            &[
                "for-each-ref",
                "--format=%(objectname)",
                &format!("refs/heads/{branch}"),
            ],
        )
    }

    /// The requests that asked the git server to take data.
    pub fn pushes(&self) -> usize {
        self.web
            .seen()
            .iter()
            .filter(|seen| format!("{}?{}", seen.path, seen.query).contains("receive-pack"))
            .count()
    }

    pub fn forget(&self) {
        self.api.forget();
        self.web.forget();
    }
}

/// A shipped file of the catalog, as the program prints it.
#[track_caller]
pub fn shipped_file(fx: &Fixture, entry: &str) -> Table {
    let text = fx
        .ab(&["catalog", "view", entry, "--shipped"])
        .go()
        .exits(0)
        .stdout;
    let file: Table = text
        .parse()
        .unwrap_or_else(|why| panic!("{entry} is no TOML: {why}"));
    assert_eq!(
        file["version"].as_integer(),
        Some(1),
        "{entry} has no version"
    );
    file
}

/// Puts the public address in place of `{url}` and `{host}`, so that a clone
/// keeps the address that it has outside a test.
fn pin_addresses(file: &mut Table, name: &str) {
    let host = format!("{name}.com");
    let starts = file.get_mut("git").and_then(|git| git.get_mut("addresses"));
    for start in starts
        .and_then(toml::Value::as_array_mut)
        .into_iter()
        .flatten()
    {
        let text = start.as_str().expect("an address");
        let text = text
            .replace("{url}", &format!("https://{host}"))
            .replace("{host}", &host);
        *start = text.into();
    }
}

/// Each address to which the gateway sends a request.
fn addresses(file: &mut Table) -> Vec<&mut String> {
    let mut found = Vec::new();
    for (key, value) in file {
        match (key.as_str(), value) {
            ("url", toml::Value::String(url)) => found.push(url),
            ("upstreams", toml::Value::Array(parts)) => {
                found.extend(
                    parts
                        .iter_mut()
                        .filter_map(|part| text_of(part.get_mut("url")?)),
                );
            }
            ("credential", value) => {
                found.extend(
                    value
                        .get_mut("renew")
                        .and_then(|renew| renew.get_mut("url"))
                        .and_then(text_of),
                );
            }
            _ => {}
        }
    }
    found
}

const fn text_of(value: &mut toml::Value) -> Option<&mut String> {
    if let toml::Value::String(text) = value {
        Some(text)
    } else {
        None
    }
}

/// Refuses each request with no token that the forge accepts, and gives a new
/// token by the ways of both forges.
fn guarded(
    tokens: &Tokens,
    renewal: &Renewal,
    answer: impl Fn(&Seen) -> Answer + Send + Sync + 'static,
) -> impl Fn(&Seen) -> Answer + Send + Sync + 'static {
    let (tokens, renewal) = (Arc::clone(tokens), renewal.clone());
    move |seen| {
        let mut known = tokens.lock().expect("the tokens");
        let current = known.iter().position(|token| carries(seen, token));
        let refused = |why: &str| {
            Answer::json(401, &json!({ "message": why }))
                .with("www-authenticate", "Basic realm=\"forge\"")
        };
        let next = || renewal.next.lock().expect("the tokens").pop();
        if seen.line() == format!("POST /app/installations/{INSTALLATION}/access_tokens") {
            let public = renewal.public.lock().expect("the key").clone();
            return match check_signed(seen, &public, APP) {
                Ok(()) => {
                    let token = next().expect("a token is left");
                    known.push(token.clone());
                    let end = moment_after(Duration::from_hours(1));
                    Answer::json(201, &json!({ "token": token, "expires_at": end }))
                }
                Err(why) => refused(&why),
            };
        }
        let Some(current) = current else {
            return refused("Bad credentials");
        };
        if seen.line() == "POST /api/v4/personal_access_tokens/self/rotate" {
            // GitLab revokes the old token at once. The date is in the body or in
            // the query.
            let body: Value = serde_json::from_slice(&seen.body).unwrap_or_default();
            let of_query =
                |text: &str| Some(text.split_once("expires_at=")?.1.get(..10)?.to_owned());
            let end = body["expires_at"]
                .as_str()
                .map(str::to_owned)
                .or_else(|| of_query(&seen.query))
                .or_else(|| of_query(&seen.text()))
                .unwrap_or_else(|| moment_after(WEEK)[..10].to_owned());
            known[current] = next().expect("a token is left");
            return Answer::json(200, &json!({ "token": known[current], "expires_at": end }));
        }
        drop(known);
        answer(seen)
    }
}

/// The lifetime that GitLab gives to a rotated token with no date.
const WEEK: Duration = Duration::from_hours(7 * 24);

/// `git http-backend`, the server of git for HTTP.
struct GitServer {
    folder: PathBuf,
    path: String,
}

impl GitServer {
    fn new(fx: &Fixture, folder: &Path) -> Self {
        let path = fx.start(&["sh", "-c", "printf %s \"$PATH\""]).go().stdout;
        Self {
            folder: folder.to_owned(),
            path,
        }
    }

    fn answer(&self, seen: &Seen) -> Answer {
        // A forge takes each spelling of a name, with and without the end `.git`.
        let path = seen.path.to_lowercase();
        let Some(place) = ["/info/refs", "/git-upload-pack", "/git-receive-pack"]
            .iter()
            .find_map(|end| path.find(end))
        else {
            return Answer::text(404, "no such page");
        };
        let (name, end) = path.split_at(place);
        let mut child = Command::new("git")
            .arg("http-backend")
            .env_clear()
            .env("PATH", &self.path)
            .env("GIT_PROJECT_ROOT", &self.folder)
            .env("GIT_HTTP_EXPORT_ALL", "1")
            .env("REMOTE_USER", "ada")
            .env("REQUEST_METHOD", &seen.method)
            .env(
                "PATH_INFO",
                format!("{}.git{end}", name.trim_end_matches(".git")),
            )
            .env("QUERY_STRING", &seen.query)
            .env("CONTENT_TYPE", seen.header("content-type"))
            .env("CONTENT_LENGTH", seen.body.len().to_string())
            .env("HTTP_CONTENT_ENCODING", seen.header("content-encoding"))
            .env("GIT_PROTOCOL", seen.header("git-protocol"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("git starts");
        child
            .stdin
            .take()
            .expect("a pipe")
            .write_all(&seen.body)
            .expect("git reads the body");
        let output = child.wait_with_output().expect("git ends").stdout;
        let end = output
            .windows(4)
            .position(|part| part == b"\r\n\r\n")
            .expect("the headers of git");
        let head = String::from_utf8_lossy(&output[..end]).into_owned();
        let mut status = 200;
        let mut headers = Vec::new();
        for (name, value) in head.lines().filter_map(|line| line.split_once(": ")) {
            if name == "Status" {
                status = value[..3].parse().expect("a status");
            } else {
                headers.push((name.to_owned(), value.to_owned()));
            }
        }
        Answer::Send(status, headers, output[end + 4..].to_vec())
    }
}

/// The parts of the GitHub API that the clients of the tests use.
fn github_api(seen: &Seen) -> Answer {
    // A query names its repository in the variables.
    let body: Value = serde_json::from_slice(&seen.body).unwrap_or_default();
    let variables = &body["variables"];
    let named = variables["name"]
        .as_str()
        .or_else(|| variables["repo"].as_str());
    let page = format!("https://github.com/acme/{}", named.unwrap_or("foo"));
    let title = format!("The first change of {}", named.unwrap_or("foo"));
    let pull = json!({
        "id": "PR_1", "number": 1, "title": title, "state": "OPEN", "body": "A body",
        "url": format!("{page}/pull/1"), "isDraft": false, "mergeable": "MERGEABLE",
        "author": { "login": "ada" }, "baseRefName": "main", "headRefName": "fix",
    });
    let parts: Vec<&str> = seen.path.trim_matches('/').split('/').collect();
    match (seen.method.as_str(), parts.as_slice()) {
        ("GET", ["user"]) => Answer::json(200, &json!({ "login": "ada", "id": 7 })),
        ("GET", ["meta"]) => Answer::json(200, &json!({ "installed_version": "3.20.0" })),
        ("GET", ["repos", _, _, "issues" | "pulls" | "releases", ..]) => {
            Answer::json(200, &json!([]))
        }
        ("GET", ["repos", owner, name]) => Answer::json(
            200,
            &json!({ "full_name": format!("{owner}/{name}"), "name": name }),
        ),
        ("PUT", ["repos", _, _, "pulls", _, "merge"]) => Answer::json(
            405,
            &json!({ "message": "At least 1 approving review is required" }),
        ),
        ("POST", ["graphql"]) => github_graphql(seen, &pull),
        ("GET", _) => Answer::json(404, &json!({ "message": "Not Found" })),
        _ => Answer::json(201, &json!({ "id": 1, "number": 1, "html_url": page })),
    }
}

/// Answers by the fields that the text of the query names.
fn github_graphql(seen: &Seen, pull: &Value) -> Answer {
    let body: Value = serde_json::from_slice(&seen.body).unwrap_or_default();
    let query = body["query"].as_str().unwrap_or_default();
    let repository = json!({
        "id": "R_foo", "name": "foo", "nameWithOwner": "acme/foo", "owner": { "login": "acme" },
        "hasIssuesEnabled": true, "viewerPermission": "WRITE", "isArchived": false,
        "defaultBranchRef": { "name": "main" }, "mergeCommitAllowed": true,
        "pullRequest": pull, "issue": { "__typename": "Issue", "id": "I_1", "number": 1, "url": "https://github.com/acme/foo/issues/1" },
        "issueOrPullRequest": { "__typename": "Issue", "id": "I_1", "number": 1, "url": "https://github.com/acme/foo/issues/1" },
        "pullRequests": { "nodes": [pull], "totalCount": 1 },
        "issues": { "nodes": [], "totalCount": 0 }, "issueTemplates": [], "pullRequestTemplates": [],
    });
    if query.contains("mergePullRequest") {
        return Answer::json(
            200,
            &json!({
                "data": { "mergePullRequest": null },
                "errors": [{ "message": "At least 1 approving review is required", "path": ["mergePullRequest"] }],
            }),
        );
    }
    if query.contains("projectsV2(") {
        // The organization has the one project board.
        let board = json!({
            "id": "PVT_1", "title": "Roadmap", "number": 1, "closed": false,
            "resourcePath": "/orgs/acme/projects/1", "url": "https://github.com/orgs/acme/projects/1",
        });
        let owners = ["organization", "viewer", "repository"];
        let owner = owners.iter().find(|name| query.contains(**name));
        let owner = *owner.expect("an owner of the boards");
        let nodes = if owner == "organization" {
            vec![board]
        } else {
            Vec::new()
        };
        let boards = json!({ "nodes": nodes, "pageInfo": { "hasNextPage": false } });
        let data = json!({ "data": { owner: { "projectsV2": boards } } });
        return Answer::json(200, &data);
    }
    if query.contains("projectItems") {
        let none = json!({ "totalCount": 0, "nodes": [], "pageInfo": { "hasNextPage": false } });
        let pull = json!({ "pullRequest": { "projectItems": none } });
        return Answer::json(200, &json!({ "data": { "repository": pull } }));
    }
    // The name that belongs to an id. Only an id of a repository has it at the top.
    let text = seen.text();
    let name = if text.contains("_bar") {
        "acme/bar"
    } else {
        "acme/foo"
    };
    let node = if text.contains("\"R_") {
        json!({ "__typename": "Repository", "nameWithOwner": name })
    } else {
        json!({ "__typename": "Issue", "repository": { "nameWithOwner": name } })
    };
    let mut data = json!({
        "viewer": { "login": "ada", "id": "U_ada" },
        "repository": repository,
        "repo_000": repository,
        "node": node,
        "addProjectV2ItemById": { "item": { "id": "PVTI_1" } },
        "createIssue": { "issue": { "id": "I_1", "url": "https://github.com/acme/foo/issues/1" } },
        "createPullRequest": { "pullRequest": pull },
        "addComment": { "commentEdge": { "node": { "url": "https://github.com/acme/foo/issues/1#1" } } },
    });
    // `gh` refuses a field that it did not ask for.
    let asked: Vec<&str> = query
        .split(|sign: char| !sign.is_alphanumeric() && sign != '_')
        .collect();
    if !query.contains("node(") {
        data.as_object_mut().expect("the data").remove("node");
    }
    keep(&mut data, &asked);
    Answer::json(200, &json!({ "data": data }))
}

/// Removes each field that no query asked for.
fn keep(value: &mut Value, asked: &[&str]) {
    match value {
        Value::Object(fields) => {
            fields.retain(|name, _| asked.contains(&name.as_str()));
            fields.values_mut().for_each(|field| keep(field, asked));
        }
        Value::Array(items) => items.iter_mut().for_each(|item| keep(item, asked)),
        _ => {}
    }
}

/// The parts of the GitLab API that the clients of the tests use.
fn gitlab_api(seen: &Seen) -> Answer {
    let path = seen.path.trim_start_matches("/api/v4/");
    match (seen.method.as_str(), path) {
        ("GET", "user") => Answer::json(200, &json!({ "username": "ada", "id": 7 })),
        ("GET", "version") => Answer::json(200, &json!({ "version": "19.0.0" })),
        ("GET", path) if path.ends_with("issues") => Answer::json(
            200,
            &json!([{ "id": 1, "iid": 1, "title": "The first issue", "state": "opened",
                "web_url": "https://gitlab.com/acme/foo/-/issues/1", "created_at": "2026-01-01T00:00:00Z" }]),
        ),
        ("GET", path)
            if path.starts_with("projects/")
                && !path.trim_start_matches("projects/").contains('/') =>
        {
            Answer::json(
                200,
                &json!({ "id": 11, "path_with_namespace": "acme/foo", "web_url": "https://gitlab.com/acme/foo" }),
            )
        }
        ("GET", _) => Answer::json(200, &json!([])),
        _ => Answer::json(201, &json!({ "id": 1, "iid": 1 })),
    }
}
