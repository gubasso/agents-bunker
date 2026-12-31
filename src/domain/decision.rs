//! The decision of a request by the rules of its service.

use regex::Regex;

/// A rule of a service file, ready for the match.
pub struct Rule {
    pub methods: Vec<String>,
    pub path: Regex,
    /// Why the rule refuses a request, or nothing where its action is allowed.
    pub refusal: Option<String>,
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
pub const PATTERN: &str =
    "a path pattern that starts with `/`, with no `{` and no `}` except in `{project}` and `{id}`";

/// Turns a path pattern into the form that the matcher needs. Nothing means that the
/// text is no pattern.
pub fn pattern(text: &str) -> Option<Regex> {
    const PARTS: [(&str, &str); 4] = [
        ("**", ".*"),
        ("*", "[^/]+"),
        ("{project}", ".+"),
        ("{id}", "[^/]+"),
    ];
    let open = text.strip_suffix("/**");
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
    let made = Regex::new(&format!(r"{made}{end}\z")).ok();
    made.filter(|_| text.starts_with('/'))
}

/// Why the gateway refuses a request, or nothing where it passes. A refusal wins over
/// each other rule.
/// SATISFIES gateway:unmatched-request-is-refused
/// SATISFIES gateway:refusal-wins
pub fn refusal<'r>(rules: &'r [Rule], method: &str, path: &str) -> Option<&'r str> {
    // A service can send the head of a `TRACE` back, with the credential in it.
    if ["CONNECT", "TRACE"].contains(&method) {
        return Some("no service gets a `CONNECT` or a `TRACE`");
    }
    // Some servers read `delete` as `DELETE`.
    if method.contains(char::is_lowercase) {
        return Some("its method has a small letter, so write it in capitals");
    }
    let matches = |rule: &&Rule| {
        let method = |one: &String| one == "*" || one == method;
        rule.methods.iter().any(method) && rule.path.is_match(path)
    };
    let mut found = rules.iter().filter(matches).peekable();
    if found.peek().is_none() {
        return Some("no rule allows it");
    }
    found.find_map(|rule| rule.refusal.as_deref())
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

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
            ("/p/{project}-*/i", "/p/g-1/i", true),
            ("/p/{id}/i", "/p/g/n/i", false),
            ("/a.b", "/axb", false),
            ("/a", "/A", false),
            ("/a/**", "/a/\n", true),
            ("/a", "/a\n", false),
        ] {
            let made = pattern(text).expect(text);
            assert_eq!(made.is_match(path), expected, "{text} {path:?}");
        }
        for text in ["", "a", "**", "/{", "/}", "/{name}", "/{project", "/a{}"] {
            assert!(pattern(text).is_none(), "{text}");
        }
    }

    /// VERIFIES gateway:ambiguous-request-is-refused
    #[test]
    fn the_form_of_a_method_can_refuse_it() {
        let every = Rule {
            methods: vec!["*".to_owned()],
            path: pattern("/**").expect("a pattern"),
            refusal: None,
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
                path: pattern(path).expect("a pattern"),
                refusal: (!allows).then(|| "closed".to_owned()),
            };
            let made: Vec<Rule> = rules.iter().map(one).collect();
            let matching = |(wanted, text, _): &&(&str, &str, bool)| {
                ["*", method].contains(wanted) && pattern(text).expect("a pattern").is_match(&path)
            };
            let allows: Vec<bool> = rules.iter().filter(matching).map(|rule| rule.2).collect();
            let passes = !allows.is_empty() && !allows.contains(&false);
            prop_assert_eq!(refusal(&made, method, &path).is_none(), passes);
        }
    }
}
