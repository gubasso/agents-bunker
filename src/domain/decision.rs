//! The decision of a request by the rules of its service.

use regex::Regex;

use super::level::levels;
use super::project::covers;

/// A rule of a service file, ready for the match.
pub struct Rule {
    pub methods: Vec<String>,
    pub path: Pattern,
    pub reason: String,
    /// Nothing where no setting allows a request of the rule.
    pub permission: Option<Permission>,
}

/// The settings of an action in one service.
pub struct Permission {
    /// The key of the user for the action.
    pub setting: String,
    /// The key of the list of projects.
    pub list: String,
    pub listed_only: bool,
    pub default: bool,
    pub user: Option<bool>,
    /// Each listed project, with its own value and the key of that where it has one.
    pub projects: Vec<(String, Option<(bool, String)>)>,
}

impl Rule {
    /// Why the rule refuses a request for this project.
    /// SATISFIES services:writes-need-a-listed-project
    /// SATISFIES config:most-specific-level-wins
    fn refusal(&self, project: Option<&str>) -> Option<String> {
        let Some(of) = &self.permission else {
            return Some(self.reason.clone());
        };
        let is_listed = |project| of.projects.iter().any(|(name, _)| covers(name, project));
        match project {
            None if of.listed_only => return Some("its project is unknown".to_owned()),
            Some(project) if of.listed_only && !is_listed(project) => {
                return Some(format!("the project {project} is not listed ({})", of.list));
            }
            _ => (),
        }
        let tables = of.projects.iter();
        let tables = tables.filter_map(|(name, value)| {
            let (allowed, key) = value.as_ref()?;
            Some((name.as_str(), !allowed, (*allowed, key)))
        });
        let of_service = |allowed| (allowed, &of.setting);
        let found = levels(project, tables, of.user.map(of_service), None);
        let default = || of_service(of.default);
        let (is_allowed, key) = found.first().map_or_else(default, |(_, value)| *value);
        let name = project.map_or_else(String::new, |name| format!(", for the project {name}"));
        (!is_allowed).then(|| format!("{}{name} ({key})", self.reason))
    }
}

/// What one method must be.
pub const METHOD: &str = "an HTTP method in capitals";

pub fn is_method(text: &str) -> bool {
    let is_sign = |sign: u8| sign.is_ascii_uppercase() || sign == b'-';
    !text.is_empty() && text.bytes().all(is_sign)
}

/// What a list of methods must be.
pub const METHODS: &str = "a list of HTTP methods in capitals, or `[\"*\"]`";

pub fn are_methods(methods: &[String]) -> bool {
    methods == ["*"] || !methods.is_empty() && methods.iter().all(|one| is_method(one))
}

/// What a path pattern must be.
pub const PATTERN: &str = "a path pattern that starts with `/`, with no `{` and no `}` except in `{project}` and in `{id}`, where `{project}` can stand only one time";

/// The most projects that one path can name in a pattern.
const PROJECTS: usize = 64;

/// A path pattern, cut at `{project}` where it has one.
pub struct Pattern(Regex, Option<Regex>);

impl Pattern {
    /// Nothing means that the text is no pattern.
    pub fn new(text: &str) -> Option<Self> {
        let made = match text.split_once("{project}") {
            Some((before, after)) => Self(matcher(before, false)?, Some(matcher(after, true)?)),
            None => Self(matcher(text, true)?, None),
        };
        text.starts_with('/').then_some(made)
    }

    /// Each reading of a path that matches, with its project. The name of a project can
    /// hold a slash, so a path can have more than one. One above the limit ends the search.
    /// A name with a slash at its end counts there, and stands here without it.
    fn readings<'p>(&self, path: &'p str) -> Vec<Option<&'p str>> {
        let Self(before, Some(after)) = self else {
            return self.0.is_match(path).then_some(None).into_iter().collect();
        };
        let places = || (0..=path.len()).filter(|&at| path.is_char_boundary(at));
        let starts = places().filter(|&at| before.is_match(&path[..at]));
        let ends: Vec<_> = places().filter(|&at| after.is_match(&path[at..])).collect();
        let names =
            starts.flat_map(|start| ends.iter().filter_map(move |&end| path.get(start..end)));
        names
            .filter(|name| !name.is_empty())
            .map(|name| Some(name.trim_end_matches('/')))
            .take(PROJECTS + 1)
            .collect()
    }
}

