//! The tests of `SPEC-storage.md`.

use std::fs;

use crate::support::Fixture;
use crate::support::fixture::{RAN, RUNS, stops_in_a_folder_of_the_host};
use crate::support::http::{Answer, Server, send};
use crate::support::process::{LIMIT, until};
use crate::support::storage::{
    B2, RCLONE, Storage, annex_remote, dav, files_under, storage_check, storage_table,
};

/// Puts the file `one` at an address, and gets it again as `two`. It sends the path
/// as it is, and rclone would encode the `;`.
const COPIES: &str = r#"
import base64, http.client, sys

login = {"authorization": "Basic " + base64.b64encode(b"agents-bunker:agents-bunker").decode()}
address, path = sys.argv[1:]
for method in ["PUT", "GET"]:
    client = http.client.HTTPConnection(address, timeout=20)
    client.request(method, path, open("one", "rb").read() if method == "PUT" else None, login)
    answer = client.getresponse()
    content = answer.read()
    if answer.status not in (200, 201, 204):
        sys.exit(f"{method}: {answer.status} {content}")
open("two", "wb").write(content)
"#;

/// VERIFIES storage:storage-is-a-local-webdav-address
#[test]
#[ignore = "proves that a session stores a file through a local WebDAV address; needs the storage services"]
fn storage_is_a_local_webdav_address() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    let storage = Storage::new(&fx, "nextcloud");
    fx.config(&storage.table);
    let _gateway = fx.gateway(&[storage.port]);
    fx.write(project.join("copies.py"), COPIES);

    let outcome = fx
        .jail(
            &project,
            &format!(
                "set -e; head -c 300000 /dev/urandom > one; address=127.0.0.2:{}
                 export RCLONE_CONFIG=/tmp/none RCLONE_WEBDAV_URL=http://$address RCLONE_WEBDAV_USER=agents-bunker
                 export RCLONE_WEBDAV_PASS=$(rclone obscure agents-bunker)
                 rclone mkdir :webdav:folder; python3 copies.py $address '/folder/a;file'
                 cmp one two; rclone lsf -R :webdav:",
                storage.port
            ),
        )
        .go()
        .exits(0);

    assert_eq!(outcome.stdout, "folder/\nfolder/a;file\n");
    assert_eq!(storage.files(), 1);
    let test = fx.ab(&["service", "test", "nextcloud", "--json"]);
    let answer = test.go().exits(0).json();
    let status = [&answer["expected"], &answer["got"]];
    assert_eq!(status.map(serde_json::Value::as_u64), [Some(207); 2]);
    let wrong = ("authorization", "Basic YWRhOmFkYQ==");
    for headers in [&[][..], &[wrong]] {
        send("GET", storage.port, "/folder/a;file", headers, "").is(401);
    }
    dav("GET", storage.port, "/folder/a;file", "").is(200);
}

/// VERIFIES storage:any-remote-of-rclone
#[test]
#[ignore = "proves that the user can name any rclone remote and a part of it; needs the storage services"]
fn any_remote_of_rclone() {
    let fx = Fixture::new();
    let cloud = fx.mkdir("cloud");
    // A remote that shows folders under names, in a file of its own.
    fx.write(
        "~/rclone/other.conf",
        &format!(
            "[odd]\ntype = combine\nupstreams = named={}\n",
            cloud.display()
        ),
    );
    let more = "encrypted = false\nrclone_config = \"~/rclone/other.conf\"\n";
    let (whole, first) = storage_table(&fx, "whole", "odd:", more);
    let (part, second) = storage_table(&fx, "part", "odd:named/part", more);
    fx.mkdir("cloud/part");
    fx.config(&format!("{first}{second}"));
    let _gateway = fx.gateway(&[whole, part]);

    dav("PUT", whole, "/named/one", "first").is(201);
    dav("PUT", part, "/two", "second").is(201);

    assert_eq!(fx.read("cloud/one"), "first");
    assert_eq!(fx.read("cloud/part/two"), "second");
    assert_eq!(
        dav("GET", whole, "/named/part/two", "").is(200).text(),
        "second"
    );
}

