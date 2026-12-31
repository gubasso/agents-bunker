//! A service of the configuration, ready for its requests.

use std::net::SocketAddrV4;
use std::path::PathBuf;

use hyper::Uri;
use hyper::header::{HeaderName, HeaderValue};

use crate::catalog::types::ServiceFile;
use crate::config::types::{SecretSource, Service};
use crate::context::Context;
use crate::domain::decision::{Rule, pattern};
use crate::domain::key::printable;
use crate::services::lists::place;

/// A service in use.
pub struct Served {
    /// The name, as a message can show it.
    pub name: String,
    pub local: SocketAddrV4,
    pub url: Uri,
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
    ) -> Option<Self> {
        let has_parts = !file.upstreams.is_empty() || !file.hosts.is_empty() || file.socket;
        let has_key = service.rotate || service.signing_key.is_some() || service.key.is_some();
        let has_more = has_parts || has_key || file.follow_redirects || service.remote.is_some();
        let url = service.url.as_ref().or(file.url.as_ref())?;
        let url: Uri = url.as_str().parse().ok()?;
        if has_more || url.scheme_str() != Some("http") {
            return None;
        }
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
            header: credential.header.as_ref()?.parse().ok()?,
            form: credential.form.clone()?,
            remove: remove.collect::<Option<_>>()?,
            secret,
            rules: rules(service, file)?,
        })
    }
}

/// The rules of the service file, with what the user allows.
fn rules(service: &Service, file: &ServiceFile) -> Option<Vec<Rule>> {
    let rules = file.rules.iter().map(|rule| {
        let is_allowed = file.actions.get(&rule.action).is_some_and(|action| {
            let allowed = service.allow.get(&rule.action);
            !action.listed_only && *allowed.unwrap_or(&action.default)
        });
        let later = "this version of the gateway does not read what its rule asks for";
        let refusal = if rule.reads_more() {
            Some(later.to_owned())
        } else {
            (!is_allowed).then(|| rule.reason.clone())
        };
        Some(Rule {
            methods: rule.methods.clone(),
            path: pattern(&rule.path)?,
            refusal,
        })
    });
    rules.collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::files::fake::FakeFiles;
    use crate::adapters::git::fake::FakeGit;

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
            ("allow.read = false", "read", "", Some("the reason")),
            ("", "shut", "", Some("the reason")),
            ("allow.shut = true", "shut", "", None),
            ("", "listed", "", Some("the reason")),
            ("allow.listed = true", "listed", "", Some("the reason")),
            ("", "never", "", Some("the reason")),
            ("", "read", "query = { a = \"b\" }", Some(LATER)),
            ("", "read", "headers = { a = \"b\" }", Some(LATER)),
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
            let made = rules(&service(config), &file("", action, more)).expect("rules");
            let found = made.iter().map(|rule| rule.refusal.as_deref());
            assert_eq!(
                found.collect::<Vec<_>>(),
                [expected],
                "{config} {action} {more}"
            );
        }
    }

    /// VERIFIES gateway:one-local-port-per-service
    #[test]
    fn a_service_that_needs_more_is_not_served() {
        let (files, git) = (FakeFiles::default(), FakeGit::default());
        let variable = |name: &str| (name == "HOME").then(|| "/h".into());
        let context = Context::new(&files, &git, &variable).expect("a context");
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
            ("url = \"https://a.example\"", "", false),
            ("url = \"ssh://git@a.example\"", "", false),
            ("", "follow_redirects = true", false),
            ("", "socket = true", false),
            ("", "hosts = { \"b.example\" = \"/b\" }", false),
            ("", part, false),
        ] {
            let head = format!("url = \"http://a.example\"\n{head}");
            let served = Served::new(&context, "a", &service(config), &file(&head, "read", ""));
            assert_eq!(served.is_some(), is_served, "{config} {head}");
        }
    }
}
