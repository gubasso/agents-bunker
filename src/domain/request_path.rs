//! The path of a request in its one clear reading.

use percent_encoding::{AsciiSet, CONTROLS, percent_decode_str, utf8_percent_encode};

/// The signs that a path carries only as an escape.
const ESCAPED: &AsciiSet = &CONTROLS
    .add(b' ')
    .add(b'"')
    .add(b'#')
    .add(b'%')
    .add(b';')
    .add(b'<')
    .add(b'>')
    .add(b'?')
    .add(b'[')
    .add(b'\\')
    .add(b']')
    .add(b'^')
    .add(b'`')
    .add(b'{')
    .add(b'|')
    .add(b'}');

/// The most bytes of a decoded path. The search for its projects takes longer with each.
const LONGEST: usize = 4096;

/// A path after the decoding, with each `.` and `..` resolved.
/// SATISFIES gateway:paths-match-after-decoding
#[derive(Debug, PartialEq, Eq)]
pub struct CanonicalPath {
    /// What a rule reads.
    pub matched: String,
    /// What goes to the service: the match, with an escape for each sign that needs one
    /// and for each slash that came as one.
    pub sent: String,
}

impl CanonicalPath {
    /// Reads the path of a request, or tells why the gateway refuses it.
    pub fn new(raw: &str) -> Result<Self, &'static str> {
        // A service can drop the rest of a segment after a `;`.
        if raw.contains(';') {
            return Err("its path has a `;`, so write it as `%3B`");
        }
        let path = Self::read(raw).ok_or("its path has no clear reading")?;
        if path.matched.len() > LONGEST {
            return Err("its path is longer than 4096 bytes");
        }
        Ok(path)
    }

    fn read(raw: &str) -> Option<Self> {
        let mut segments: Vec<(bool, String)> = Vec::new();
        // The slash before the next segment. A run of slashes is one, and it is
        // encoded only where each slash of the run is.
        let mut open: Option<bool> = None;
        for piece in raw.strip_prefix('/')?.split('/') {
            for (index, part) in piece.replace("%2f", "%2F").split("%2F").enumerate() {
                let mut encoded = index > 0 && open.unwrap_or(true);
                let segment = decoded(part)?;
                let start = segment.split(';').next().unwrap_or_default();
                if start.len() < segment.len() && [".", ".."].contains(&start) {
                    return None;
                }
                if segment == ".."
                    && let Some((before, _)) = segments.pop()
                {
                    encoded = encoded && before;
                }
                open = if ["", ".", ".."].contains(&&*segment) {
                    Some(encoded)
                } else {
                    segments.push((encoded, segment));
                    None
                };
            }
        }
        segments.extend(open.map(|encoded| (encoded, String::new())));
        let (mut matched, mut sent) = (String::new(), String::new());
        for (encoded, segment) in segments {
            matched.extend(["/", &segment]);
            sent.push_str(if encoded { "%2F" } else { "/" });
            sent.extend(utf8_percent_encode(&segment, ESCAPED));
        }
        Some(Self { matched, sent })
    }
}