/// VERIFIES services:project-names-compare-loosely
#[test]
#[ignore = "proves that two storage paths that differ in case stay apart; needs the storage services"]
fn storage_path_keeps_its_capitals() {
    let fx = Fixture::new();
    let storage = Storage::new(&fx, "vault");
    fx.config(&storage.table);
    let _gateway = fx.gateway(&[storage.port]);
    dav("PUT", storage.port, "/Notes", "the first").is(201);
    dav("GET", storage.port, "/notes", "").is(404);
    dav("PUT", storage.port, "/notes", "the second").is(201);
    for (path, text) in [("/Notes", "the first"), ("/notes", "the second")] {
        let reply = dav("GET", storage.port, path, "").is(200);
        assert_eq!(reply.text(), text, "{path}");
    }
}

/// VERIFIES storage:storage-secrets-stay-on-the-host
#[test]
fn storage_secrets_stay_on_the_host() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    let storage = Storage::new(&fx, "nextcloud");
    let (_, other) = storage_table(
        &fx,
        "other",
        "vault:",
        "rclone_config = \"~/keys/other.conf\"\n",
    );
    fx.write("~/keys/other.conf", &fx.read(RCLONE));
    fx.write("~/keys/open", "open\n");
    let check = stops_in_a_folder_of_the_host();
    let grep = format!("{check}; grep -rqs 'type = crypt' ~ /tmp /run");
    let search = [
        "test ! -e ~/.config/rclone/rclone.conf",
        "grep -q . ~/.config/rclone/rclone.conf",
        "grep -q . ~/keys/other.conf",
        "grep -q open ~/keys/open",
        &grep,
        &check,
    ];

    fx.config(&format!("{}{other}", storage.table));
    assert_eq!(
        fx.can(&project, &search),
        [true, false, false, false, false, true]
    );

    // Another list opens the folders.
    fx.config(&format!(
        "[jail]\nshow = [\"~/keys/\", \"~/.config/rclone/\"]\n{}{other}",
        storage.table
    ));
    assert_eq!(
        fx.can(&project, &search)[1..],
        [false, false, true, false, true]
    );

    // A process of the host replaces the files during a session.
    let mut session = fx.session(&project);
    for file in [RCLONE, "~/keys/other.conf"] {
        fx.replace(file, &fx.read(file));
    }
    fx.follow(&project, &mut session);
    for file in [RCLONE, "~/keys/other.conf"] {
        assert!(session.can(&format!("test ! -e {file}")), "{file}");
    }
}

