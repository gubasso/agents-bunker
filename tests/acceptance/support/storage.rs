//! A storage service: an encrypted rclone remote on a local folder, and a small
//! part of the Backblaze B2 service, which keeps hidden versions.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

use super::Fixture;
use super::http::{Answer, Reply, Seen, Server, send};

/// `agents-bunker:agents-bunker`, the fixed login of each storage address.
const LOGIN: &str = "Basic YWdlbnRzLWJ1bmtlcjphZ2VudHMtYnVua2Vy";

/// The default configuration of rclone.
pub const RCLONE: &str = "~/.config/rclone/rclone.conf";

/// An encrypted remote with the name `vault`.
pub struct Storage {
    pub port: u16,
    pub table: String,
    /// The folder that holds the encrypted files.
    pub cloud: PathBuf,
}

impl Storage {
    /// Writes the default rclone configuration, and the table of the service.
    pub fn new(fx: &Fixture, name: &str) -> Self {
        let cloud = fx.mkdir("cloud");
        // The second one is the salt.
        let [password, salt] = ["rclone", "salt"].map(|name| {
            let start = fx.start(&["rclone", "obscure", &fx.secret(name)]);
            let hidden = start.go().exits(0).stdout.trim().to_owned();
            fx.guard(&hidden);
            hidden
        });
        fx.write(
            RCLONE,
            &format!(
                "[vault]\ntype = crypt\nremote = {}\npassword = {password}\npassword2 = {salt}\n",
                cloud.display()
            ),
        );
        let (port, table) = storage_table(fx, name, "vault:", "");
        Self { port, table, cloud }
    }

    /// The number of files in the storage.
    pub fn files(&self) -> usize {
        files_under(&self.cloud).len()
    }
}

/// One check of the storage services.
#[track_caller]
pub fn storage_check(fx: &Fixture, id: &str) -> Value {
    let report = fx.ab(&["doctor", "storage", "--json"]).go().json();
    let checks = report["checks"].as_array().expect("the checks");
    let check = checks.iter().find(|check| check["id"] == id);
    check
        .unwrap_or_else(|| panic!("no {id} in {report:#}"))
        .clone()
}

/// The table of a service for a remote of rclone.
pub fn storage_table(fx: &Fixture, name: &str, remote: &str, more: &str) -> (u16, String) {
    let port = fx.port();
    let table = format!(
        "[services.{name}]\ntemplate = \"storage\"\nport = {port}\nremote = \"{remote}\"\n{more}"
    );
    (port, table)
}

/// Sends a request to a storage address with the fixed login.
#[track_caller]
pub fn dav(method: &str, port: u16, path: &str, body: impl Into<Vec<u8>>) -> Reply {
    send(
        method,
        port,
        path,
        &[("authorization", LOGIN), ("depth", "1")],
        body.into(),
    )
}

/// Makes a repository of git-annex with the remote `st` at a storage address.
/// The user does this once on the host, because it changes `.git/config`.
#[track_caller]
pub fn annex_remote(fx: &Fixture, repository: &Path, port: u16) {
    let script = format!(
        "git annex init --quiet && git annex initremote --quiet st type=webdav \
         url=http://127.0.0.1:{port}/annex encryption=none"
    );
    fx.start(&["sh", "-c", &script])
        .dir(repository)
        .env("WEBDAV_USERNAME", "agents-bunker")
        .env("WEBDAV_PASSWORD", "agents-bunker")
        .go()
        .exits(0);
}

/// Each file under a folder.
pub fn files_under(folder: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let mut open = vec![folder.to_owned()];
    while let Some(folder) = open.pop() {
        for entry in fs::read_dir(&folder).into_iter().flatten().flatten() {
            match entry.file_type() {
                Ok(kind) if kind.is_dir() => open.push(entry.path()),
                Ok(kind) if kind.is_file() => files.push(entry.path()),
                _ => {}
            }
        }
    }
    files
}

/// One version of a file on B2.
#[derive(Clone)]
struct Version {
    name: String,
    id: String,
    hidden: bool,
    body: Vec<u8>,
    sha1: String,
    info: Value,
}

/// A B2 service with one bucket.
#[derive(Clone)]
pub struct B2 {
    pub server: Server,
    versions: Arc<Mutex<Vec<Version>>>,
}

impl B2 {
    pub fn start() -> Self {
        let versions: Arc<Mutex<Vec<Version>>> = Arc::default();
        let kept = Arc::clone(&versions);
        let server =
            Server::start(move |seen| b2_answer(seen, &mut kept.lock().expect("the versions")));
        Self { server, versions }
    }

    /// Adds the remote `cloud` to the rclone configuration.
    pub fn configure(&self, fx: &Fixture) {
        let key = fx.secret("b2");
        fx.write(
            RCLONE,
            &format!(
                "[cloud]\ntype = b2\naccount = ada\nkey = {key}\nendpoint = {}\n",
                self.server.url
            ),
        );
    }

