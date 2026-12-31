//! A storage host: an HTTPS server with a certificate that a test makes.

use std::path::PathBuf;
use std::process::Stdio;

use serde_json::Value;

use super::Fixture;
use super::process::{LIMIT, Running, until};

/// Answers each path that starts with `/file` with the file `body`, refuses those of
/// `REFUSES`, sends half of the file for each other path, and writes the headers of
/// each request to the file `seen`.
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

    def log_message(self, *_):
        pass

server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
context.load_cert_chain("cert.pem", "key.pem")
server.socket = context.wrap_socket(server.socket, server_side=True)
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
    seen: PathBuf,
    _process: Running,
}

impl StorageHost {
    pub fn start(fx: &Fixture, body: &str) -> Self {
        let folder = fx.mkdir("storage-host");
        fx.write(folder.join("body"), body);
        fx.write(folder.join("seen"), "");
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
            "Tests",
            "-addext keyUsage=critical,keyCertSign",
        );
        make(
            "key.pem",
            "cert.pem",
            "localhost",
            "-CA authority.pem -CAkey authority.key -addext subjectAltName=DNS:localhost \
             -addext basicConstraints=critical,CA:FALSE",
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
            seen: folder.join("seen"),
            _process: process,
        }
    }

    /// The path of each request so far, with all its headers as one text.
    pub fn seen(&self) -> Vec<(String, String)> {
        let text = std::fs::read_to_string(&self.seen).expect("the record");
        text.lines()
            .map(|line| {
                let request: Value = serde_json::from_str(line).expect("a request");
                let path = request[0].as_str().expect("a path").to_owned();
                (path, request[1].to_string())
            })
            .collect()
    }
}