/// VERIFIES storage:remote-is-encrypted
#[test]
#[ignore = "proves that a remote with weak encryption stops the start; needs the encryption check of the storage services"]
fn remote_with_a_part_missing_is_not_encrypted() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    let storage = Storage::new(&fx, "vault");
    let whole = fx.read(RCLONE);
    let without_salt: String = whole
        .lines()
        .filter(|line| !line.starts_with("password2"))
        .fold(String::new(), |text, line| text + line + "\n");
    // The words of the message, each as a word of a person or as the setting.
    let salt = ["salt", "password2"];
    let folders = ["folder name", "directory_name_encryption"];
    let names = ["file name", "filename_encryption"];
    let content = ["content", "no_data_encryption"];
    let says = |text: &str, words: [&str; 2]| words.iter().any(|word| text.contains(word));
    for (file, parts) in [
        (without_salt.clone(), vec![salt]),
        (
            format!("{without_salt}directory_name_encryption = false\n"),
            vec![salt, folders],
        ),
        (
            format!("{whole}directory_name_encryption = false\n"),
            vec![folders],
        ),
        (format!("{whole}filename_encryption = off\n"), vec![names]),
        (
            format!("{whole}filename_encryption = obfuscate\n"),
            vec![names],
        ),
        (format!("{whole}no_data_encryption = true\n"), vec![content]),
    ] {
        fx.write(RCLONE, &file);
        fx.config(&storage.table);
        let outcome = fx.ab(&["doctor", "storage"]).go().exits(78);
        let text = format!("{}{}", outcome.stdout, outcome.stderr);
        for part in &parts {
            assert!(says(&text, *part), "no {part:?} in {text}");
        }
        outcome.says(&["services.vault.encrypted", "unreadable"]);
        let outcome = fx.jail(&project, RUNS).go().exits(78).never_says(&[RAN]);
        outcome.stderr_says(&["services.vault.encrypted"]);

        fx.config(&format!("{}encrypted = false\n", storage.table));
        fx.jail(&project, RUNS).go().exits(0).says(&[RAN]);
        let text = storage_check(&fx, "storage-encrypted").to_string();
        for part in parts.iter().filter(|part| **part != content) {
            assert!(!says(&text, *part), "{part:?} is in {text}");
        }
    }

    // The values that rclone takes by itself, written out.
    let more = "filename_encryption = standard\ndirectory_name_encryption = true\nno_data_encryption = false\n";
    fx.write(RCLONE, &format!("{whole}{more}"));
    fx.config(&storage.table);
    assert_eq!(
        storage_check(&fx, "storage-encrypted")["status"],
        "pass",
        "the values that rclone takes by itself"
    );

    // A remote of another type does not count, also in front of the right one.
    fx.write(
        RCLONE,
        &format!("{whole}\n[front]\ntype = alias\nremote = vault:\n"),
    );
    let (_, table) = storage_table(&fx, "front", "front:", "");
    fx.config(&table);
    fx.ab(&["doctor", "storage"])
        .go()
        .exits(78)
        .says(&["services.front.encrypted"]);

    // The program cannot read the configuration of rclone.
    fx.config(&storage.table);
    let file = fx.path(RCLONE);
    fs::remove_file(&file).expect("the file goes");
    let check = storage_check(&fx, "storage-encrypted");
    assert_eq!(check["status"], "fail", "{check}");
    assert!(check.to_string().contains("rclone.conf"), "{check}");
}

/// VERIFIES storage:remote-is-encrypted
#[test]
#[ignore = "proves that a remote with no encryption stops the start; needs the encryption check of the storage services"]
fn remote_is_encrypted() {
    let fx = Fixture::new();
    let storage = Storage::new(&fx, "vault");
    fx.write(
        "~/plain.conf",
        "[plain]\ntype = local\n[around]\ntype = alias\nremote = plain:/tmp\n",
    );
    let project = fx.repository("~/Projects/foo");

    for remote in ["plain:", "around:"] {
        let config = "rclone_config = \"~/plain.conf\"\n";
        let (_, table) = storage_table(&fx, "open", remote, config);
        fx.config(&table);
        fx.ab(&["doctor", "storage"])
            .go()
            .exits(78)
            .says(&["services.open.encrypted"]);
        fx.jail(&project, RUNS)
            .go()
            .exits(78)
            .stderr_says(&["services.open.encrypted"])
            .never_says(&[RAN]);
        fx.config(&format!("{table}encrypted = false\n"));
        fx.jail(&project, "echo ran").go().exits(0).says(&["ran\n"]);
    }

    fx.config(&storage.table);
    let _gateway = fx.gateway(&[storage.port]);
    fx.ab(&["doctor", "storage"]).go().exits(0);
}

