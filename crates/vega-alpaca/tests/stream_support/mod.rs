//! A mock Alpaca option stream for the quote stream's tests.
//!
//! It implements [`Connector`]: each connection is a real websocket
//! (tokio-tungstenite on both ends) over an in-memory pipe, served from a
//! script. Nothing waits on the operating system, so on Tokio's paused clock
//! the only time that passes is the client's own backoff.

#![allow(dead_code)]

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use rmpv::Value;
use tokio::io::DuplexStream;
use tokio::sync::Notify;
use tokio::time::Instant;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Message;
use vega_alpaca::stream::{ConnectError, Connector};
use vega_domain::Timestamp;

pub const KEY_ID: &str = "PKTEST7Q2M4V9X1Z3B5N";
pub const SECRET_KEY: &str = "tEsTsEcReT9f8e7d6c5b4a3F2E1D0C9B8A7f6e5d";

/// How the server answers the auth message.
#[derive(Debug, Clone)]
pub enum Auth {
    Accept,
    Reject { code: i64, msg: &'static str },
}

/// What the server does once it has sent its frames.
#[derive(Debug, Clone, Copy)]
pub enum End {
    /// Drops the socket without a closing handshake.
    Drop,
    /// Keeps reading, and recording, until the client goes.
    Hold,
}

/// One connection attempt.
#[derive(Debug, Clone)]
pub enum Script {
    /// The connection cannot be opened.
    Refuse,
    Session {
        auth: Auth,
        /// Sent after the subscription is confirmed.
        frames: Vec<Message>,
        end: End,
    },
}

impl Script {
    pub fn serve(frames: Vec<Message>, end: End) -> Self {
        Self::Session {
            auth: Auth::Accept,
            frames,
            end,
        }
    }

    pub fn reject(code: i64, msg: &'static str) -> Self {
        Self::Session {
            auth: Auth::Reject { code, msg },
            frames: Vec::new(),
            end: End::Drop,
        }
    }
}

/// A frame the client sent.
#[derive(Debug, Clone, PartialEq)]
pub enum ClientFrame {
    Binary(Value),
    Text(String),
}

#[derive(Debug, Clone, Default)]
pub struct Connection {
    pub at: Duration,
    pub frames: Vec<ClientFrame>,
}

#[derive(Debug, Default)]
pub struct Log {
    /// Every connection attempt, refused ones included.
    pub attempts: Vec<Duration>,
    /// Connections that opened a websocket.
    pub connections: Vec<Connection>,
}

#[derive(Clone)]
pub struct MockStream {
    start: Instant,
    scripts: Arc<Mutex<VecDeque<Script>>>,
    log: Arc<Mutex<Log>>,
    changed: Arc<Notify>,
}

impl MockStream {
    /// Connections follow `scripts` in turn; once they run out, each new
    /// connection is accepted and held open with nothing to send.
    pub fn new(scripts: impl IntoIterator<Item = Script>) -> Self {
        Self {
            start: Instant::now(),
            scripts: Arc::new(Mutex::new(scripts.into_iter().collect())),
            log: Arc::default(),
            changed: Arc::default(),
        }
    }

    pub fn attempts(&self) -> Vec<Duration> {
        self.log.lock().unwrap().attempts.clone()
    }

    pub fn connections(&self) -> Vec<Connection> {
        self.log.lock().unwrap().connections.clone()
    }

    /// Waits until `condition` holds for the log.
    pub async fn until(&self, condition: impl Fn(&Log) -> bool) {
        loop {
            let changed = self.changed.notified();
            if condition(&self.log.lock().unwrap()) {
                return;
            }
            changed.await;
        }
    }

    fn record(&self, change: impl FnOnce(&mut Log)) {
        change(&mut self.log.lock().unwrap());
        self.changed.notify_waiters();
    }

