//! The commands `service`.

use std::fmt::Write as _;

use serde::Serialize;

use crate::catalog::types::Rule;
use crate::cli::ServiceListArgs;
use crate::context::Context;
use crate::domain::key::printable;
use crate::domain::text::{Address, Remote};
use crate::error::{AppError, Exit};
use crate::output;
use crate::services::load::{Loaded, load};

#[derive(Serialize)]
struct Body<'a> {
    services: Vec<Row<'a>>,
}

#[derive(Serialize)]
struct Row<'a> {
    name: &'a str,
    template: &'a str,
    port: u16,
    /// The address, or nothing for a storage service.
    url: Option<&'a str>,
    upstreams: Vec<Part<'a>>,
    remote: Option<&'a str>,
    rules: &'a [Rule],
}

/// A part of a service with its address.
#[derive(Serialize)]
struct Part<'a> {
    path: &'a str,
    url: Option<&'a str>,
}

/// SATISFIES services:list-names-each-rule
pub fn list(context: &Context<'_>, arguments: &ServiceListArgs) -> Result<Exit, AppError> {
    let loaded = load(context)?;
    let services = rows(&loaded, arguments.name.as_deref());
    if let Some(name) = arguments.name.as_ref().filter(|_| services.is_empty()) {
        return Err(AppError::UnknownService(printable(name)));
    }
    if arguments.json {
        output::json(Body { services })?;
    } else {
        output::text(&plain(&services))?;
    }
    Ok(Exit::Done)
}

fn rows<'a>(loaded: &'a Loaded, wanted: Option<&str>) -> Vec<Row<'a>> {
    let services = loaded.config.services.iter();
    services
        .filter(|(name, _)| wanted.is_none_or(|wanted| wanted == *name))
        .filter_map(|(name, service)| {
            let template = service.template(name);
            let file = loaded.used.services.get(template)?;
            let remote = service.remote.as_ref().map(Remote::as_str);
            let url = service.url.as_ref().or(file.url.as_ref());
            let url = url.filter(|_| remote.is_none()).map(Address::as_str);
            let parts = file.upstreams.iter().map(|part| Part {
                path: &part.path,
                url: part.url.as_ref().map(Address::as_str).or(url),
            });
            Some(Row {
                name,
                template,
                port: service.port.unwrap_or(file.port).into(),
                url,
                upstreams: parts.collect(),
                remote,
                rules: &file.rules,
            })
        })
        .collect()
}

fn plain(services: &[Row<'_>]) -> String {
    if services.is_empty() {
        return "No service is enabled.\n".to_owned();
    }
    let mut text = String::new();
    for service in services {
        let remote = service.remote.map(|remote| format!("remote {remote}"));
        let address = service.url.map(str::to_owned).or(remote);
        // A write to a string never fails.
        let _ = writeln!(
            text,
            "{}  port {}  {}  services/{}",
            printable(service.name),
            service.port,
            printable(&address.unwrap_or_default()),
            printable(service.template),
        );
        for part in &service.upstreams {
            let (path, url) = (
                printable(part.path),
                printable(part.url.unwrap_or_default()),
            );
            let _ = writeln!(text, "  {path}: {url}");
        }
        for rule in service.rules {
            let request = format!("{} {}", rule.methods.join(","), rule.path);
            let source = rule.source.as_ref().map(|source| format!(" ({source})"));
            let _ = writeln!(
                text,
                "  {}: {}: {}{}",
                printable(&rule.action),
                printable(&request),
                printable(&rule.reason),
                printable(&source.unwrap_or_default()),
            );
        }
        text.push('\n');
    }
    text + "The gateway refuses each other request.\n"
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::adapters::files::fake::FakeFiles;
    use crate::adapters::git::fake::FakeGit;

    /// The plain and the JSON output for this configuration.
    fn output(config: &str) -> (String, serde_json::Value) {
        let folder = "/h/.config/agents-bunker";
        let work = "version = 1\ndescription = \"A service\"\nport = 20001\n\
            test = { method = \"GET\", path = \"/\", status = 200 }\n\
            actions.read = { default = true, listed_only = false, covers = \"A read\" }\n\
            [[upstreams]]\npath = \"/api/**\"\nurl = \"https://api.example\"\n\
            [[upstreams]]\npath = \"/more\"\n\
            [[rules]]\naction = \"read\"\nmethods = [\"GET\", \"HEAD\"]\npath = \"/**\"\n\
            reason = \"Reads\"\nsource = \"https://docs.example\"\n";
        let files = FakeFiles::default()
            .with(
                &format!("{folder}/config.toml"),
                format!("version = 1\n{config}"),
            )
            .with(&format!("{folder}/services/work.toml"), work);
        let git = FakeGit::default();
        let variable = |name: &str| (name == "HOME").then(|| "/h".into());
        let context = Context::new(&files, &git, &variable).expect("a context");
        let loaded = load(&context).expect("a valid configuration");
        let services = rows(&loaded, None);
        let text = plain(&services);
        (
            text,
            serde_json::to_value(Body { services }).expect("an object"),
        )
    }

    /// VERIFIES services:list-names-each-rule
    #[test]
    fn the_list_names_each_address_and_each_remote() {
        let (text, json) = output(
            "[services.box]\ntemplate = \"storage\"\nremote = \"cloud:a\"\n\
             [services.work]\nurl = \"https://work.example\"\n",
        );
        let expected = "box  port 48107  remote cloud:a  services/storage\n\n\
            work  port 20001  https://work.example  services/work\n  \
            /api/**: https://api.example\n  \
            /more: https://work.example\n  \
            read: GET,HEAD /**: Reads (https://docs.example)\n\n\
            The gateway refuses each other request.\n";
        assert_eq!(text, expected);

        let (storage, work) = (&json["services"][0], &json["services"][1]);
        assert_eq!(
            (&storage["url"], &storage["upstreams"], &storage["remote"]),
            (&json!(null), &json!([]), &json!("cloud:a"))
        );
        assert_eq!(
            (&work["url"], &work["remote"]),
            (&json!("https://work.example"), &json!(null))
        );
        let parts = json!([
            { "path": "/api/**", "url": "https://api.example" },
            { "path": "/more", "url": "https://work.example" },
        ]);
        assert_eq!(work["upstreams"], parts);
        assert_eq!(work["rules"][0]["source"], "https://docs.example");
    }

    /// VERIFIES services:list-names-each-rule
    #[test]
    fn a_configuration_with_no_service_says_so() {
        let (text, json) = output("");
        assert_eq!(text, "No service is enabled.\n");
        assert_eq!(json, json!({ "services": [] }));
    }
}