/// VERIFIES storage:delete-is-refused-by-default
#[test]
#[ignore = "proves that a session writes files and deletes none; needs the storage services and git-annex through the gateway"]
fn delete_is_refused_by_default() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/photos");
    let storage = Storage::new(&fx, "vault");
    let port = storage.port;
    let configure = |more: &str| {
        fx.config(&format!(
            "[projects.\"~/Projects/photos\"]\nlarge_files = {{ tool = \"git-annex\", storage = \"vault\" }}\n{}{more}",
            storage.table
        ))
    };
    // git-annex deletes a test file while the user makes the remote.
    configure("allow.delete = true\n");
    fx.setup();
    {
        let _gateway = fx.gateway(&[port]);
        annex_remote(&fx, &project, port);
    }
    configure("");
    let host = format!("127.0.0.2:{port}");
    let move_to = |from: &str, to: &str| {
        let target = format!("http://{host}{to}");
        let login = (
            "authorization",
            "Basic YWdlbnRzLWJ1bmtlcjphZ2VudHMtYnVua2Vy",
        );
        let headers = [login, ("destination", target.as_str()), ("overwrite", "T")];
        send("MOVE", port, from, &headers, "").status
    };
    {
        let _gateway = fx.gateway(&[port]);
        dav("PUT", port, "/one", "first").is(201);
        assert!(dav("PUT", port, "/one", "second").status < 300);
        dav("PUT", port, "/two", "third").is(201);
        assert!(move_to("/two", "/one") < 300, "a move failed");
        assert_eq!(dav("GET", port, "/one", "").is(200).text(), "third");

        dav("DELETE", port, "/one", "")
            .is(403)
            .says(&["services.vault.allow.delete"]);
        dav("GET", port, "/one", "").is(200);

        // A real tool stores a file, and cannot remove it.
        let add = "echo big > big; git annex add --quiet big && git annex copy --quiet big --to st";
        fx.jail(&project, add).go().exits(0);
        let files = storage.files();
        let drop = fx.jail(&project, "git annex drop big --from st").go();
        assert_ne!(drop.code, 0, "{drop:#?}");
        assert_eq!(storage.files(), files);
    }

    configure("allow.delete = true\n");
    {
        let _gateway = fx.gateway(&[port]);
        assert!(dav("DELETE", port, "/one", "").status < 300);
        dav("GET", port, "/one", "").is(404);
    }

    configure("allow.write = false\n");
    let _gateway = fx.gateway(&[port]);
    dav("PUT", port, "/three", "text")
        .is(403)
        .says(&["services.vault.allow.write"]);
    dav("GET", port, "/three", "").is(404);
}

/// VERIFIES storage:delete-hides-where-the-storage-can
#[test]
#[ignore = "proves that an allowed delete keeps a hidden copy; needs the storage services and their checks in `doctor`"]
fn delete_hides_where_the_storage_can() {
    let fx = Fixture::new();
    let b2 = B2::start();
    b2.configure(&fx);
    let more = "encrypted = false\nallow.delete = true\n";
    let (port, table) = storage_table(&fx, "cloud", "cloud:bucket", more);
    let store_and_delete = |name: &str| {
        dav("PUT", port, name, "the text").is(201);
        assert_eq!(b2.versions(&name[1..]), [Some(b"the text".to_vec())]);
        let status = dav("DELETE", port, name, "").status;
        assert!(status < 300, "the delete failed with {status}");
        let list = dav("PROPFIND", port, "/", "").is(207).text();
        assert!(!list.contains(name), "{list}");
        dav("GET", port, name, "").is(404);
    };

    fx.config(&table);
    {
        let _gateway = fx.gateway(&[port]);
        store_and_delete("/hidden");
    }
    assert_eq!(b2.versions("hidden"), [Some(b"the text".to_vec()), None]);

    fx.config(&format!("{table}permanent_delete = true\n"));
    {
        let _gateway = fx.gateway(&[port]);
        store_and_delete("/gone");
    }
    assert_eq!(b2.versions("gone"), []);

    // The user told rclone to delete for good, which only one key allows.
    let file = fx.read(RCLONE);
    for (hard, permanent, status) in [
        ("", "", "pass"),
        ("hard_delete = false\n", "", "pass"),
        ("hard_delete = true\n", "", "fail"),
        ("hard_delete = true\n", "permanent_delete = false\n", "fail"),
        ("hard_delete = true\n", "permanent_delete = true\n", "pass"),
    ] {
        fx.write(RCLONE, &format!("{file}{hard}"));
        fx.config(&format!("{table}{permanent}"));
        let check = storage_check(&fx, "storage-delete-hides");
        assert_eq!(check["status"], status, "{hard}{permanent}: {check}");
        if status == "fail" {
            let text = check.to_string();
            assert!(text.contains("hard_delete"), "{text}");
            assert!(text.contains("permanent_delete"), "{text}");
        }
    }
}

