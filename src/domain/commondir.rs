//! The file `commondir` of a git folder, which can lead git to another folder.

/// The content that names the own folder.
pub const OWN: &str = "./\n";

/// The number of a line in a `config` of git that allows no `commondir` beside it, because
/// git then ignores `core.bare` and `core.worktree`. This is no parser: each form that git
/// does not usually write counts too. A plain `bare = true`, which marks a bare repository,
/// gives `true` and counts only where no other line does.
/// SATISFIES write-set:git-hooks-stay-protected
pub fn line_against(config: &[u8]) -> Option<(bool, usize)> {
    let config = String::from_utf8_lossy(config);
    let cause = |(before, text): (usize, &str)| {
        // Git also skips a carriage return before a key.
        let line = text.replace(char::is_whitespace, "").to_ascii_lowercase();
        let key = line.split(['=', '#', ';']).next();
        let is_against = line.ends_with('\\')
            || line.starts_with("[include")
            || line.starts_with('[') && line.find(']') != Some(line.len() - 1)
            || line.starts_with(|it: char| !(it.is_ascii_alphabetic() || "[#;".contains(it)))
            || matches!(key, Some("worktree" | "bare")) && line != "bare=false";
        is_against.then_some((line == "bare=true" && text.contains("true"), before + 1))
    };
    let lines = config.trim_start_matches('\u{feff}').lines();
    lines.enumerate().filter_map(cause).min()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// VERIFIES write-set:git-hooks-stay-protected
    #[test]
    fn only_the_usual_form_of_git_allows_the_file() {
        for (config, line) in [
            ("", None),
            ("[core]\n\tbare = false\n[a \"b\"]\n\tc = d#e\n", None),
            ("\u{feff}[Core]\r\n  Bare=False\r\n# a\r\n\r\n; b\r\n", None),
            ("[extensions]\n\tworktreeConfig = true\n", None),
            ("\u{feff}[core]\n\tbare = no\n", Some(2)),
            ("[core]\n\tbare\n", Some(2)),
            ("[core]\n\tbare # = false\n", Some(2)),
            ("[core]\n\tbare = false\n\tbare = 1\n", Some(3)),
            ("[core]\n\tWORKTREE=..\n", Some(2)),
            ("[core] worktree = ..\n", Some(1)),
            ("[core] worktree = \"a]\"\n", Some(1)),
            ("[a \"b\"] [core] worktree = \"]\"\n", Some(1)),
            ("[a]\n\tb = c \\\n[core]\n\tbare = no\n", Some(2)),
            ("[a]\n[Include]\n\tpath = a\n", Some(2)),
            ("[includeIf \"gitdir:a\"]\n\tpath = a\n", Some(1)),
            // Git skips a carriage return alone.
            ("[core]\n\rworktree = ..\n", Some(2)),
            ("[core]\n\rbare = no\n", Some(2)),
            ("[core]\n\tbare = false\n\r[include]\n\tpath = a\n", Some(3)),
            // Git refuses the whole file.
            ("[core]\n\x0b\x0cworktree = a\n", Some(2)),
            ("[core]\n\ta = b\n= c\n", Some(3)),
            // Git writes these too.
            ("[branch \"a]b\"]\n\tremote = a\n", Some(1)),
            ("[core]\n\tbare = false # a\n", Some(2)),
            ("[a]\n\tb = c\\\\\n", Some(2)),
            // Only a plain `true` marks a bare repository.
            ("[core]\n\tbare = TRUE\n", Some(2)),
            ("[core]\n\tbare = yes\n", Some(2)),
            ("[core]\n\tbare = true # a\n", Some(2)),
            // A bare repository does not hide another cause.
            ("[core]\n\tbare = true\n\tworktree = a\n", Some(3)),
        ] {
            let found = line_against(config.as_bytes());
            assert_eq!(found, line.map(|line| (false, line)), "{config:?}");
        }
        for plain in ["\tbare = true", "Bare=true\r"] {
            let config = [b"[core]\n\ta = \xe9\n", plain.as_bytes(), b"\n"].concat();
            assert_eq!(line_against(&config), Some((true, 3)), "{plain:?}");
        }
    }
}
