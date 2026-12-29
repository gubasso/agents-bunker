//! A service file of the user for a fake server, with its token.

use serde_json::json;

use super::Fixture;
use super::http::{Answer, Server};

/// A service that the configuration can enable with `table`.
pub struct Service {
    pub port: u16,
    pub token: String,
    /// The table `services.<name>`, with no line for a permission.
    pub table: String,
}

/// Writes the service file `name`. `head` adds fields at the top, and `body`
/// adds actions, rules, and each other table.
pub fn service(fixture: &Fixture, name: &str, url: &str, head: &str, body: &str) -> Service {
    let port = fixture.port();
    fixture.catalog(
        &format!("services/{name}"),
        &format!(
            r#"description = "A service of the tests"
port = {port}
url = "{url}"
{head}

[credential]
header = "Authorization"
form = "Bearer {{token}}"

[actions.read]
default = true
listed_only = false
covers = "Each read"

[test]
method = "GET"
path = "/api/ping"
status = 200

{body}
"#
        ),
    );
    let (token, source) = token_file(fixture, name);
    Service {
        port,
        token,
        table: format!("[services.{name}]\nport = {port}\ntoken = {source}\n"),
    }
}

/// Plants a token in a file, and returns it with its source for the
/// configuration.
pub fn token_file(fixture: &Fixture, name: &str) -> (String, String) {
    let token = fixture.secret(name);
    let file = fixture.write(format!("secrets/{name}"), &format!("{token}\n"));
    (token, format!("{{ file = \"{}\" }}", file.display()))
}

/// Actions and rules with one example of each way to decide a request.
pub const DEMO: &str = r#"[actions.notes]
default = true
listed_only = true
covers = "Write a note"

[actions.push]
default = false
listed_only = true
covers = "Write a commit"

[[rules]]
action = "read"
methods = ["GET"]
path = "/api/**"
reason = "A read is open"

[[rules]]
action = "never"
methods = ["*"]
path = "/api/tokens/**"
reason = "A token belongs to the user"

[[rules]]
action = "notes"
methods = ["POST"]
path = "/api/projects/{project}/notes"
reason = "A note is daily work"

[[rules]]
action = "push"
methods = ["POST"]
path = "/api/projects/{project}/commits"
reason = "A push is the user's"

[[rules]]
action = "notes"
methods = ["POST"]
path = "/api/items/{id}/notes"
project = { lookup = { method = "GET", path = "/api/items/{id}", body = "", field = "project.name" } }
reason = "A note on an item is daily work"

[[rules]]
action = "notes"
methods = ["POST"]
path = "/api/notes"
project = { field = "target.project" }
reason = "A note with its project in the body is daily work"

[[rules]]
action = "read"
methods = ["POST"]
path = "/graphql"
graphql = { queries = true }
reason = "A query is a read"

[[rules]]
action = "notes"
methods = ["POST"]
path = "/graphql"
graphql = { mutations = ["addNote"] }
project = { id_field = "project", lookup = { method = "GET", path = "/api/items/{id}", body = "", field = "project.name" } }
reason = "A note through GraphQL is daily work"
"#;

/// Answers as the service of `DEMO`: the items 7 and 9 belong to `acme/foo`, the
/// item 8 to `other/lib`, and no other item exists.
pub fn demo_server() -> Server {
    let item = |name: &str| Answer::json(200, &json!({ "project": { "name": name } }));
    Server::start(move |seen| match seen.path.as_str() {
        "/api/items/7" | "/api/items/9" => item("acme/foo"),
        "/api/items/8" => item("other/lib"),
        path if path.starts_with("/api/items/") && seen.method == "GET" => {
            Answer::json(404, &json!({ "message": "no such item" }))
        }
        _ => Answer::json(200, &json!({ "answer": "from the service" })),
    })
}

/// Adds the service `demo` with the rules of `DEMO`.
pub fn demo(fixture: &Fixture, server: &Server) -> Service {
    service(fixture, "demo", &server.url, "", DEMO)
}

/// The lines for each value that a shipped service file asks for.
pub fn settings(file: &toml::Table, name: &str) -> String {
    let names = file
        .get("settings")
        .and_then(toml::Value::as_array)
        .into_iter()
        .flatten();
    let lines: Vec<String> = names
        .filter_map(toml::Value::as_str)
        .map(|key| format!("{key} = \"value\"\n"))
        .collect();
    if lines.is_empty() {
        String::new()
    } else {
        format!("[services.{name}.settings]\n{}", lines.concat())
    }
}
