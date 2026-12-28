//! A service that gives tokens: by a signed request, or for the current token.

use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use jsonwebtoken::{Algorithm, DecodingKey, Validation};
use serde_json::{Value, json};

use super::Fixture;
use super::forge::carries;
use super::http::{Answer, Seen, Server};

/// The time for which a service still takes a token after it gave the next one.
const GRACE: Duration = Duration::from_secs(2);

/// Makes the key of an app, and returns its path with the public key.
pub fn app_key(fx: &Fixture) -> (String, String) {
    let path = fx.path("secrets/key.pem");
    fx.mkdir("secrets");
    let file = path.to_str().unwrap();
    let make = [
        "-q", "-t", "rsa", "-b", "2048", "-m", "PEM", "-N", "", "-f", file,
    ];
    fx.start(&[&["ssh-keygen"], &make[..]].concat())
        .go()
        .exits(0);
    // The last line can be too short for a search.
    for line in fx.read(&path).lines().filter(|line| line.len() > 40) {
        fx.guard(line);
    }
    let show = ["ssh-keygen", "-e", "-m", "PKCS8", "-f", file];
    let public = fx.start(&show).go().exits(0).stdout;
    (file.to_owned(), public)
}

/// The state of the service. `next` holds the tokens that nobody got yet.
#[derive(Default)]
struct Tokens {
    next: Vec<String>,
    live: Vec<(String, Instant)>,
    lifetime: Duration,
    broken: bool,
    public: String,
}

/// The rest of the API answers with 401 to each token that is not valid.
#[derive(Clone)]
pub struct Issuer {
    pub server: Server,
    tokens: Arc<Mutex<Tokens>>,
}

/// The issuer of a signed request, which the user gives.
pub const APP: &str = "app-7";

impl Issuer {
    pub fn start(fx: &Fixture, lifetime: Duration) -> Self {
        let tokens = Arc::new(Mutex::new(Tokens {
            next: (0..40).map(|_| fx.secret("issued")).collect(),
            lifetime,
            ..Tokens::default()
        }));
        let kept = Arc::clone(&tokens);
        let server = Server::start(move |seen| kept.lock().expect("the tokens").answer(seen));
        Self { server, tokens }
    }

    /// Accepts a token that the user made.
    pub fn accept(&self, token: &str) {
        let end = Instant::now() + Duration::from_hours(1);
        self.with(|tokens| tokens.live.push((token.to_owned(), end)));
    }

    /// Makes the key of an app, and returns its path.
    pub fn app_key(&self, fx: &Fixture) -> String {
        let (path, public) = app_key(fx);
        self.with(|tokens| tokens.public = public);
        path
    }

    /// Makes each later request for a token fail, or not.
    pub fn broken(&self, broken: bool) {
        self.with(|tokens| tokens.broken = broken);
    }

    /// The requests for a token so far.
    pub fn requests(&self) -> usize {
        let lines = self.server.lines();
        lines
            .iter()
            .filter(|line| line.starts_with("POST "))
            .count()
    }

    fn with(&self, change: impl FnOnce(&mut Tokens)) {
        change(&mut self.tokens.lock().expect("the tokens"));
    }
}

impl Tokens {
    fn answer(&mut self, seen: &Seen) -> Answer {
        let now = Instant::now();
        self.live.retain(|(_, end)| *end > now);
        let current = self.live.iter().position(|(token, _)| carries(seen, token));
        let refused = |why: &str| Answer::json(401, &json!({ "message": why }));
        match (seen.method.as_str(), seen.path.as_str()) {
            ("POST", "/exchange" | "/rotate") if self.broken => Answer::text(500, "broken"),
            ("POST", "/exchange") => match self.signed(seen) {
                Ok(()) => self.give(now),
                Err(why) => refused(&why),
            },
            ("POST", "/rotate") => match current {
                Some(index) => {
                    self.live[index].1 = now + GRACE;
                    self.give(now)
                }
                None => refused("no valid token"),
            },
            _ if current.is_some() => Answer::json(200, &json!({ "login": "ada" })),
            _ => refused("no valid token"),
        }
    }

    fn give(&mut self, now: Instant) -> Answer {
        let token = self.next.pop().expect("a token is left");
        self.live.push((token.clone(), now + self.lifetime));
        Answer::json(
            201,
            &json!({ "token": token, "expires_at": moment_after(self.lifetime) }),
        )
    }

    /// Checks the signed request as the service does.
    fn signed(&self, seen: &Seen) -> Result<(), String> {
        check_signed(seen, &self.public, APP)
    }
}

/// Requires a signature with the key of the user, the issuer, and an end in at
/// most ten minutes, which is what GitHub accepts.
pub fn check_signed(seen: &Seen, public: &str, issuer: &str) -> Result<(), String> {
    let header = seen.header("authorization");
    let token = header.strip_prefix("Bearer ").ok_or("no bearer token")?;
    let key = DecodingKey::from_rsa_pem(public.as_bytes()).map_err(|why| why.to_string())?;
    let mut rules = Validation::new(Algorithm::RS256);
    rules.set_issuer(&[issuer]);
    rules.set_required_spec_claims(&["exp", "iss"]);
    let claims = jsonwebtoken::decode::<Value>(token, &key, &rules)
        .map_err(|why| why.to_string())?
        .claims;
    let number = |key: &str| claims[key].as_u64().ok_or_else(|| format!("no {key}"));
    if number("exp")? > number("iat")? + 600 + 60 {
        return Err("the end is too far away".to_owned());
    }
    Ok(())
}

/// The moment after a time, in the form `2026-01-31T12:00:00Z`.
pub fn moment_after(time: Duration) -> String {
    let from_now = format!("+{} seconds", time.as_secs());
    let output = Command::new("date")
        .args(["-u", "-d", &from_now, "+%Y-%m-%dT%H:%M:%SZ"])
        .output()
        .expect("date starts");
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout)
        .expect("a text")
        .trim()
        .to_owned()
}
