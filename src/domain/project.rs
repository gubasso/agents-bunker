//! The name of a project on a service, such as `acme/foo`, and the address of
//! an `origin`, which holds it.

/// Tells whether a text can be the name of a project on a service. An address
/// and a login hold a `:`, and no name does.
/// SATISFIES config:secret-in-the-configuration-is-an-error
pub fn is_name(text: &str) -> bool {
    !text.contains(':')
}

/// Tells whether a name of the configuration covers a project. A name that ends
/// in `/*` covers each project of the owner.
/// SATISFIES services:project-names-compare-loosely
pub fn covers(listed: &str, project: &str) -> bool {
    let (listed, project) = (plain(listed), plain(project));
    listed.strip_suffix('*').map_or(listed == project, |owner| {
        owner.ends_with('/') && project.len() > owner.len() && project.starts_with(owner)
    })
}

/// Tells whether the refusal of a name holds for a project. It also holds for each longer name below it, such as `acme/foo/hooks/1`.
pub fn shuts(listed: &str, project: &str) -> bool {
    let (listed, project) = (bare(listed), bare(project));
    let rest = project.strip_prefix(&listed);
    covers(&listed, &project) || rest.is_some_and(|rest| rest.starts_with('/'))
}

/// The part of a name that a project must have, so that the most exact name has
/// the most letters.
pub fn exactness(listed: &str) -> usize {
    bare(listed).trim_end_matches('*').len()
}

/// A name with no capitals, and with no `/` and no `.git` at its end.
fn plain(name: &str) -> String {
    let name = name.to_lowercase();
    let mut name = without_end(&name);
    while name != without_end(name) {
        name = without_end(name);
    }
    name.to_owned()
}

/// A plain name with no `.git` at the end of each part. A server can read
/// `acme/foo.git/hooks` as `acme/foo/hooks`.
fn bare(name: &str) -> String {
    let name = name.to_lowercase();
    let parts = name.split('/').map(|part| part.trim_end_matches(".git"));
    let parts: Vec<_> = parts.filter(|part| !part.is_empty()).collect();
    parts.join("/")
}

/// The path of the address of an `origin`, without `.git`, or nothing where the
/// address names no server.
///
/// The address can hold a login. So a path that can be a part of one gives
/// nothing, and no other text of the address leaves this module.
/// SATISFIES program:output-holds-no-secret
pub fn path_of(origin: &str) -> Option<&str> {
    let path = match origin.split_once("://") {
        Some(("file", _)) => return None,
        Some((_, rest)) => rest.split_once('/')?.1,
        // The short form of SSH, `<user>@<host>:<path>`.
        None => {
            let (host, path) = origin.split_once(':')?;
            if host.contains('/') || path.starts_with(':') {
                return None;
            }
            path
        }
    };
    if path.contains('@') {
        return None;
    }
    let path = without_end(path.split(['?', '#']).next()?);
    (!path.is_empty()).then_some(path)
}

/// The path of a repository in an address, without a slash at its ends and
/// without `.git`.
pub fn without_end(path: &str) -> &str {
    let path = path.trim_matches('/');
    path.strip_suffix(".git").unwrap_or(path)
}

/// The start of an address of a service that stands in front of the name of a
/// project. `{url}` and `{host}` come from the address of the service.
#[expect(
    clippy::literal_string_with_formatting_args,
    reason = "a placeholder of a service file is no format"
)]
pub fn address_start(form: &str, url: &str) -> String {
    form.replace("{url}", url.trim_end_matches('/'))
        .replace("{host}", host_of(url))
}

