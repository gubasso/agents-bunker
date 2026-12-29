//! The variables that name a socket of the desktop or of a key agent.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// The variables that no command in the jail gets.
pub const VARIABLES: [&str; 6] = [
    "SSH_AUTH_SOCK",
    "GPG_AGENT_INFO",
    "DBUS_SESSION_BUS_ADDRESS",
    "DISPLAY",
    "WAYLAND_DISPLAY",
    "XAUTHORITY",
];

/// The files that these variables name.
/// SATISFIES jail:host-sockets-are-closed
pub fn paths(variable: &dyn Fn(&str) -> Option<OsString>) -> Vec<PathBuf> {
    let text = |name: &str| variable(name).map(|value| value.to_string_lossy().into_owned());
    let mut found = Vec::new();
    for name in VARIABLES {
        let Some(value) = text(name) else {
            continue;
        };
        match name {
            // `<path>:<process>:<version>`
            "GPG_AGENT_INFO" => found.extend(value.split(':').next().map(PathBuf::from)),
            // `unix:path=<path>,guid=<id>;<another address>`
            "DBUS_SESSION_BUS_ADDRESS" => found.extend(
                value
                    .split([';', ',', ':'])
                    .filter_map(|part| part.strip_prefix("path="))
                    .map(PathBuf::from),
            ),
            // `:<display>.<screen>`
            "DISPLAY" => found.extend(value.rsplit(':').next().map(|display| {
                let display = display.split('.').next().unwrap_or_default();
                PathBuf::from(format!("/tmp/.X11-unix/X{display}"))
            })),
            // A name in the runtime folder, or a path.
            "WAYLAND_DISPLAY" => {
                let folder = text("XDG_RUNTIME_DIR").unwrap_or_default();
                found.push(Path::new(&folder).join(value));
            }
            _ => found.push(PathBuf::from(value)),
        }
    }
    found.retain(|path| path.is_absolute());
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    /// VERIFIES jail:host-sockets-are-closed
    #[test]
    fn each_variable_names_its_file() {
        for (name, value, expected) in [
            ("SSH_AUTH_SOCK", "/a/agent.1", Some("/a/agent.1")),
            ("SSH_AUTH_SOCK", "", None),
            ("SSH_AUTH_SOCK", "relative", None),
            (
                "GPG_AGENT_INFO",
                "/a/S.gpg-agent:12:1",
                Some("/a/S.gpg-agent"),
            ),
            (
                "DBUS_SESSION_BUS_ADDRESS",
                "unix:path=/run/user/1/bus,guid=ab",
                Some("/run/user/1/bus"),
            ),
            (
                "DBUS_SESSION_BUS_ADDRESS",
                "unix:abstract=/tmp/dbus-1",
                None,
            ),
            ("DISPLAY", ":1.0", Some("/tmp/.X11-unix/X1")),
            (
                "WAYLAND_DISPLAY",
                "wayland-0",
                Some("/run/user/1/wayland-0"),
            ),
            ("WAYLAND_DISPLAY", "/a/wayland", Some("/a/wayland")),
            ("XAUTHORITY", "/h/.Xauthority", Some("/h/.Xauthority")),
        ] {
            let variable = |asked: &str| match asked {
                "XDG_RUNTIME_DIR" => Some("/run/user/1".into()),
                _ => (asked == name).then(|| value.into()),
            };
            let expected: Vec<PathBuf> = expected.into_iter().map(PathBuf::from).collect();
            assert_eq!(paths(&variable), expected, "{name}={value}");
        }
    }
}
