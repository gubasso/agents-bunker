//! A service of the configuration, ready for its requests.

use std::collections::BTreeMap;
use std::net::SocketAddrV4;
use std::path::PathBuf;

use hyper::Uri;
use hyper::header::{HeaderName, HeaderValue};

use super::tls::Tls;
use crate::catalog::types::ServiceFile;
use crate::config::types::{SecretSource, Service};
use crate::context::Context;
use crate::domain::decision::{Pattern, Permission, Rule};
use crate::domain::key::{Key, printable};
use crate::services::lists::place;

/// A service in use.
pub struct Served {
    /// The name, as a message can show it.
    pub name: String,
    pub local: SocketAddrV4,
    pub url: Uri,
    /// Nothing where the address is no `https` one.
    pub tls: Option<Tls>,
    /// The `Host` that the service reads.
    pub host: HeaderValue,
    pub header: HeaderName,
    pub form: String,
    /// More headers of the client that do not go out.
    pub remove: Vec<HeaderName>,
    /// The file of the token, where the user gave one.
    pub secret: Option<PathBuf>,
    pub rules: Vec<Rule>,
}

impl Served {
    /// Nothing where this version of the gateway cannot serve the service.
    pub fn new(
        context: &Context<'_>,
        name: &str,
        service: &Service,
        file: &ServiceFile,
        tls: Option<&Tls>,
    ) -> Option<Self> {
        let has_parts = !file.upstreams.is_empty() || file.hosts.is_some() || file.socket;
        let has_key = service.rotate || service.signing_key.is_some() || service.key.is_some();
        let has_more = has_parts || has_key || file.follow_redirects || service.remote.is_some();
        let url = service.url.as_ref().or(file.url.as_ref())?;
        let url: Uri = url.as_str().parse().ok()?;
        let tls = match url.scheme_str() {
            _ if has_more => return None,
            Some("http") => None,
            Some("https") => Some(tls?.clone()),
            _ => return None,
        };
        let secret = match &service.token {
            Some(SecretSource::Command(_)) => return None,
            Some(SecretSource::File(path)) => place(context, path.as_str()).ok().flatten(),
            None => None,
        };
        let named = service.client_settings.then_some(file.local_host);
        let local = named.unwrap_or_default().address();
        let credential = &file.credential;
        let remove = credential.remove.iter().map(|name| name.parse().ok());
        Some(Self {
            name: printable(name),
            local: SocketAddrV4::new(local, service.port.unwrap_or(file.port).into()),
            host: url.authority()?.as_str().parse().ok()?,
            url,
            tls,
            header: credential.header.as_ref()?.parse().ok()?,
            form: credential.form.clone()?,
            remove: remove.collect::<Option<_>>()?,
            secret,
            rules: rules(name, service, file)?,
        })
    }
}

