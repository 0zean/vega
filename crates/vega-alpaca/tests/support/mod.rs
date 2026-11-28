//! An in-memory Alpaca server for the REST client's tests.
//!
//! It implements [`Transport`], answers each path from a script, and records
//! every request with the virtual time it arrived. It answers at once, so on
//! Tokio's paused clock the only time that passes is the client's own
//! waiting: backoff and rate limiting.

#![allow(dead_code)]

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::time::Instant;
use url::Url;
use vega_alpaca::http::{HttpRequest, HttpResponse, Transport, TransportError};
use vega_alpaca::{Credentials, RestClient, RestConfig};
use vega_domain::{NaiveDate, Symbol};

/// What the server does with one request.
#[derive(Debug, Clone)]
pub enum Reply {
    Respond(HttpResponse),
    /// No response: as if the connection dropped.
    Drop,
}

pub fn ok(body: impl Into<String>) -> Reply {
    status(200, body)
}

pub fn status(code: u16, body: impl Into<String>) -> Reply {
    Reply::Respond(HttpResponse {
        status: code,
        body: body.into(),
    })
}

/// A request as the server saw it.
#[derive(Debug, Clone)]
pub struct Received {
    /// Virtual time since the server was created.
    pub at: Duration,
    pub request: HttpRequest,
}

impl Received {
    pub fn path(&self) -> &str {
        self.request.url.path()
    }

    /// The decoded value of query parameter `name`.
    pub fn query(&self, name: &str) -> Option<String> {
        self.request
            .url
            .query_pairs()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.into_owned())
    }
}

#[derive(Default)]
struct State {
    /// Replies per path, used in order; the last one repeats.
    scripts: HashMap<String, VecDeque<Reply>>,
    received: Vec<Received>,
}

#[derive(Clone)]
pub struct MockServer {
    start: Instant,
    state: Arc<Mutex<State>>,
}

impl MockServer {
    pub fn new() -> Self {
        Self {
            start: Instant::now(),
            state: Arc::default(),
        }
    }

    /// Answers requests for `path` with `replies` in turn, then keeps
    /// repeating the last. A path with no script gets a 404.
    pub fn script(&self, path: &str, replies: impl IntoIterator<Item = Reply>) {
        let replies: VecDeque<Reply> = replies.into_iter().collect();
        assert!(!replies.is_empty(), "a script needs at least one reply");
        self.state
            .lock()
            .unwrap()
            .scripts
            .insert(path.to_string(), replies);
    }

    pub fn received(&self) -> Vec<Received> {
        self.state.lock().unwrap().received.clone()
    }
}

impl Transport for MockServer {
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse, TransportError> {
        let mut state = self.state.lock().unwrap();
        let path = request.url.path().to_string();
        state.received.push(Received {
            at: self.start.elapsed(),
            request,
        });
        let reply = match state.scripts.get_mut(&path) {
            None => status(404, r#"{"code":40410000,"message":"not found"}"#),
            Some(script) if script.len() > 1 => script.pop_front().unwrap(),
            Some(script) => script.front().unwrap().clone(),
        };
        match reply {
            Reply::Respond(response) => Ok(response),
            Reply::Drop => Err(TransportError("connection reset by peer".to_string())),
        }
    }
}

// Shared by the M1-02 test binaries.

pub const KEY_ID: &str = "PKTEST7Q2M4V9X1Z3B5N";
pub const SECRET_KEY: &str = "tEsTsEcReT9f8e7d6c5b4a3F2E1D0C9B8A7f6e5d";

pub const ACCOUNT: &str = include_str!("../../../../fixtures/alpaca/account.json");
pub const EDGE_CASES: &str = include_str!("../../../../fixtures/alpaca/snapshots_edge_cases.json");
pub const CONTRACTS: &str = include_str!("../../../../fixtures/alpaca/contracts_page.json");

pub const CHAIN_PATH: &str = "/v1beta1/options/snapshots/UVXY";
pub const CONTRACTS_PATH: &str = "/v2/options/contracts";
pub const ACCOUNT_PATH: &str = "/v2/account";

pub fn config() -> RestConfig {
    RestConfig::new(
        Url::parse("http://data.mock").unwrap(),
        Url::parse("http://trading.mock").unwrap(),
    )
}

pub fn client(server: &MockServer) -> RestClient<MockServer> {
    RestClient::new(
        server.clone(),
        Credentials::new(KEY_ID, SECRET_KEY),
        config(),
    )
}

pub fn uvxy() -> Symbol {
    Symbol::parse("UVXY").unwrap()
}

pub fn date(y: i32, m: u32, d: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(y, m, d).unwrap()
}

/// A snapshots page holding `symbols`, each with a plain two-sided quote.
pub fn snapshots_page(symbols: &[&str], next: Option<&str>) -> String {
    let snapshots: serde_json::Map<String, serde_json::Value> = symbols
        .iter()
        .map(|s| {
            let quote = serde_json::json!({
                "latestQuote": { "bp": 1.1, "ap": 1.2, "t": "2026-11-27T20:59:59Z" }
            });
            (s.to_string(), quote)
        })
        .collect();
    serde_json::json!({ "snapshots": snapshots, "next_page_token": next }).to_string()
}