/// The name of the host of an address, without the user and the port.
fn host_of(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let host = rest.split('/').next().unwrap_or_default();
    let host = host.rsplit('@').next().unwrap_or_default();
    let port = host.rfind(':').filter(|_| !host.ends_with(']'));
    port.map_or(host, |port| &host[..port])
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn an_address_or_a_login_is_no_name() {
        for (text, expected) in [
            ("acme/foo", true),
            ("acme/*", true),
            ("@scope/package", true),
            ("https://ada:abc@h.example/x", false),
            ("ada:abc@h.example/x", false),
            ("git@h.example:acme/foo", false),
        ] {
            assert_eq!(is_name(text), expected, "{text}");
        }
    }

    #[test]
    fn a_name_covers_its_project() {
        for (listed, project, expected) in [
            ("acme/foo", "acme/foo", true),
            ("acme/foo", "Acme/Foo.git", true),
            ("Acme/Foo.git", "acme/foo", true),
            ("acme/foo", "acme/foo/", true),
            ("acme/foo", "acme/foo.git/", true),
            ("acme/foo/", "acme/foo", true),
            ("acme/foo", "acme/foo/.git", true),
            ("acme/foo", "acme/foo.git.git", true),
            ("acme/foo", "acme/foo/.git/.git/", true),
            ("acme/foo", "acme/foo/hooks", false),
            ("acme/foo/hooks", "acme/foo.git/hooks", false),
            ("acme/foo", "acme/foobar", false),
            ("acme/*", "acme/foo", true),
            ("ACME/*", "acme/group/foo", true),
            ("acme/*", "acme", false),
            ("acme/*", "acme/", false),
            ("acme/*", "acmes/foo", false),
            ("acme*", "acme/foo", false),
            ("*", "acme/foo", false),
        ] {
            assert_eq!(covers(listed, project), expected, "{listed} {project}");
        }
        for (listed, project, expected) in [
            ("acme/foo", "Acme/Foo/hooks/1", true),
            ("acme/foo.git", "acme/foo/hooks", true),
            ("acme/foo", "acme/foo.git/hooks", true),
            ("acme/foo", "acme/foo/.git/hooks", true),
            ("acme/foo", "acme/foo/", true),
            ("acme/foo.git/a", "acme/foo/a", true),
            ("acme/foo/*", "acme/foo.git/a", true),
            ("acme/foo/*", "acme/foo.git", false),
            ("acme/foo", "acme/foobar", false),
            ("acme/foo", "acme/foo.github/a", false),
            ("acme/*", "acme/foo", true),
        ] {
            assert_eq!(shuts(listed, project), expected, "{listed} {project}");
        }
        assert!(exactness("acme/f") > exactness("acme/*"));
        assert!(exactness("acme/group/*") > exactness("acme/*"));
    }

    #[test]
    fn an_origin_on_a_server_has_a_path() {
        for (origin, expected) in [
            ("https://github.com/acme/foo.git", Some("acme/foo")),
            ("https://ada:abc@github.com/acme/foo", Some("acme/foo")),
            ("ssh://git@GitLab.com:22/a/b/c.git", Some("a/b/c")),
            ("git@github.com:acme/foo.git", Some("acme/foo")),
            ("https://git.example/acme/foo.git/", Some("acme/foo")),
            ("https://git.example/acme/foo?token=abc", Some("acme/foo")),
            ("https://git.example/", None),
            ("https://git.example", None),
            ("https://ada:a/bc@git.example/acme/foo", None),
            ("https://ada:a/b?c@git.example/acme/foo", None),
            ("ada:abc@git.example:acme/foo", None),
            ("/srv/foo.git", None),
            ("../a:b", None),
            ("file:///srv/foo.git", None),
            ("ext::sh -c abc", None),
            ("", None),
        ] {
            assert_eq!(path_of(origin), expected, "{origin}");
        }
    }

    #[test]
    #[expect(
        clippy::literal_string_with_formatting_args,
        reason = "a placeholder of a service file is no format"
    )]
    fn an_address_of_a_service_has_its_host() {
        for (form, url, expected) in [
            ("{url}/", "https://a.example/git/", "https://a.example/git/"),
            ("git@{host}:", "https://a.example:80/git", "git@a.example:"),
            ("{host}", "ssh://git@a.example:22", "a.example"),
            ("{host}", "http://[::1]:80", "[::1]"),
            ("{host}", "http://[::1]", "[::1]"),
            ("https://localhost/", "https://a", "https://localhost/"),
        ] {
            assert_eq!(address_start(form, url), expected, "{form} {url}");
        }
    }

    proptest! {
        #[test]
        fn the_path_of_an_origin_never_holds_a_login(
            scheme in "(https|http|ssh)://",
            before in "[a-z/?#:]{0,6}",
            after in "[a-z/?#:]{0,6}",
            path in "[a-z]{1,5}/[a-z]{1,5}(\\.git)?",
        ) {
            let origin = format!("{scheme}ada:{before}WALNUT{after}@git.example/{path}");
            let found = path_of(&origin).unwrap_or_default();
            prop_assert!(!found.contains("WALNUT"), "{}", found);
        }
    }
}