    /// The versions of a file that the user can restore, the newest last. A mark
    /// that hides the file counts as `None`.
    pub fn versions(&self, name: &str) -> Vec<Option<Vec<u8>>> {
        let versions = self.versions.lock().expect("the versions").clone();
        let of_name = versions.iter().filter(|version| version.name == name);
        of_name
            .map(|version| (!version.hidden).then(|| version.body.clone()))
            .collect()
    }
}

fn b2_answer(seen: &Seen, versions: &mut Vec<Version>) -> Answer {
    let url = format!("http://{}", seen.header("host"));
    let asked: Value = serde_json::from_slice(&seen.body).unwrap_or_default();
    let name = |key: &str| asked[key].as_str().unwrap_or_default().to_owned();
    let bucket = json!({ "accountId": "ada", "bucketId": "b1", "bucketName": "bucket", "bucketType": "allPrivate",
                         "bucketInfo": {}, "lifecycleRules": [], "revision": 1 });
    let show = |version: &Version| {
        json!({ "fileId": version.id, "fileName": version.name, "accountId": "ada", "bucketId": "b1",
                "action": if version.hidden { "hide" } else { "upload" }, "contentLength": version.body.len(),
                "size": version.body.len(), "contentSha1": version.sha1, "contentType": "text/plain",
                "fileInfo": version.info, "uploadTimestamp": 1_700_000_000_000_u64 })
    };
    if let Some((_, file)) = seen.path.split_once("/file/bucket/") {
        return match versions.iter().rev().find(|version| version.name == file) {
            Some(version) if !version.hidden => Answer::Send(200, Vec::new(), version.body.clone())
                .with("x-bz-file-id", &version.id)
                .with("x-bz-file-name", file)
                .with("x-bz-content-sha1", &version.sha1)
                .with("x-bz-upload-timestamp", "1700000000000"),
            _ => b2_error(404, "not_found"),
        };
    }
    let id = format!("v{}", versions.len() + 1);
    match seen.path.rsplit('/').next().unwrap_or_default() {
        "b2_authorize_account" => Answer::json(
            200,
            &json!({
                "accountId": "ada", "authorizationToken": "session",
                "apiInfo": { "storageApi": {
                    "apiUrl": url, "downloadUrl": url,
                    "absoluteMinimumPartSize": 5_000_000, "recommendedPartSize": 100_000_000,
                    "allowed": { "buckets": null, "namePrefix": null,
                                 "capabilities": ["listBuckets", "listFiles", "readFiles", "writeFiles", "deleteFiles"] },
                } },
            }),
        ),
        "b2_create_bucket" => b2_error(400, "duplicate_bucket_name"),
        "b2_list_buckets" => Answer::json(200, &json!({ "buckets": [bucket] })),
        "b2_get_upload_url" => Answer::json(
            200,
            &json!({ "bucketId": "b1", "uploadUrl": format!("{url}/upload"), "authorizationToken": "upload" }),
        ),
        "upload" => {
            let mut body = seen.body.clone();
            let mut sha1 = seen.header("x-bz-content-sha1");
            if sha1 == "hex_digits_at_end" {
                sha1 = String::from_utf8_lossy(&body.split_off(body.len() - 40)).into_owned();
            }
            let info = json!({ "src_last_modified_millis": seen.header("x-bz-info-src_last_modified_millis") });
            let name = seen.header("x-bz-file-name");
            versions.push(Version {
                name,
                id,
                hidden: false,
                body,
                sha1,
                info,
            });
            Answer::json(200, &show(&versions[versions.len() - 1]))
        }
        "b2_hide_file" => {
            versions.push(Version {
                name: name("fileName"),
                id,
                hidden: true,
                body: Vec::new(),
                sha1: String::new(),
                info: json!({}),
            });
            Answer::json(200, &show(&versions[versions.len() - 1]))
        }
        "b2_delete_file_version" => {
            versions.retain(|version| version.id != name("fileId"));
            Answer::json(
                200,
                &json!({ "fileId": name("fileId"), "fileName": name("fileName") }),
            )
        }
        operation @ ("b2_list_file_names" | "b2_list_file_versions") => {
            let (prefix, first) = (name("prefix"), name("startFileName"));
            let mut names: Vec<&String> = versions.iter().map(|version| &version.name).collect();
            names.sort();
            names.dedup();
            let files: Vec<Value> = names
                .into_iter()
                .filter(|file| file.starts_with(&prefix) && **file >= first)
                .flat_map(|file| {
                    let all = versions
                        .iter()
                        .rev()
                        .filter(move |version| version.name == *file);
                    let count = if operation == "b2_list_file_names" {
                        1
                    } else {
                        usize::MAX
                    };
                    all.take(count)
                        .filter(|version| count > 1 || !version.hidden)
                        .map(show)
                        .collect::<Vec<_>>()
                })
                .collect();
            Answer::json(
                200,
                &json!({ "files": files, "nextFileName": null, "nextFileId": null }),
            )
        }
        _ => b2_error(400, "bad_request"),
    }
}

fn b2_error(status: u16, code: &str) -> Answer {
    Answer::json(
        status,
        &json!({ "status": status, "code": code, "message": code }),
    )
}