/// A part of a path, decoded one time.
fn decoded(part: &str) -> Option<String> {
    let is_whole = |rest: &str| {
        let digits = rest.as_bytes().get(..2);
        digits.is_some_and(|digits| digits.iter().all(u8::is_ascii_hexdigit))
    };
    let text = percent_decode_str(part).decode_utf8().ok()?;
    (part.split('%').skip(1).all(is_whole) && !text.contains(['\0', '\\']))
        .then(|| text.into_owned())
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    /// VERIFIES gateway:paths-match-after-decoding
    #[test]
    fn each_path_has_one_reading_or_none() {
        for (raw, matched, sent) in [
            ("/", "/", "/"),
            ("/%61pi/x/../a", "/api/a", "/api/a"),
            ("//api///a", "/api/a", "/api/a"),
            (
                "/api/x/%2e%2e/tokens/self",
                "/api/tokens/self",
                "/api/tokens/self",
            ),
            (
                "/api/x%2f..%2Ftokens/self",
                "/api/tokens/self",
                "/api/tokens/self",
            ),
            (
                "/api%2Ftokens/self",
                "/api/tokens/self",
                "/api%2Ftokens/self",
            ),
            (
                "/projects/group%2fproject/issues",
                "/projects/group/project/issues",
                "/projects/group%2Fproject/issues",
            ),
            (
                "/api/%2574okens/self",
                "/api/%74okens/self",
                "/api/%2574okens/self",
            ),
            ("/%2Fapi", "/api", "/api"),
            ("/x/..%2Fapi", "/api", "/api"),
            ("/../../a", "/a", "/a"),
            ("/a/", "/a/", "/a/"),
            ("/a/b/..", "/a/", "/a/"),
            ("/a/.", "/a/", "/a/"),
            ("/a%2F%2Fb", "/a/b", "/a%2Fb"),
            ("/a%2F/b", "/a/b", "/a/b"),
            ("/a%3Fb%23c%20d", "/a?b#c d", "/a%3Fb%23c%20d"),
            ("/a%3bb/..a%3B", "/a;b/..a;", "/a%3Bb/..a%3B"),
            (
                "/a+b&c=d,e@f:g!$'()*~",
                "/a+b&c=d,e@f:g!$'()*~",
                "/a+b&c=d,e@f:g!$'()*~",
            ),
            ("/%0a%c3%a9", "/\n\u{e9}", "/%0A%C3%A9"),
            ("/api/a%3Fb%25c%20d", "/api/a?b%c d", "/api/a%3Fb%25c%20d"),
            ("/api/a%23b", "/api/a#b", "/api/a%23b"),
            ("/api/a%0Ab%0Dc", "/api/a\nb\rc", "/api/a%0Ab%0Dc"),
        ] {
            let path = CanonicalPath::new(raw).expect(raw);
            assert_eq!((&*path.matched, &*path.sent), (matched, sent), "{raw}");
            let again = CanonicalPath::new(&path.sent).expect(raw);
            assert_eq!(again, path, "{raw}");
        }
        for raw in [
            "",
            "*",
            "a",
            "/%",
            "/%2",
            "/%zz",
            "/%%2F",
            "/%2%2F",
            "/%00",
            "/%c0%ae",
            "/%ff",
            "/a%5cb",
            "/\\..\\a",
            "/a;b",
            "/a;",
            "/x/%2e%2e;word/a",
            "/x/%2e%2e%3bword/a",
            "/x/..;/a",
            "/x/.%2e%3Bword/a",
            "/.;word/a",
            "/x%2f..;word%2Fa",
        ] {
            assert!(CanonicalPath::new(raw).is_err(), "{raw}");
        }
    }

    /// The limit is on the path that the rules see. So an escape, a second slash, and a
    /// resolved `..` do not count.
    #[test]
    fn a_path_has_at_most_4_kib() {
        for (part, count, passes) in [
            ("a", 4095, true),
            ("a", 4096, false),
            ("%61", 4095, true),
            ("%61", 4096, false),
            ("//x/../a", 2048, true),
            ("//x/../a", 2049, false),
        ] {
            let raw = format!("/{}", part.repeat(count));
            let why = CanonicalPath::new(&raw).err();
            let expected = (!passes).then_some("its path is longer than 4096 bytes");
            assert_eq!(why, expected, "{part} {count}");
        }
    }

    proptest! {
        /// The pieces are the ones that two servers read in two ways.
        /// VERIFIES gateway:paths-match-after-decoding
        #[test]
        fn what_goes_out_is_what_a_rule_reads(
            raw in r"(/|%2[fF]|\.|%2[eE]|;|%3[bB]|%25|%5[cC]|\\|%00|%[cC]0|%|[a2 ?]|\PC){0,12}",
        ) {
            let raw = format!("/{raw}");
            if let Ok(path) = CanonicalPath::new(&raw) {
                prop_assert!(path.matched.starts_with('/') && !path.matched.contains("//"));
                prop_assert!(!path.matched.contains(['\\', '\0']));
                prop_assert!(!path.sent.contains(';'), "{:?}", path);
                for segment in path.matched.split('/') {
                    let start = segment.split(';').next();
                    prop_assert!(![Some("."), Some("..")].contains(&start), "{:?}", path);
                }
                let decoded = percent_decode_str(&path.sent).decode_utf8();
                prop_assert_eq!(decoded.expect("text"), path.matched.as_str());
                prop_assert_eq!(CanonicalPath::new(&path.sent), Ok(path));
            }
        }
    }
}
