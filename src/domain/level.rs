//! The levels of the configuration, and the variables of a session, which
//! follow them.

use std::cmp::Reverse;
use std::collections::BTreeMap;

use serde::Serialize;

use super::project::{covers, exactness, shuts};

/// The level of a value, from the highest to the lowest.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    /// The configuration in the table of a project.
    Project,
    /// The configuration outside such a table.
    User,
    /// The program and its catalog.
    Default,
}

impl Level {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Project => "project",
            Self::User => "user",
            Self::Default => "default",
        }
    }
}

/// Each place that sets a key, the highest level first, so the first one is in
/// use. `tables` holds the value of each project table that sets the key, by the
/// name of the table. The value of a table that refuses also holds for each longer
/// name below it, and it wins over a value of the same name that allows.
/// SATISFIES config:most-specific-level-wins
pub fn levels<'a, T>(
    project: Option<&str>,
    tables: impl IntoIterator<Item = (&'a str, bool, T)>,
    user: Option<T>,
    default: Option<T>,
) -> Vec<(Level, T)> {
    let mut of_project: Vec<(&str, bool, T)> = tables
        .into_iter()
        .filter(|(table, refuses, _)| {
            let holds = if *refuses { shuts } else { covers };
            project.is_some_and(|project| holds(table, project))
        })
        .collect();
    of_project.sort_by_key(|(table, refuses, _)| (Reverse(exactness(table)), !refuses));
    let of_project = of_project.into_iter().map(|(_, _, value)| value);
    of_project
        .map(|value| (Level::Project, value))
        .chain(user.map(|value| (Level::User, value)))
        .chain(default.map(|value| (Level::Default, value)))
        .collect()
}

/// One table that gives variables to a session.
pub struct Giver<'a, T> {
    /// What tells the tables apart.
    pub from: T,
    pub level: Level,
    pub variables: &'a BTreeMap<String, String>,
    /// Each placeholder of the values, with its text.
    pub placeholders: Placeholders,
}

/// Each placeholder of a file, with its text.
pub type Placeholders = Vec<(&'static str, String)>;

/// Puts the text of each placeholder in its place.
pub fn fill(value: &str, placeholders: &Placeholders) -> String {
    let placeholders = placeholders.iter();
    placeholders.fold(value.to_owned(), |value, (name, text)| {
        value.replace(name, text)
    })
}

/// The places that give one variable, each with the value that a session gets.
pub type Given<T> = Vec<(Level, T, String)>;

/// Each variable of a session. The first place of a variable is in use. The
/// givers of one level stand in their order.
pub fn variables<T: Clone>(mut givers: Vec<Giver<'_, T>>) -> BTreeMap<String, Given<T>> {
    givers.sort_by_key(|giver| giver.level);
    let mut found: BTreeMap<String, Given<T>> = BTreeMap::new();
    for giver in &givers {
        for (name, value) in giver.variables {
            let value = fill(value, &giver.placeholders);
            let places = found.entry(name.clone()).or_default();
            places.push((giver.level, giver.from.clone(), value));
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    /// VERIFIES config:most-specific-level-wins
    #[test]
    fn the_most_specific_level_comes_first() {
        use Level::{Default, Project, User};
        const TABLES: [(&str, bool, u8); 5] = [
            ("acme/*", false, 1),
            ("Acme/Foo.git", false, 2),
            ("other/*", false, 3),
            ("acme/foo/deep", false, 4),
            ("shut/foo", true, 5),
        ];
        for (project, user, default, expected) in [
            // The general context has no project.
            (None, Some(8), Some(9), &[(User, 8), (Default, 9)][..]),
            (None, None, Some(9), &[(Default, 9)]),
            (None, None, None, &[]),
            // A listed project, by its name and by its owner.
            (
                Some("acme/foo"),
                Some(8),
                Some(9),
                &[(Project, 2), (Project, 1), (User, 8), (Default, 9)],
            ),
            (
                Some("acme/bar"),
                None,
                Some(9),
                &[(Project, 1), (Default, 9)],
            ),
            // Only a table that refuses holds for the names below it.
            (Some("acme/foo/a"), None, None, &[(Project, 1)]),
            (
                Some("shut/foo/a/b"),
                Some(8),
                None,
                &[(Project, 5), (User, 8)],
            ),
            // A project that no table covers.
            (Some("nope/foo"), Some(8), None, &[(User, 8)]),
        ] {
            assert_eq!(
                levels(project, TABLES, user, default),
                expected,
                "{project:?}"
            );
        }
    }

    #[test]
    fn a_variable_has_the_value_of_its_highest_level() {
        let table = |pairs: &[(&str, &str)]| -> BTreeMap<String, String> {
            let pairs = pairs.iter();
            pairs
                .map(|&(name, value)| (name.to_owned(), value.to_owned()))
                .collect()
        };
        let user = table(&[("A", "{url}"), ("B", "user")]);
        let project = table(&[("B", "project")]);
        let service = table(&[("A", "service"), ("C", "{url}/{nope}/{url}")]);
        let tool = table(&[("C", "tool")]);
        let giver = |from, level, variables, placeholders| Giver {
            from,
            level,
            variables,
            placeholders,
        };

        let found = variables(vec![
            giver("user", Level::User, &user, vec![]),
            giver(
                "service",
                Level::Default,
                &service,
                vec![("{url}", "http://a".to_owned())],
            ),
            giver("tool", Level::Default, &tool, vec![]),
            giver("project", Level::Project, &project, vec![]),
        ]);

        let places = |name: &str| -> Vec<(&str, &str)> {
            let places = found[name].iter();
            places
                .map(|(_, from, value)| (*from, value.as_str()))
                .collect()
        };
        // Only a catalog file has placeholders.
        assert_eq!(places("A"), [("user", "{url}"), ("service", "service")]);
        assert_eq!(places("B"), [("project", "project"), ("user", "user")]);
        assert_eq!(
            places("C"),
            [("service", "http://a/{nope}/http://a"), ("tool", "tool")]
        );
        assert_eq!(found.len(), 3);
    }
}