/// VERIFIES storage:permissions-cover-a-whole-remote
#[test]
#[ignore = "proves that a storage service takes no permission for a project; needs the storage services"]
fn permissions_cover_a_whole_remote() {
    let fx = Fixture::new();
    let storage = Storage::new(&fx, "nextcloud");
    fx.config(&format!(
        "{}[services.nextcloud.projects.\"a\"]\nallow.delete = true\n",
        storage.table
    ));

    fx.ab(&["doctor", "config"]).go().exits(78).says(&[
        "services.nextcloud.projects",
        "no projects",
        "one remote",
    ]);

    fx.config(&storage.table);
    let _gateway = fx.gateway(&[storage.port]);
    fx.ab(&["config", "list"]).go().exits(0);
    for path in ["/a", "/b"] {
        dav("PUT", storage.port, path, "text").is(201);
        dav("DELETE", storage.port, path, "").is(403);
    }
}

/// VERIFIES storage:write-is-stored-before-the-answer
#[test]
#[ignore = "proves that a good answer means a stored file and no copy stays; needs the storage services"]
fn write_is_stored_before_the_answer() {
    const MARK: &str = "the-text-of-the-upload ";
    let fx = Fixture::new();
    let temporary = fx.mkdir("tmp");
    let cloud = fx.mkdir("cloud");
    // The service stops in the middle of each upload.
    let broken = Server::start_with_limit(100_000, |seen| match seen.method.as_str() {
        "PUT" => Answer::HangUp,
        "PROPFIND" => Answer::text(404, "nothing here"),
        _ => Answer::text(201, ""),
    });
    fx.write(
        RCLONE,
        &format!(
            "[good]\ntype = local\n[bad]\ntype = webdav\nurl = {}\nvendor = other\n",
            broken.url
        ),
    );
    let more = "encrypted = false\n";
    let (good, first) = storage_table(&fx, "good", &format!("good:{}", cloud.display()), more);
    let (bad, second) = storage_table(&fx, "bad", "bad:", more);
    fx.config(&format!("{first}{second}"));
    let start = fx.ab(&["gateway", "run"]).env("TMPDIR", &temporary);
    let mut gateway = fx.gateway_with(start, &[good, bad]);
    let body = MARK.repeat(200_000);

    dav("PUT", good, "/file", body.clone()).is(201);
    // No wait: the whole file is there when the answer is.
    assert!(fx.read(cloud.join("file")) == body, "the file is not whole");
    // The way back leaves no copy either.
    let back = dav("GET", good, "/file", "").is(200).text();
    assert!(back == body, "another text comes back");

    let status = dav("PUT", bad, "/file", body).status;

    assert!((400..600).contains(&status), "the status is {status}");
    assert!(
        broken.lines().contains(&"PUT /file".to_owned()),
        "{:?}",
        broken.lines()
    );
    fs::remove_file(cloud.join("file")).expect("the file");
    until(LIMIT, "no copy is left on the host", || {
        let left = files_under(&fx.root).into_iter().find(|file| {
            let bytes = fs::read(file).unwrap_or_default();
            bytes
                .windows(MARK.len())
                .any(|part| part == MARK.as_bytes())
        });
        left.is_none().then_some(())
    });
    assert!(gateway.process.ended().is_none(), "the gateway ended");
}
