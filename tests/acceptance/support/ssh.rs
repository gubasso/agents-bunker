//! A git server over SSH: a real `sshd`, once with plain repositories and once
//! with gitolite.

use std::fs::{self, File};
use std::net::{Ipv4Addr, TcpStream};
use std::path::PathBuf;
use std::process::{Command, Stdio};

use super::fixture::{Fixture, test_tool};
use super::process::{LIMIT, Running, until};

/// Serves the repositories of one folder, and records each command.
const SERVE: &str = r#"#!/bin/sh
printf '%s\n' "$SSH_ORIGINAL_COMMAND" >> "@root@/commands"
eval "set -- $SSH_ORIGINAL_COMMAND"
case "$1 $2" in
"info "*) echo "acme/foo"; exit 0 ;;
"git upload-pack" | "git receive-pack") verb=$2 path=$3 ;;
"git-upload-pack "* | "git-receive-pack "*) verb=${1#git-} path=$2 ;;
*) echo "no such command: $1" >&2; exit 1 ;;
esac
path="@root@/repositories/${path#/}"
[ -d "$path" ] || path=$path.git
if grep -qsx "$verb ${path##*/}" "@root@/closed"; then
    echo "this key has no such right" >&2
    exit 1
fi
exec git "$verb" "$path"
"#;

/// A server with one key of the user.
pub struct SshServer {
    pub port: u16,
    /// The address of the server, for `services.<name>.url`.
    pub url: String,
    /// The private key of the user.
    pub key: PathBuf,
    root: PathBuf,
    log: PathBuf,
    _process: Running,
}

/// Makes a key pair, and guards the private part.
pub fn make_key(fx: &Fixture, path: &str, phrase: &str) -> PathBuf {
    let path = fx.path(path);
    fx.mkdir(path.parent().expect("a folder"));
    let make = [
        "ssh-keygen",
        "-q",
        "-t",
        "ed25519",
        "-N",
        phrase,
        "-C",
        "ada",
        "-f",
    ];
    fx.start(&[&make[..], &[path.to_str().unwrap()]].concat())
        .go()
        .exits(0);
    guard_key(fx, &path);
    path
}

/// Guards each line of a private key.
pub fn guard_key(fx: &Fixture, path: &std::path::Path) {
    // The first lines of an open key are the same for each key of the kind.
    for line in fx
        .read(path)
        .lines()
        .filter(|line| !line.starts_with("-----"))
        .skip(1)
    {
        fx.guard(line);
    }
}

impl SshServer {
    /// A server that serves `acme/foo` and `acme/bar` to the key in `~/keys`.
    pub fn plain(fx: &Fixture, phrase: &str) -> Self {
        let root = fx.mkdir("ssh");
        let key = make_key(fx, "~/keys/work", phrase);
        let serve = SERVE.replace("@root@", root.to_str().unwrap());
        let serve = fx.script("ssh/serve", &serve);
        fx.write("ssh/commands", "");
        for name in ["acme/foo", "acme/bar"] {
            let source = fx.repository(&format!("ssh-sources/{name}"));
            let target = root.join(format!("repositories/{name}.git"));
            let paths = [source.to_str().unwrap(), target.to_str().unwrap()];
            fx.git(
                &fx.root,
                &["clone", "--quiet", "--bare", paths[0], paths[1]],
            );
        }
        let public = fx.read(key.with_extension("pub"));
        let keys = format!("command=\"{}\" {public}", serve.display());
        fx.write("ssh/authorized_keys", &keys);
        Self::start(fx, root, key)
    }

    /// A gitolite server with the repository `acme/foo` for each user.
    pub fn gitolite(fx: &Fixture) -> Self {
        let root = fx.mkdir("ssh");
        let key = make_key(fx, "~/keys/work", "");
        let public = key.with_extension("pub");
        let gitolite = |args: &[&str]| {
            let command = [&["gitolite"], args].concat();
            fx.start(&command).env("HOME", &root).go().exits(0);
        };
        fx.write(
            "ssh/.gitconfig",
            "[user]\n\tname = Server\n\temail = server@example.com\n",
        );
        gitolite(&["setup", "-pk", public.to_str().unwrap()]);
        // A user can create each repository under `new`.
        let rules = "\nrepo acme/foo\n    RW+ = @all\nrepo new/..*\n    C = @all\n    RW+ = @all\n";
        let configuration = fx.read("ssh/.gitolite/conf/gitolite.conf") + rules;
        fx.write("ssh/.gitolite/conf/gitolite.conf", &configuration);
        let settings = fx
            .read("ssh/.gitolite.rc")
            .replace("# 'create',", "'create',")
            .replace("# 'fork',", "'fork',");
        fx.write("ssh/.gitolite.rc", &settings);
        gitolite(&["compile"]);
        gitolite(&["trigger", "POST_COMPILE"]);
        fs::copy(
            root.join(".ssh/authorized_keys"),
            root.join("authorized_keys"),
        )
        .expect("the keys");
        fx.write("ssh/commands", "");
        Self::start(fx, root, key)
    }