/// Turns a part of a path pattern into the form that the matcher needs. Only at the end
/// of the whole pattern, `/**` also matches the path before it.
fn matcher(text: &str, is_last: bool) -> Option<Regex> {
    const PARTS: [(&str, &str); 3] = [("**", ".*"), ("*", "[^/]+"), ("{id}", "[^/]+")];
    let open = text.strip_suffix("/**").filter(|_| is_last);
    let (mut rest, end) = open.map_or((text, ""), |start| (start, "(?:/.*)?"));
    let mut made = String::from(r"(?s)\A");
    while let Some(letter) = rest.chars().next() {
        let part = PARTS.iter().find(|(part, _)| rest.starts_with(part));
        let (length, form) = match part {
            Some((part, form)) => (part.len(), (*form).to_owned()),
            None if "{}".contains(letter) => return None,
            None => (letter.len_utf8(), regex::escape(&rest[..letter.len_utf8()])),
        };
        made.push_str(&form);
        rest = &rest[length..];
    }
    Regex::new(&format!(r"{made}{end}\z")).ok()
}

/// Why the gateway refuses a request, or nothing where it passes. A refusal wins over
/// each other rule, and the reason names the shortest project that refuses.
/// SATISFIES gateway:unmatched-request-is-refused
/// SATISFIES gateway:refusal-wins
pub fn refusal(rules: &[Rule], method: &str, path: &str) -> Option<String> {
    // A service can send the head of a `TRACE` back, with the credential in it.
    if ["CONNECT", "TRACE"].contains(&method) {
        return Some("no service gets a `CONNECT` or a `TRACE`".to_owned());
    }
    // Some servers read `delete` as `DELETE`.
    if method.contains(char::is_lowercase) {
        return Some("its method has a small letter, so write it in capitals".to_owned());
    }
    let names = |rule: &&Rule| rule.methods.iter().any(|one| one == "*" || one == method);
    let found = rules.iter().filter(names);
    let found = found.map(|rule| (rule, rule.path.readings(path)));
    let found: Vec<_> = found.filter(|(_, projects)| !projects.is_empty()).collect();
    if found.is_empty() {
        return Some("no rule allows it".to_owned());
    }
    if found.iter().any(|(_, projects)| projects.len() > PROJECTS) {
        return Some(format!(
            "its path can name too many projects, more than {PROJECTS}"
        ));
    }
    let each = found.iter().flat_map(|(rule, projects)| {
        let projects = projects.iter();
        projects.map(|&project| (project.map(str::len), rule.refusal(project)))
    });
    let refused = each.filter_map(|(length, why)| Some((length, why?)));
    refused
        .min_by_key(|(length, _)| *length)
        .map(|(_, why)| why)
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::domain::request_path::CanonicalPath;

    /// A listed project, with a stand-in for the key of its value.
    fn listed(name: &str, value: Option<bool>) -> (String, Option<(bool, String)>) {
        let value = value.map(|allowed| (allowed, format!("the key of {name}")));
        (name.to_owned(), value)
    }

    /// An action that each request can take.
    fn open() -> Permission {
        Permission {
            setting: String::new(),
            list: String::new(),
            listed_only: false,
            default: true,
            user: None,
            projects: Vec::new(),
        }
    }

    /// VERIFIES gateway:unmatched-request-is-refused
    #[test]
    fn a_pattern_matches_the_whole_path() {
        for (text, path, expected) in [
            ("/api/**", "/api", true),
            ("/api/**", "/api/a/b", true),
            ("/api/**", "/apis", false),
            ("/**", "/", true),
            ("/a/*", "/a/b", true),
            ("/a/*", "/a/b/c", false),
            ("/a/*", "/a/", false),
            ("/a/**/z", "/a/b/c/z", true),
            ("/p/{project}/i", "/p/g/n/i", true),
            ("/api/**{project}", "/apiadmin", false),
            ("/api/**{project}", "/api", false),
            ("/api/**{project}", "/api/a", true),
            ("/api/**{project}", "/api/a/b", true),
            ("/api/**{project}/**", "/apiadmin/a", false),
            ("/api/**{project}/**", "/api/a", true),
            ("/api/**{id}", "/apiadmin", false),
            ("/api/**{id}", "/api/", false),
            ("/api/**{id}", "/api/a/", false),
            ("/api/**{id}", "/api/a/b", true),
            ("/p/*{project}", "/p/a", false),
            ("/p/*{project}", "/p/\u{e9}", false),
            ("/p/*{project}", "/pa/b", false),
            ("/p/*{project}", "/p//ab", false),
            ("/p/*{project}", "/p/\u{e9}a", true),
            ("/p/*{project}", "/p/ab/c", true),
            ("/api/x-{project}", "/api/x-", false),
            ("/api/x-{project}", "/api/xa", false),
            ("/api/x-{project}", "/api/a/x-b", false),
            ("/api/x-{project}", "/api/x-a/b", true),
            ("/p/{project}-*/i", "/p/g-1/i", true),
            ("/p/{id}/i", "/p/g/n/i", false),
            ("/a.b", "/axb", false),
            ("/a", "/A", false),
            ("/a/**", "/a/\n", true),
            ("/a", "/a\n", false),
        ] {
            let made = Pattern::new(text).expect(text);
            let found = !made.readings(path).is_empty();
            assert_eq!(found, expected, "{text} {path:?}");
        }
        for text in [
            "",
            "a",
            "**",
            "/{",
            "/}",
            "/{name}",
            "/{project",
            "/a{}",
            "{project}",
            "/{project}/a/{project}",
        ] {
            assert!(Pattern::new(text).is_none(), "{text}");
        }
    }

    /// VERIFIES services:writes-need-a-listed-project
    #[test]
    fn a_path_can_name_more_than_one_project() {
        for (text, path, expected) in [
            ("/p/{project}/a", "/p/g/n/a", &["g/n"][..]),
            ("/p/{project}/a", "/p//a", &[]),
            ("/p/{project}/a/**", "/p/g/a/b", &["g"]),
            (
                "/p/{project}/a/**",
                "/p/g/a/b/a/c/a",
                &["g", "g/a/b", "g/a/b/a/c"],
            ),
            ("/p/{project}/**", "/p/g/n", &["g", "g/n"]),
            ("/**/{project}/a", "/x/g/n/a", &["g/n", "n"]),
            ("/p/{project}-*/a", "/p/g/n-1-2/a", &["g/n", "g/n-1"]),
            ("/p/{project}", "/p/\u{e9}", &["\u{e9}"]),
        ] {
            let made = Pattern::new(text).expect(text);
            let expected: Vec<_> = expected.iter().copied().map(Some).collect();
            assert_eq!(made.readings(path), expected, "{text} {path}");
        }
    }

    /// VERIFIES services:project-names-compare-loosely
    /// VERIFIES config:most-specific-level-wins
    #[test]
    fn a_refusal_holds_for_each_path_below_the_project() {
        const OWNER: (&str, Option<bool>) = ("acme/*", Some(true));
        const SHUT: (&str, Option<bool>) = ("acme/foo", Some(false));
        let below = "acme/foo/hooks/1";
        for (tables, path, passes) in [
            (&[OWNER, SHUT][..], below, false),
            (&[OWNER, SHUT], "acme/foo/.git", false),
            (&[OWNER, SHUT], "acme/foo.git/hooks/1", false),
            (&[OWNER, SHUT], "acme/foo.git/info/refs", false),
            (&[OWNER, SHUT], "Acme/Foo/hooks/1", false),
            (&[OWNER, SHUT], "acme%2Ffoo", false),
            (&[OWNER, SHUT], "acme/fo%6F", false),
            (&[OWNER, SHUT], "acme%2Ffoo%2Ehooks", true),
            (&[OWNER, ("Acme/Foo.git", Some(false))], below, false),
            (
                &[OWNER, ("Acme/Foo.git", Some(false))],
                "acme/foo.git/a",
                false,
            ),
            (
                &[OWNER, ("acme/foo/*", Some(false))],
                "acme/foo.git/hooks/1",
                false,
            ),
            (
                &[OWNER, (below, Some(false))],
                "acme/foo.git/hooks/1",
                false,
            ),
            // The refusal is the more exact name.
            (
                &[("acme/foo.git/*", Some(true)), ("acme/foo/ba", Some(false))],
                "acme/foo.git/ba",
                false,
            ),
            // A name of its own opens only this name.
            (
                &[OWNER, SHUT, (below, Some(true))],
                "acme/foo.git/hooks/1",
                false,
            ),
            (&[OWNER, SHUT], "acme/foobar", true),
            (&[OWNER, SHUT, (below, Some(true))], below, true),
            (
                &[OWNER, SHUT, (below, Some(true))],
                "acme/foo/hooks/2",
                false,
            ),
            (&[OWNER, SHUT, ("acme/foo/*", Some(true))], below, true),
            (&[OWNER, SHUT, ("acme/foo/*", None)], below, false),
            (&[("acme/foo", Some(true))], "acme/foo", true),
            (&[("acme/foo", Some(true))], below, false),
        ] {
            let mut it = open();
            it.listed_only = true;
            // The value of the whole service allows each project.
            it.user = Some(true);
            it.projects = tables
                .iter()
                .map(|(name, allowed)| listed(name, *allowed))
                .collect();
            let rule = Rule {
                methods: vec!["*".to_owned()],
                path: Pattern::new("/repos/{project}").expect("a pattern"),
                reason: "no".to_owned(),
                permission: Some(it),
            };
            let path = CanonicalPath::new(&format!("/repos/{path}")).expect("a path");
            let path = path.matched;
            let why = refusal(&[rule], "DELETE", &path);
            assert_eq!(why.is_none(), passes, "{tables:?} {path} {why:?}");
        }
    }

    /// VERIFIES services:project-names-compare-loosely
    /// VERIFIES gateway:unclear-request-is-refused
    #[test]
    fn the_shortest_refused_project_is_the_reason() {
        let rule = |text: &str| {
            let mut it = open();
            it.default = false;
            it.projects = [("acme/*", true), ("acme/foo", false)]
                .map(|(name, allowed)| listed(name, Some(allowed)))
                .to_vec();
            Rule {
                methods: vec!["*".to_owned()],
                path: Pattern::new(text).expect("a pattern"),
                reason: "no".to_owned(),
                permission: Some(it),
            }
        };
        for (patterns, path, expected) in [
            (&["/p/{project}"][..], "/p/acme/bar/", None),
            (
                &["/p/{project}"],
                "/p/acme/foo/",
                Some("acme/foo (the key of acme/foo)"),
            ),
            (
                &["/p/{project}"],
                "/p/acme/foo.git/",
                Some("acme/foo.git (the key of acme/foo)"),
            ),
            // The search finds `x/y/acme/foo` first.
            (&["/**/{project}/a"], "/x/y/acme/foo/a", Some("foo ()")),
            (
                &["/{project}/a", "/p/{project}/a"],
                "/p/acme/foo/a",
                Some("acme/foo (the key of acme/foo)"),
            ),
        ] {
            let rules: Vec<_> = patterns.iter().map(|text| rule(text)).collect();
            let expected = expected.map(|name| format!("no, for the project {name}"));
            assert_eq!(refusal(&rules, "PUT", path), expected, "{path}");
        }
    }

    /// VERIFIES gateway:unclear-request-is-refused
    #[test]
    fn a_path_names_at_most_64_projects() {
        for (count, expected) in [
            (64, None),
            (
                65,
                Some("its path can name too many projects, more than 64"),
            ),
            (
                2000,
                Some("its path can name too many projects, more than 64"),
            ),
        ] {
            let rule = Rule {
                methods: vec!["GET".to_owned()],
                path: Pattern::new("/p/{project}/**").expect("a pattern"),
                reason: String::new(),
                permission: Some(open()),
            };
            let path = format!("/p{}", "/a".repeat(count));
            assert_eq!(
                refusal(&[rule], "GET", &path).as_deref(),
                expected,
                "{count}"
            );
        }
    }

    /// VERIFIES services:writes-need-a-listed-project
    /// VERIFIES services:each-action-is-a-setting
    /// VERIFIES services:project-names-compare-loosely
    /// VERIFIES config:most-specific-level-wins
    #[test]
    fn each_project_of_a_path_must_allow_the_request() {
        let refused = |listed_only, user, projects: &[(&str, Option<bool>)], path: &str| {
            let projects = projects.iter().map(|&(name, own)| listed(name, own));
            let rule = Rule {
                methods: vec!["PUT".to_owned()],
                path: Pattern::new("/p/{project}/a/**").expect("a pattern"),
                reason: "a write is yours".to_owned(),
                permission: Some(Permission {
                    setting: "services.b.allow.c".to_owned(),
                    list: "services.b.projects".to_owned(),
                    listed_only,
                    default: false,
                    user,
                    projects: projects.collect(),
                }),
            };
            refusal(&[rule], "PUT", path)
        };
        let of = |name| {
            Some(format!(
                "a write is yours, for the project {name} (services.b.allow.c)"
            ))
        };
        let own = |name, table| {
            Some(format!(
                "a write is yours, for the project {name} (the key of {table})"
            ))
        };
        let unlisted = |name| {
            Some(format!(
                "the project {name} is not listed (services.b.projects)"
            ))
        };
        let some = &[("o/*", Some(true)), ("O/n.git", Some(false)), ("o/m", None)][..];
        for (listed_only, user, projects, path, expected) in [
            (true, Some(true), &[][..], "/p/o/n/a", unlisted("o/n")),
            (true, None, &[("o/n", None)], "/p/o/n/a", of("o/n")),
            (true, Some(true), &[("o/n", None)], "/p/o/n/a", None),
            (true, Some(true), &[("o/n", None)], "/p/o/n.git/a", None),
            (true, None, some, "/p/o/x/a", None),
            (true, None, some, "/p/o/m/a", None),
            (true, None, some, "/p/o/N/a", own("o/N", "O/n.git")),
            // The longer name is one of the owner too, and a name between can refuse.
            (true, None, some, "/p/o/n/a/b/a", own("o/n", "O/n.git")),
            (
                true,
                None,
                &[("o/*", Some(true)), ("o/n/a/b", Some(false))],
                "/p/o/n/a/b/a/c/a",
                own("o/n/a/b", "o/n/a/b"),
            ),
            (
                true,
                None,
                &[("o/n", Some(true))],
                "/p/o/n/a/b/a",
                unlisted("o/n/a/b"),
            ),
            (false, Some(true), &[], "/p/o/n/a/b/a", None),
            (
                false,
                Some(true),
                some,
                "/p/o/n/a/b/a",
                own("o/n", "O/n.git"),
            ),
            (false, None, &[], "/p/o/n/a", of("o/n")),
        ] {
            assert_eq!(
                refused(listed_only, user, projects, path),
                expected,
                "{path} {projects:?}"
            );
        }
    }

    /// VERIFIES gateway:ambiguous-request-is-refused
    #[test]
    fn the_form_of_a_method_can_refuse_it() {
        let every = Rule {
            methods: vec!["*".to_owned()],
            path: Pattern::new("/**").expect("a pattern"),
            reason: String::new(),
            permission: Some(open()),
        };
        for (method, passes) in [
            ("DELETE", true),
            ("M-SEARCH", true),
            ("CONNECT", false),
            ("TRACE", false),
            ("trace", false),
            ("delete", false),
            ("DELETe", false),
        ] {
            let why = refusal(std::slice::from_ref(&every), method, "/a");
            assert_eq!(why.is_none(), passes, "{method}: {why:?}");
        }
    }

    proptest! {
        /// VERIFIES gateway:refusal-wins
        /// VERIFIES gateway:unmatched-request-is-refused
        #[test]
        fn a_request_passes_only_where_each_matching_rule_allows_it(
            rules in prop::collection::vec(
                (
                    prop::sample::select(vec!["GET", "POST", "*"]),
                    prop::sample::select(vec!["/**", "/a/**", "/a/*", "/a", "/{project}/b"]),
                    any::<bool>(),
                ),
                0..6,
            ),
            method in prop::sample::select(vec!["GET", "POST", "PUT"]),
            path in "(/[ab]){1,3}",
        ) {
            let one = |(method, path, allows): &(&str, &str, bool)| Rule {
                methods: vec![(*method).to_owned()],
                path: Pattern::new(path).expect("a pattern"),
                reason: "closed".to_owned(),
                permission: allows.then(open),
            };
            let made: Vec<Rule> = rules.iter().map(one).collect();
            let matching = |(wanted, text, _): &&(&str, &str, bool)| {
                let made = Pattern::new(text).expect("a pattern");
                ["*", method].contains(wanted) && !made.readings(&path).is_empty()
            };
            let allows: Vec<bool> = rules.iter().filter(matching).map(|rule| rule.2).collect();
            let passes = !allows.is_empty() && !allows.contains(&false);
            prop_assert_eq!(refusal(&made, method, &path).is_none(), passes);
        }
    }
}
