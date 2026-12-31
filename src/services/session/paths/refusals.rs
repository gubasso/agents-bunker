//! The messages for a layout that the program refuses.

use std::path::{Path, PathBuf};

use super::Paths;
use crate::domain::key::printable;
use crate::domain::layout::{Refusal, link_below, places};
use crate::error::AppError;
use crate::services::lists::{Named, variable_of};
use crate::services::session::{COUNTS, end_of, shown};

impl Paths<'_> {
    /// Each path that a list or a line names.
    pub(super) fn all_named(&self) -> impl Iterator<Item = &Named> {
        self.named
            .iter()
            .chain(self.lists.named.iter().map(|it| &it.named))
    }

    /// The first line that opens a file, or a link to it.
    pub(super) fn named<'n>(
        &self,
        path: &PathBuf,
        lists: impl Iterator<Item = &'n Named>,
    ) -> Option<&'n Named> {
        let host = |it: &Path| self.context.files.node(it);
        let mut lists = lists.filter(|named| !named.text.starts_with('!'));
        lists.find(|named| places(&named.path, &host).contains(path))
    }

    /// A client file, and its real place where a link leads to its folder.
    fn with_link(&self, path: &Path, folder: &Path) -> String {
        let link = |it| link_below(it, &["/".into()], &|it| self.node(it));
        let place = folder.join(path.file_name().unwrap_or_default());
        let (text, place) = (shown(path), shown(&place));
        match path.parent().and_then(link) {
            Some(link) => format!("{text}, the link {} leads it to {place}", shown(&link)),
            None => text,
        }
    }

    /// SATISFIES jail:read-only-inside-writable
    pub(super) fn changeable(&self, path: PathBuf, link: PathBuf) -> AppError {
        // The file that names a login comes after an agent that extends it.
        let mut lists = self.all_named().chain(self.hiding.iter().rev());
        let Some(named) = lists.find(|named| named.path == path) else {
            return AppError::ChangeableLink { path, link };
        };
        let real = |path| shown(&end_of(self.context, path));
        let (mark, text) = named
            .text
            .strip_prefix('!')
            .map_or(("", &*named.text), |it| ("!", it));
        let end = if text.ends_with('/') { "/" } else { "" };
        let next = if named.list == "jail.projects" && !self.has_projects {
            format!(
                "write `jail.projects = [\"{}\"]` in the configuration",
                real(&path)
            )
        } else if self.hiding.iter().any(|file| file.path == path) {
            let is_agent = named.list.starts_with("`agents/");
            let copy = if is_agent { "an own agent file " } else { "" };
            format!(
                "write the real place {} in {copy}{}, or move the link to a place that does \
                         not count for this stop. {COUNTS}",
                real(&path),
                named.list
            )
        } else {
            format!(
                "write `{mark}{}{end}` in place of `{}` in {}, or, where a list opens the \
                         folder of the link for writing, open only the parts of it that do not \
                         hold the link",
                real(&path),
                printable(&named.text),
                named.list
            )
        };
        AppError::Refused {
            message: format!(
                "the path {} leads through the link {} to {}, and a command in the \
                         jail can change the link",
                shown(&path),
                shown(&link),
                real(&link)
            ),
            next: format!("make sure that the link leads to the right place, and {next}"),
        }
    }

    /// The refusal of a line that opens the place of a secret file.
    /// SATISFIES tokens:secret-file-is-hidden-in-the-jail
    pub(super) fn listed(&self, path: &PathBuf) -> AppError {
        let line = self.named(path, self.all_named());
        let list = line.map_or("a list", |line| &line.list);
        let text = line.map_or_else(|| shown(path), |line| printable(&line.text));
        let hides = self.named(path, self.hiding.iter());
        let (given, owner) =
            hides.map_or((path, "an agent file"), |file| (&file.path, &*file.list));
        // Nobody can take a login out of the list of a shipped file.
        let next = if list.starts_with("the login of") {
            "take one of the two agents out of `agents`, and not the one that the session starts"
                .to_owned()
        } else {
            format!("take `{text}` out of {list}")
        };
        AppError::Refused {
            message: format!(
                "{} is a secret file that {owner} hides, and {list} opens it with `{text}`",
                shown(given)
            ),
            next,
        }
    }

    pub(in crate::services::session) fn refused(&self, why: Refusal) -> AppError {
        match why {
            // SATISFIES jail:read-only-inside-writable
            Refusal::ChangeableLink { path, link } => self.changeable(path, link),
            Refusal::Login { path, folder } => {
                let list = self.named(&path, self.all_named());
                let list = list.map(|named| format!(", and take it out of {}", named.list));
                AppError::Refused {
                    message: format!(
                        "{} is a login file, and a session would see it in the folder {}",
                        shown(&path),
                        shown(&folder)
                    ),
                    next: format!("move it out of this folder{}", list.unwrap_or_default()),
                }
            }
            Refusal::Creatable(kind, path) => AppError::Creatable(kind, path),
            Refusal::ListedSecret(path) => self.listed(&path),
            Refusal::Secret { path, place, what } => {
                let hides = self.named(&path, self.hiding.iter());
                let (given, owner, way_out) = hides.map_or((&path, "an agent file", ""), |file| {
                    (&file.path, &*file.list, &*file.text)
                });
                let is_login = owner.starts_with("`agents/");
                let example = if is_login && what == "repository" {
                    ", for example with a real folder at the place of the link, and link only the \
                     other files in it"
                } else {
                    ""
                };
                AppError::Refused {
                    message: format!(
                        "the secret file {} of {owner} is at {}, and a session can write in its \
                         {what} {}",
                        shown(given),
                        shown(&path),
                        shown(&place)
                    ),
                    next: format!("move the file out of this {what}{example}{way_out}"),
                }
            }
            Refusal::Client { path, folder } => AppError::Refused {
                message: format!(
                    "the jail has its own file at {}, and a session can write in the folder {}",
                    self.with_link(&path, &folder),
                    shown(&folder)
                ),
                next: "take the folder out of the list that makes it writable, or give the \
                    file another path"
                    .to_owned(),
            },
            Refusal::NoFolder(folder) => AppError::Jail {
                message: format!(
                    "the jail has its own file in the folder {}, which does not exist",
                    shown(&folder)
                ),
                next: "create the folder".to_owned(),
            },
            // SATISFIES jail:user-extends-the-layout
            Refusal::TooMany(closed, variables, most) => AppError::Refused {
                message: format!(
                    "the session hides or protects too many files and folders ({closed}) \
                     beside its variables ({variables})"
                ),
                next: "hide a folder in place of its files, use a narrower line of `write`, \
                       or set fewer variables"
                    .to_owned()
                    + &most.map_or_else(String::new, |(folder, count)| {
                        format!(
                            ". {} holds the most of them ({count}), so you can also delete or \
                             move what does not belong there",
                            shown(&folder)
                        )
                    }),
            },
            Refusal::BrokenLink { path, link, place } => AppError::Jail {
                message: format!(
                    "the way to the writable path {} has the link {}, which leads to {}, and \
                     nothing is there",
                    shown(&path),
                    shown(&link),
                    shown(&place)
                ),
                next: "create what the link leads to, or correct the link".to_owned(),
            },
            Refusal::Missing(path) => {
                let named = self.all_named().find(|named| named.path == path);
                let variable = named.and_then(|named| variable_of(self.context, &named.text));
                let of_variable = variable
                    .map(|(name, value)| format!(" (the variable {name} holds {})", shown(&value)));
                let is_folder = named.is_some_and(|named| named.text.ends_with('/'));
                let kind = if is_folder { "folder" } else { "file" };
                AppError::Jail {
                    message: format!(
                        "the writable {kind} {} does not exist{}",
                        shown(&path),
                        of_variable.unwrap_or_default()
                    ),
                    next: "run `agents-bunker setup --yes`, or take it out of its list".to_owned(),
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;

    use crate::services::session::fake::{FOO, Home, start_command, user, with_agent};

    /// VERIFIES agents:login-is-hidden-where-possible
    /// VERIFIES tokens:secret-file-is-hidden-in-the-jail
    #[test]
    fn the_message_names_the_list_that_opens_a_login() {
        let hides = "command = \"one\"\n[login]\nfiles = [\"~/.one/login\"]\n";
        let shows = "command = \"two\"\n[login]\nfiles = [\"~/.one/login\"]\n\
            visible_reason = \"needed\"\n";
        let opens = "command = \"two\"\nwrite = [\"~/.one/login\"]\n";
        let of_user = "[jail]\nwrite = [\"~/.one/login\"]\n";
        let of_two = "`write` of `agents/two`";
        for (config, other, list, way_out) in [
            (
                "",
                shows,
                "the login of `agents/two`",
                "one of the two agents out of `agents`",
            ),
            ("", opens, of_two, of_two),
            (
                of_user,
                "command = \"two\"\n",
                "`jail.write`",
                "`jail.write`",
            ),
        ] {
            let config = format!("agents = [\"two\"]\n{config}");
            let files = user(&config).with("/h/.one/login", "planted");
            let files = with_agent(with_agent(files, "one", hides), "two", other);
            let why = start_command(&files, FOO, &[], None, &["one"]);
            let why = why.err().expect("an error");
            assert_eq!(why.exit().code(), 78);
            for part in ["/h/.one/login", "`agents/one` hides", list] {
                assert!(why.to_string().contains(part), "{why}");
            }
            assert!(why.next().contains(way_out), "{}", why.next());
        }

        // The way out for a wrapper is the wrapper itself in `agents`, and the file that
        // it extends where a link counts.
        let wrapper = "extends = \"one\"\ncommand = \"mine\"\n";
        let files = user("agents = [\"two\"]\n").with("/h/.one/login", "planted");
        let files = with_agent(with_agent(files, "one", hides), "mine", wrapper);
        let files = with_agent(files, "two", shows);
        let why = start_command(&files, FOO, &[], None, &["mine"]);
        let why = why.err().expect("an error").to_string();
        assert!(why.contains("`agents/mine` hides"), "{why}");
        let files = user("[jail]\nwrite = [\"~/work/\"]\n")
            .with("/h/private/login", "planted")
            .with("/h/work/other", "")
            .with_link("/h/work/way", "/h/private")
            .with_link("/h/.one", "/h/work/way");
        let files = with_agent(with_agent(files, "one", hides), "mine", wrapper);
        let why = start_command(&files, FOO, &[], None, &["mine"]);
        let why = why.err().expect("an error");
        let copy = "/h/private/login in an own agent file `agents/one`";
        assert!(why.next().contains(copy), "{}", why.next());

        // The file with the reason extends the one that hides the login.
        let shows = "extends = \"one\"\ncommand = \"two\"\nlogin.visible_reason = \"needed\"\n";
        let files = user("agents = [\"one\"]\n").with("/h/.one/login", "planted");
        let files = with_agent(with_agent(files, "one", hides), "two", shows);
        let why = start_command(&files, FOO, &[], None, &["two"]);
        let why = why.err().expect("an error");
        assert!(why.to_string().contains("of `agents/two`"), "{why}");
        assert!(why.to_string().contains("`agents/one` hides"), "{why}");

        // The login of git has a message of its own.
        for (mark, names) in [("", true), ("!", false)] {
            let config = format!("[jail]\nshow = [\"{mark}~/.git-credentials\"]\n");
            let files = user(&config)
                .with("/h/dots/login", "planted")
                .with_link("/h/.git-credentials", "/h/dots/login");
            let files = with_agent(files, "two", "command = \"two\"\nshow = [\"~/dots\"]\n");
            let why = start_command(&files, FOO, &[], None, &["two"]);
            let why = why.err().expect("an error");
            assert!(why.next().starts_with("move it out of this folder"));
            assert_eq!(why.next().contains("`jail.show`"), names);
        }
    }

    /// VERIFIES jail:read-only-inside-writable
    #[test]
    fn the_message_names_the_line_of_a_link() {
        for (config, list) in [
            (
                "projects = [\"~/Projects\", \"~/x/ext/deep\"]\nwrite = [\"~/x\"]\n",
                "jail.projects",
            ),
            ("write = [\"~/x\", \"~/x/ext/deep\"]\n", "`jail.write`"),
        ] {
            let home = Home::new(&format!("[jail]\n{config}"), &[]);
            home.write("private/deep/file", "");
            home.write("x/file", "");
            symlink(home.path("private"), home.path("x/ext")).expect("a link");
            let why = home.start(&[], "true").err().expect("an error");
            assert_eq!(why.exit().code(), 78);
            let link = format!(
                "the link {} to {},",
                home.text("x/ext"),
                home.text("private")
            );
            assert!(why.to_string().contains(&link), "{why}");
            let write = format!(
                "write `{}` in place of `~/x/ext/deep` in {list}",
                home.text("private/deep")
            );
            assert!(why.next().contains(&write), "{}", why.next());
        }
    }

    /// VERIFIES agents:sessions-have-a-folder-of-their-own
    /// VERIFIES tokens:secret-file-is-hidden-in-the-jail
    #[test]
    fn a_line_for_a_folder_of_the_caller_has_its_file() {
        let wrapper = "extends = \"codex\"\ncommand = \"mine\"\n";
        let host = "command = \"host\"\nlogin.files = [\"~/x/host\"]\n";
        let home = Home::new("", &[("mine", wrapper), ("host", host)]);
        home.write("x/auth.json", "");
        let caller = home.text("x");
        let next = |home: &Home, command: &str| {
            let why = home.start(&[("CODEX_HOME", &caller)], command).err();
            why.expect("an error").next().to_string()
        };
        let line = "put `write = [\"$CODEX_HOME/\"]` into your own file `agents";
        for (command, file) in [
            ("mine", "mine.toml`"),
            ("codex", "codex.toml` with `extends = \"codex\"`"),
        ] {
            let text = next(&home, command);
            assert!(text.ends_with(&format!("{line}/{file}")), "{text}");
        }
        let config = "version = 1\n[jail]\nwrite = [\"~/x/\", \"$CODEX_HOME/\"]\n";
        home.write(".config/agents-bunker/config.toml", config);
        let text = next(&home, "other");
        assert!(
            text.contains("take `~/x/` out of `jail.write` and put"),
            "{text}"
        );
        assert!(text.contains("`agents/codex.toml` with `extends"), "{text}");
        // The agent file gives no reason, so the line helps nobody.
        std::fs::rename(home.path("x/auth.json"), home.path("x/host")).expect("a move");
        let text = next(&home, "other");
        assert!(
            text.contains("move the file") && !text.contains("take `"),
            "{text}"
        );
    }
}