    fn start(fx: &Fixture, root: PathBuf, key: PathBuf) -> Self {
        let port = fx.port();
        let host_key = make_key(fx, "ssh/host", "");
        let path = fx
            .start(&["sh", "-c", "printf %s \"$PATH\""])
            .go()
            .exits(0)
            .stdout;
        let configuration = fx.write(
            "ssh/sshd_config",
            &format!(
                "Port {port}
ListenAddress 127.0.0.1
HostKey {host_key}
PidFile none
StrictModes no
PerSourcePenalties no
AuthorizedKeysFile {root}/authorized_keys
PasswordAuthentication no
KbdInteractiveAuthentication no
AcceptEnv GIT_PROTOCOL
SetEnv HOME={root} PATH={path} AB_FIXTURE={fixture} LC_ALL=C.UTF-8
",
                host_key = host_key.display(),
                root = root.display(),
                fixture = fx.root.display(),
            ),
        );
        let log = fx.new_log("sshd");
        let child = Command::new(test_tool("sshd").canonicalize().expect("the path of sshd"))
            .args(["-D", "-e", "-f"])
            .arg(&configuration)
            .env_clear()
            .env("AB_FIXTURE", &fx.root)
            .stdin(Stdio::null())
            .stderr(File::create(&log).expect("a log"))
            .spawn()
            .expect("sshd starts");
        let mut process = Running(child);
        until(LIMIT, "sshd listens", || {
            if let Some(status) = process.ended() {
                panic!("sshd ended with {status}: {}", fx.read(&log));
            }
            let open = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).is_ok();
            open.then_some(())
        });
        let user = fx.start(&["id", "-un"]).go().exits(0).stdout;
        let server = Self {
            port,
            url: format!("ssh://{}@127.0.0.1:{port}", user.trim()),
            key,
            root,
            log,
            _process: process,
        };
        server.trust(fx, &fx.read(host_key.with_extension("pub")));
        server
    }

    /// Writes the known hosts of the user, with `public` as the key of the
    /// server.
    pub fn trust(&self, fx: &Fixture, public: &str) {
        fx.write(
            "~/.ssh/known_hosts",
            &format!("[127.0.0.1]:{} {public}", self.port),
        );
    }

    /// The table of a service for this server.
    pub fn table(&self, fx: &Fixture, name: &str, template: &str) -> (u16, String) {
        let port = fx.port();
        let table = format!(
            "[services.{name}]\ntemplate = \"{template}\"\nurl = \"{}\"\nport = {port}\nkey = \"{}\"\n",
            self.url,
            self.key.display()
        );
        (port, table)
    }

    /// The address of a repository, as the user clones it.
    pub fn address(&self, name: &str) -> String {
        format!("{}/{name}.git", self.url)
    }

    /// Refuses the key from now on for each line, such as `upload-pack foo.git`.
    pub fn close(fx: &Fixture, lines: &str) {
        fx.write("ssh/closed", lines);
    }

    /// The commands that the server ran for the user.
    pub fn commands(&self) -> String {
        fs::read_to_string(self.root.join("commands")).expect("the record")
    }

    /// The logins that the server accepted.
    pub fn logins(&self) -> usize {
        fs::read_to_string(&self.log)
            .expect("the log")
            .matches("Accepted publickey")
            .count()
    }

    /// The commit of a branch on the plain server, or nothing.
    pub fn branch(&self, fx: &Fixture, name: &str, branch: &str) -> String {
        let folder = self.root.join(format!("repositories/{name}.git"));
        fx.git(
            folder,
            &[
                "for-each-ref",
                "--format=%(objectname)",
                &format!("refs/heads/{branch}"),
            ],
        )
    }
}