    async fn serve(self, io: DuplexStream, auth: Auth, frames: Vec<Message>, end: End) {
        let mut socket = tokio_tungstenite::accept_async(io).await.unwrap();
        let index = {
            let mut log = self.log.lock().unwrap();
            log.connections.push(Connection {
                at: self.start.elapsed(),
                frames: Vec::new(),
            });
            log.connections.len() - 1
        };
        self.changed.notify_waiters();

        let _ = socket.send(control("success", "connected")).await;
        if !self.read_one(&mut socket, index).await {
            return;
        }
        match auth {
            Auth::Accept => {
                let _ = socket.send(control("success", "authenticated")).await;
            }
            Auth::Reject { code, msg } => {
                let _ = socket.send(error_frame(code, msg)).await;
                return;
            }
        }
        if !self.read_one(&mut socket, index).await {
            return;
        }
        let _ = socket
            .send(frame(vec![map(&[("T", "subscription".into())])]))
            .await;
        for message in frames {
            if socket.send(message).await.is_err() {
                return;
            }
        }
        if let End::Hold = end {
            while self.read_one(&mut socket, index).await {}
        }
    }

    /// Records the next data frame; false once the client has gone.
    async fn read_one(&self, socket: &mut WebSocketStream<DuplexStream>, index: usize) -> bool {
        loop {
            let frame = match socket.next().await {
                Some(Ok(Message::Binary(bytes))) => {
                    ClientFrame::Binary(rmpv::decode::read_value(&mut &bytes[..]).unwrap())
                }
                Some(Ok(Message::Text(text))) => ClientFrame::Text(text.to_string()),
                Some(Ok(Message::Close(_))) | Some(Err(_)) | None => return false,
                Some(Ok(_)) => continue,
            };
            self.record(|log| log.connections[index].frames.push(frame));
            return true;
        }
    }
}

impl Connector for MockStream {
    type Io = DuplexStream;

    async fn connect(&self) -> Result<WebSocketStream<DuplexStream>, ConnectError> {
        let script = self.scripts.lock().unwrap().pop_front();
        self.record(|log| log.attempts.push(self.start.elapsed()));
        let (auth, frames, end) = match script {
            Some(Script::Refuse) => return Err(ConnectError("connection refused".to_string())),
            Some(Script::Session { auth, frames, end }) => (auth, frames, end),
            None => (Auth::Accept, Vec::new(), End::Hold),
        };
        let (client, server) = tokio::io::duplex(1 << 16);
        tokio::spawn(self.clone().serve(server, auth, frames, end));
        let (socket, _) = tokio_tungstenite::client_async("ws://stream.mock/v1beta1/opra", client)
            .await
            .map_err(|e| ConnectError(e.to_string()))?;
        Ok(socket)
    }
}

// Frame builders.

pub fn map(pairs: &[(&str, Value)]) -> Value {
    Value::Map(
        pairs
            .iter()
            .map(|(k, v)| (Value::from(*k), v.clone()))
            .collect(),
    )
}

pub fn frame(messages: Vec<Value>) -> Message {
    let mut bytes = Vec::new();
    rmpv::encode::write_value(&mut bytes, &Value::Array(messages)).unwrap();
    Message::Binary(bytes.into())
}

pub fn control(kind: &str, msg: &str) -> Message {
    frame(vec![map(&[("T", kind.into()), ("msg", msg.into())])])
}

pub fn error_frame(code: i64, msg: &str) -> Message {
    frame(vec![map(&[
        ("T", "error".into()),
        ("code", code.into()),
        ("msg", msg.into()),
    ])])
}

/// `t` as the msgpack timestamp extension, in its 12-byte form.
pub fn ext_time(at: Timestamp) -> Value {
    let mut bytes = at.timestamp_subsec_nanos().to_be_bytes().to_vec();
    bytes.extend_from_slice(&at.timestamp().to_be_bytes());
    Value::Ext(-1, bytes)
}

/// A quote message with every documented field.
pub fn quote(symbol: &str, bid: f64, ask: f64, t: Value) -> Value {
    map(&[
        ("T", "q".into()),
        ("S", symbol.into()),
        ("t", t),
        ("bx", "C".into()),
        ("bp", bid.into()),
        ("bs", 37.into()),
        ("ax", "N".into()),
        ("ap", ask.into()),
        ("as", 41.into()),
        ("c", "A".into()),
    ])
}

/// `message` with `key` replaced by `new`, or removed when `new` is `None`.
pub fn with(mut message: Value, key: &str, new: Option<Value>) -> Value {
    if let Value::Map(pairs) = &mut message {
        pairs.retain(|(k, _)| k.as_str() != Some(key));
        if let Some(value) = new {
            pairs.push((key.into(), value));
        }
    }
    message
}