/// The rules of the service file, with what the user allows.
fn rules(name: &str, service: &Service, file: &ServiceFile) -> Option<Vec<Rule>> {
    let rules = file.rules.iter().map(|rule| {
        let later = "this version of the gateway does not read what its rule asks for";
        let key = |parts: &[&str]| Key(parts.iter().map(|&it| it.to_owned()).collect()).to_string();
        let value = |allow: &BTreeMap<String, bool>| allow.get(&rule.action).copied();
        let action = file.actions.get(&rule.action);
        let permission = action.map(|action| Permission {
            setting: key(&["services", name, "allow", &rule.action]),
            list: key(&["services", name, "projects"]),
            listed_only: action.listed_only,
            default: action.default,
            user: value(&service.allow),
            projects: {
                let tables = service.projects.iter();
                let tables = tables.map(|(project, table)| {
                    let parts = ["services", name, "projects", project, "allow", &rule.action];
                    let value = value(&table.allow).map(|allowed| (allowed, key(&parts)));
                    (project.clone(), value)
                });
                tables.collect()
            },
        });
        let (reason, permission) = if rule.reads_more() {
            (later.to_owned(), None)
        } else {
            (rule.reason.clone(), permission)
        };
        Some(Rule {
            methods: rule.methods.clone(),
            path: Pattern::new(&rule.path)?,
            reason,
            permission,
        })
    });
    rules.collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::files::fake::FakeFiles;
    use crate::adapters::git::fake::FakeGit;
    use crate::domain::decision::refusal;

    /// A service file with these lines at its top, and with one rule for `GET /a`.
    fn file(head: &str, action: &str, more: &str) -> ServiceFile {
        let text = format!(
            "version = 1\ndescription = \"A service\"\nport = 20001\n{head}\n\
            credential = {{ header = \"X-Key\", form = \"a\" }}\n\
            test = {{ method = \"GET\", path = \"/\", status = 200 }}\n\
            actions.read = {{ default = true, listed_only = false, covers = \"Each read\" }}\n\
            actions.shut = {{ default = false, listed_only = false, covers = \"A write\" }}\n\
            actions.listed = {{ default = true, listed_only = true, covers = \"A note\" }}\n\
            [[rules]]\naction = \"{action}\"\nmethods = [\"GET\"]\npath = \"/a\"\n\
            reason = \"the reason\"\n{more}\n"
        );
        toml::from_str(&text).expect("a service file")
    }

    fn service(text: &str) -> Service {
        toml::from_str(text).expect("a service")
    }

    /// VERIFIES gateway:unmatched-request-is-refused
    /// VERIFIES gateway:refusal-wins
    #[test]
    fn a_rule_that_is_not_allowed_or_not_read_refuses() {
        const LATER: &str = "this version of the gateway does not read what its rule asks for";
        let lookup = "{ method = \"GET\", path = \"/b\", body = \"\", field = \"c\" }";
        for (config, action, more, expected) in [
            ("", "read", "", None),
            (
                "allow.read = false",
                "read",
                "",
                Some("the reason (services.\"a.b\".allow.read)"),
            ),
            (
                "",
                "shut",
                "",
                Some("the reason (services.\"a.b\".allow.shut)"),
            ),
            ("allow.shut = true", "shut", "", None),
            ("", "listed", "", Some("its project is unknown")),
            (
                "allow.listed = true",
                "listed",
                "",
                Some("its project is unknown"),
            ),
            ("", "never", "", Some("the reason")),
            ("", "read", "query = { a = \"b\" }", Some(LATER)),
            ("", "read", "body = [\"a\"]", Some(LATER)),
            ("", "read", "graphql = { queries = true }", Some(LATER)),
            ("", "read", "graphql = { mutations = [\"a\"] }", Some(LATER)),
            ("", "read", "project = { field = \"a\" }", Some(LATER)),
            ("", "read", "project = { id_field = \"a\" }", Some(LATER)),
            (
                "",
                "read",
                &format!("project = {{ lookup = {lookup} }}"),
                Some(LATER),
            ),
        ] {
            let made = rules("a.b", &service(config), &file("", action, more)).expect("rules");
            let found = refusal(&made, "GET", "/a");
            assert_eq!(found.as_deref(), expected, "{config} {action} {more}");
        }
    }

    /// VERIFIES config:most-specific-level-wins
    #[test]
    #[expect(
        clippy::literal_string_with_formatting_args,
        reason = "a placeholder of a service file is no format"
    )]
    fn a_refusal_names_the_key_that_decides() {
        let more = "[[rules]]\naction = \"read\"\nmethods = [\"GET\"]\n\
            path = \"/p/{project}\"\nreason = \"the reason\"";
        let config = "allow.read = false\nprojects.\"acme/*\".allow.read = true\n\
            projects.\"acme/foo\".allow.read = false\n\
            projects.\"acme/bar/*\".allow.read = false";
        let made = rules("work", &service(config), &file("", "read", more)).expect("rules");
        for (path, project, key) in [
            (
                "/p/Acme/Foo.git/hooks/1",
                "Acme/Foo.git/hooks/1",
                "projects.\"acme/foo\".allow.read",
            ),
            (
                "/p/acme/bar/b",
                "acme/bar/b",
                "projects.\"acme/bar/*\".allow.read",
            ),
            ("/p/other/a", "other/a", "allow.read"),
        ] {
            let expected = format!("the reason, for the project {project} (services.work.{key})");
            assert_eq!(refusal(&made, "GET", path), Some(expected));
        }
        assert_eq!(refusal(&made, "GET", "/p/acme/a"), None);
    }

    /// VERIFIES gateway:one-local-port-per-service
    #[test]
    fn a_service_that_needs_more_is_not_served() {
        let (files, git) = (FakeFiles::default(), FakeGit::default());
        let variable = |name: &str| (name == "HOME").then(|| "/h".into());
        let context = Context::new(&files, &git, &variable).expect("a context");
        let tls = Tls::new(Vec::new());
        let part = "upstreams = [{ path = \"/b/**\" }]";
        for (config, head, is_served) in [
            // It answers 503, and names the key to set.
            ("", "", true),
            ("token = { file = \"~/a\" }", "", true),
            ("token = { command = \"a\" }", "", false),
            ("rotate = true", "", false),
            ("signing_key = { file = \"~/a\" }", "", false),
            ("key = \"~/a\"", "", false),
            ("remote = \"a:\"", "", false),
            ("url = \"https://a.example\"", "", true),
            ("url = \"ssh://git@a.example\"", "", false),
            ("", "follow_redirects = true", false),
            ("", "socket = true", false),
            ("", "hosts = { \"b.example\" = \"/b\" }", false),
            ("", part, false),
        ] {
            let head = format!("url = \"http://a.example\"\n{head}");
            let file = file(&head, "read", "");
            let served = Served::new(&context, "a", &service(config), &file, tls.as_ref());
            assert_eq!(served.is_some(), is_served, "{config} {head}");
        }
    }
}
