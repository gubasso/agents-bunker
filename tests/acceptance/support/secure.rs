//! A storage host: an HTTPS server with a certificate that a test makes.

use std::path::PathBuf;
use std::process::Stdio;

use serde_json::Value;

use super::Fixture;
use super::process::{LIMIT, Running, until};

/// Answers each path that starts with `/file` with the file `body`, refuses those of
/// `REFUSES`, sends half of the file for each other path, and writes the headers of
/// each request to the file `seen`. The file `clients` gets one line for each
/// connection: `refused` where TLS failed, or `taken`. The file `arrived` gets a line
/// for each one that is `taken`, with the number of the first bytes after TLS.
const SERVER: &str = r#"
import http.server, json, os, ssl

body = open("body", "rb").read()
REFUSES = {"unknown": 401, "closed": 403, "missing": 404}

class Handler(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        with open("seen", "a") as seen:
            seen.write(json.dumps([self.path, self.headers.items()]) + "\n")
        status = REFUSES.get(self.path.split("/")[1])
        if status:
            return self.send_error(status)
        self.send_response(200)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body if self.path.startswith("/file") else body[: len(body) // 2])

    do_POST = do_GET

    def handle(self):
        try:
            count = len(self.rfile.peek(1))
        except OSError:
            count = 0
        note("arrived", str(count))
        super().handle()

    def log_message(self, *_):
        pass

def note(name, word):
    with open(name, "a") as record:
        record.write(word + "\n")

class Secure(http.server.ThreadingHTTPServer):
    def get_request(self):
        client, address = self.socket.accept()
        client.settimeout(10)
        try:
            client = context.wrap_socket(client, server_side=True)
        except OSError:
            note("clients", "refused")
            client.close()
            raise
        note("clients", "taken")
        return client, address

context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
context.load_cert_chain("cert.pem", "key.pem")
server = Secure(("127.0.0.1", 0), Handler)
with open("new", "w") as port:
    port.write(str(server.server_port))
os.rename("new", "port")
server.serve_forever()
"#;

/// A server at `https://localhost`, which is another host than the `127.0.0.1` of
/// the fake services. It ends with the test.
pub struct StorageHost {
    pub url: String,
    /// The certificate of the authority that a client must trust.
    pub authority: PathBuf,
    folder: PathBuf,
    _process: Running,
}

impl StorageHost {
    pub fn start(fx: &Fixture, body: &str) -> Self {
        Self::with_name(fx, body, "localhost")
    }

    /// Does the same with a certificate for another name than the one of `url`.
    pub fn with_name(fx: &Fixture, body: &str, name: &str) -> Self {
        // Each server has a folder and an authority of its own.
        let number = (1..=9)
            .find(|number| !fx.exists(format!("storage-{number}")))
            .expect("a free number");
        let folder = fx.mkdir(format!("storage-{number}"));
        fx.write(folder.join("body"), body);
        for record in ["seen", "clients", "arrived"] {
            fx.write(folder.join(record), "");
        }
        let make = |key: &str, cert: &str, name: &str, rest: &str| {
            let line = format!(
                "openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:prime256v1 -noenc \
                 -days 2 -keyout {key} -out {cert} -subj /CN={name} {rest}"
            );
            let words: Vec<&str> = line.split_whitespace().collect();
            fx.start(&words).dir(&folder).go().exits(0);
        };
        make(
            "authority.key",
            "authority.pem",
            &format!("Tests-{number}"),
            "-addext keyUsage=critical,keyCertSign",
        );
        make(
            "key.pem",
            "cert.pem",
            name,
            &format!(
                "-CA authority.pem -CAkey authority.key -addext subjectAltName=DNS:{name} \
                 -addext basicConstraints=critical,CA:FALSE"
            ),
        );
        let child = fx
            .start(&["python3", "-c", SERVER])
            .dir(&folder)
            .command()
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("python3 starts");
        let mut process = Running(child);
        let port = until(LIMIT, "the storage host listens", || {
            assert!(process.ended().is_none(), "the storage host ended");
            std::fs::read_to_string(folder.join("port")).ok()
        });
        Self {
            url: format!("https://localhost:{port}"),
            authority: folder.join("authority.pem"),
            folder,
            _process: process,
        }
    }

    /// Waits until a client came, and requires that no byte arrived after TLS, from
    /// this one or another one.
    #[track_caller]
    pub fn got_nothing(&self) {
        let read = |name: &str| std::fs::read_to_string(self.folder.join(name)).expect("a record");
        let arrived = until(LIMIT, "the end of each client", || {
            let clients = read("clients");
            let taken = clients.lines().filter(|line| *line == "taken").count();
            let arrived = read("arrived");
            (!clients.is_empty() && arrived.lines().count() == taken).then_some(arrived)
        });
        assert!(arrived.lines().all(|line| line == "0"), "bytes: {arrived}");
    }

    /// The path of each request so far, with all its headers as one text.
    pub fn seen(&self) -> Vec<(String, String)> {
        let text = std::fs::read_to_string(self.folder.join("seen")).expect("the record");
        text.lines()
            .map(|line| {
                let request: Value = serde_json::from_str(line).expect("a request");
                let path = request[0].as_str().expect("a path").to_owned();
                (path, request[1].to_string())
            })
            .collect()
    }
}
