//! STRATZ client with pacing, and plain downloads of public data. The token is only ever sent to api.stratz.com.
use serde_json::{json, Value};
use std::time::Duration;
use tokio::{sync::Mutex, time::{sleep_until, sleep, Instant}};

const GAP: Duration = Duration::from_millis(500); // max ~120 calls a minute; a free token allows 150

pub struct Client { http: reqwest::Client, next: Mutex<Instant> }

pub enum Error { BadToken, Other(String) }
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self { Error::BadToken => write!(f, "STRATZ didn't accept that token."), Error::Other(m) => write!(f, "{m}") }
    }
}

impl Client {
    pub fn new() -> Self {
        let http = reqwest::Client::builder().user_agent("STRATZ_API").timeout(Duration::from_secs(40)).build().expect("HTTP client");
        Self { http, next: Mutex::new(Instant::now()) }
    }
    async fn once(&self, token: &str, query: &str) -> Result<Value, (Error, Duration)> {
        let at = { let mut n = self.next.lock().await; let at = (*n).max(Instant::now()); *n = at + GAP; at };
        sleep_until(at).await;
        let short = Duration::from_secs(3);
        let r = self.http.post("https://api.stratz.com/graphql").bearer_auth(token).json(&json!({ "query": query })).send().await
            .map_err(|_| (Error::Other("Couldn't reach STRATZ. Check your internet connection.".into()), short))?;
        match r.status().as_u16() {
            401 | 403 => return Err((Error::BadToken, Duration::ZERO)),
            429 => return Err((Error::Other("STRATZ rate limit reached. The download continues within the hour.".into()), Duration::from_secs(30))),
            _ => {}
        }
        let code = r.status();
        let mut j: Value = r.json().await.map_err(|_| (Error::Other(format!("STRATZ sent an unreadable answer (HTTP {code}).")), short))?;
        if j["errors"].is_null() && j["data"].is_object() { return Ok(j["data"].take()) }
        Err((Error::Other(j["errors"][0]["message"].as_str().unwrap_or("STRATZ returned an error.").to_string()), short))
    }
    /// Public data from another site, without the token.
    pub async fn public(&self, url: &str, params: &[(&str, &str)]) -> Option<Value> {
        self.http.get(reqwest::Url::parse_with_params(url, params).ok()?).header("user-agent", "dota-counter-build").send().await.ok()?.error_for_status().ok()?.json().await.ok()
    }
    pub async fn query(&self, token: &str, query: &str) -> Result<Value, Error> {
        for _ in 0..2 {
            match self.once(token, query).await {
                Ok(v) => return Ok(v),
                Err((Error::BadToken, _)) => return Err(Error::BadToken),
                Err((_, wait)) => sleep(wait).await,
            }
        }
        self.once(token, query).await.map_err(|e| e.0)
    }
}
