//! Alpaca's real-time option quote stream.
//!
//! One websocket per account, msgpack frames only. The client connects,
//! waits for the welcome, authenticates, subscribes to quotes, then turns
//! every quote message into a [`QuoteUpdate`]. A dropped connection is
//! reopened after a backoff and the same symbols are subscribed again; an
//! error that reconnecting cannot fix (bad keys, a plan without the feed)
//! ends the stream with a typed [`StreamError`].
//!
//! The symbols can change while the stream runs ([`QuoteStream::follow`]):
//! what is no longer wanted is unsubscribed and what is new subscribed, on
//! the connection already open. [`StreamStats::streaming`] says whether a
//! connection is subscribed now.
//!
//! Connections come from a [`Connector`], so tests can serve the protocol
//! over in-memory pipes on Tokio's paused clock while production uses
//! [`WebSocketConnector`].

use std::collections::HashSet;
use std::fmt;
use std::future::Future;
use std::str::FromStr;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use rmpv::Value;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::{mpsc, watch};
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::{HeaderValue, header};
use url::Url;
use vega_app::secrets::Credentials;
use vega_domain::{Decimal, OccSymbol, Quote, QuoteUpdate, Timestamp};

use crate::rest::OptionFeed;

/// Most quote subscriptions Alpaca allows on one connection.
pub const QUOTE_SUBSCRIPTION_LIMIT: usize = 1_000;

/// The production stream for `feed`.
pub fn option_stream_url(feed: OptionFeed) -> Url {
    Url::parse(&format!(
        "wss://stream.data.alpaca.markets/v1beta1/{}",
        feed.as_str()
    ))
    .expect("a valid URL")
}

/// The connection could not be opened.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct ConnectError(pub String);

/// Opens a websocket to the stream.
pub trait Connector: Send + Sync {
    type Io: AsyncRead + AsyncWrite + Unpin + Send + 'static;

    fn connect(
        &self,
    ) -> impl Future<Output = Result<WebSocketStream<Self::Io>, ConnectError>> + Send;
}

/// [`Connector`] over the network.
#[derive(Debug, Clone)]
pub struct WebSocketConnector {
    url: Url,
    msgpack: bool,
}

impl WebSocketConnector {
    /// A connection asking for msgpack frames, as the market-data streams
    /// require.
    pub fn new(url: Url) -> Self {
        Self { url, msgpack: true }
    }

    /// A connection speaking JSON, as the trading stream does.
    pub fn json(url: Url) -> Self {
        Self {
            url,
            msgpack: false,
        }
    }
}

impl Connector for WebSocketConnector {
    type Io = tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>;

    async fn connect(&self) -> Result<WebSocketStream<Self::Io>, ConnectError> {
        let mut request = self
            .url
            .as_str()
            .into_client_request()
            .map_err(|e| ConnectError(e.to_string()))?;
        // The option stream refuses JSON clients (error 412) and names this
        // header as the way to ask for msgpack.
        if self.msgpack {
            request.headers_mut().insert(
                header::CONTENT_TYPE,
                HeaderValue::from_static("application/msgpack"),
            );
        }
        let (socket, _) = tokio_tungstenite::connect_async(request)
            .await
            .map_err(|e| ConnectError(e.to_string()))?;
        Ok(socket)
    }
}

/// How long to wait before reconnecting.
#[derive(Debug, Clone)]
pub struct StreamConfig {
    /// Wait after the first failure, and after losing a connection that
    /// was subscribed; each further failure in a row doubles it.
    pub first_backoff: Duration,
    pub max_backoff: Duration,
}

impl Default for StreamConfig {
    fn default() -> Self {
        Self {
            first_backoff: Duration::from_secs(1),
            max_backoff: Duration::from_secs(30),
        }
    }
}

/// Counters a running stream keeps, readable from any thread.
#[derive(Debug, Default)]
pub struct StreamStats {
    malformed: AtomicU64,
    reconnects: AtomicU64,
    listens: AtomicU64,
    /// Whether a connection is subscribed now.
    streaming: watch::Sender<bool>,
}

impl StreamStats {
    /// Frames or messages skipped because they could not be read.
    pub fn malformed(&self) -> u64 {
        self.malformed.load(Ordering::Relaxed)
    }

    /// Connection attempts after the first.
    pub fn reconnects(&self) -> u64 {
        self.reconnects.load(Ordering::Relaxed)
    }

    /// Times the trade stream has begun listening: once when it first
    /// connects, and again after every reconnect that succeeds. Updates
    /// sent before each of these were not received, so whoever follows the
    /// stream rereads its open orders whenever this moves.
    pub fn listens(&self) -> u64 {
        self.listens.load(Ordering::Relaxed)
    }

    /// Whether the quote stream has a connection that is subscribed: false
    /// until the first one is, and from the moment one is lost until the
    /// next is.
    pub fn streaming(&self) -> bool {
        *self.streaming.borrow()
    }

    /// [`StreamStats::streaming`], to wait on: it changes each time the
    /// stream starts or stops delivering.
    pub fn watch_streaming(&self) -> watch::Receiver<bool> {
        self.streaming.subscribe()
    }

    fn set_streaming(&self, streaming: bool) {
        self.streaming.send_if_modified(|held| {
            let changed = *held != streaming;
            *held = streaming;
            changed
        });
    }

    pub(crate) fn count_listen(&self) {
        self.listens.fetch_add(1, Ordering::Relaxed);
    }

    pub(crate) fn count_malformed(&self) {
        self.malformed.fetch_add(1, Ordering::Relaxed);
    }

    pub(crate) fn count_reconnect(&self) {
        self.reconnects.fetch_add(1, Ordering::Relaxed);
    }
}

/// Why the stream stopped for good.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum StreamError {
    /// Error 402: the keys were refused.
    #[error("Alpaca refused the API keys: {message}")]
    AuthFailed { message: String },
    /// Any other error reconnecting cannot fix: no connection slot (406), a
    /// plan without this feed (409), too many symbols (405), and so on.
    #[error("Alpaca rejected the stream ({code}): {message}")]
    Rejected { code: i64, message: String },
    #[error("{requested} symbols asked for; one connection allows {limit}")]
    TooManySymbols { requested: usize, limit: usize },
}

/// How one connection ended.
enum Ended {
    /// The receiver of updates was dropped: stop quietly.
    ConsumerGone,
    Fatal(StreamError),
    /// Worth reconnecting. `subscribed` says whether it got that far.
    Lost {
        subscribed: bool,
    },
}

/// Alpaca's option quote stream. `Debug` never shows the keys.
pub struct QuoteStream<C> {
    connector: C,
    keys: Credentials,
    config: StreamConfig,
    stats: Arc<StreamStats>,
}

impl<C> fmt::Debug for QuoteStream<C> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("QuoteStream")
            .field("keys", &self.keys)
            .field("config", &self.config)
            .field("stats", &self.stats)
            .finish_non_exhaustive()
    }
}

impl<C: Connector> QuoteStream<C> {
    pub fn new(connector: C, keys: Credentials, config: StreamConfig) -> Self {
        Self {
            connector,
            keys,
            config,
            stats: Arc::default(),
        }
    }

    pub fn stats(&self) -> Arc<StreamStats> {
        Arc::clone(&self.stats)
    }

    /// Streams quotes for `symbols` into `updates` until the receiver is
    /// dropped (`Ok`) or the server says something reconnecting cannot fix
    /// (`Err`). Lost connections are reopened indefinitely.
    pub async fn run(
        &self,
        symbols: &[OccSymbol],
        updates: mpsc::Sender<QuoteUpdate>,
    ) -> Result<(), StreamError> {
        // Kept for as long as the stream runs: the symbols never change.
        let (_fixed, wanted) = watch::channel(symbols.to_vec());
        self.follow(wanted, updates).await
    }

    /// [`QuoteStream::run`] for symbols that change: the stream is
    /// subscribed to whatever `wanted` holds. When it changes, the symbols
    /// no longer in it are unsubscribed and the new ones subscribed, on the
    /// connection already open; a reconnection subscribes to what it holds
    /// then. More symbols than one connection allows ends the stream.
    pub async fn follow(
        &self,
        mut wanted: watch::Receiver<Vec<OccSymbol>>,
        updates: mpsc::Sender<QuoteUpdate>,
    ) -> Result<(), StreamError> {
        let mut backoff = self.config.first_backoff;
        loop {
            let ended = self.session(&mut wanted, &updates).await;
            self.stats.set_streaming(false);
            let subscribed = match ended {
                Ended::ConsumerGone => return Ok(()),
                Ended::Fatal(error) => {
                    tracing::warn!(%error, "alpaca stream stopped");
                    return Err(error);
                }
                Ended::Lost { subscribed } => subscribed,
            };
            let wait = if subscribed {
                self.config.first_backoff
            } else {
                backoff
            };
            backoff = (wait * 2).min(self.config.max_backoff);
            tracing::info!(?wait, "alpaca stream will reconnect");
            tokio::select! {
                () = tokio::time::sleep(wait) => {}
                () = updates.closed() => return Ok(()),
            }
            self.stats.count_reconnect();
        }
    }

    async fn session(
        &self,
        wanted: &mut watch::Receiver<Vec<OccSymbol>>,
        updates: &mpsc::Sender<QuoteUpdate>,
    ) -> Ended {
        let mut subscribed = match within_limit(wanted.borrow_and_update().clone()) {
            Ok(symbols) => symbols,
            Err(error) => return Ended::Fatal(error),
        };
        let mut socket = match self.connector.connect().await {
            Ok(socket) => socket,
            Err(error) => {
                tracing::warn!(%error, "alpaca stream could not connect");
                return Ended::Lost { subscribed: false };
            }
        };

        if let Err(ended) = self.await_success(&mut socket, "connected").await {
            return ended;
        }
        if send(&mut socket, &auth_frame(&self.keys)).await.is_err() {
            return Ended::Lost { subscribed: false };
        }
        if let Err(ended) = self.await_success(&mut socket, "authenticated").await {
            return ended;
        }
        // With nothing wanted yet there is nothing to ask for: the
        // connection waits, authenticated, for the first symbols.
        if !subscribed.is_empty()
            && send(&mut socket, &subscription_frame("subscribe", &subscribed))
                .await
                .is_err()
        {
            return Ended::Lost { subscribed: false };
        }
        tracing::info!(symbols = subscribed.len(), "alpaca stream subscribed");
        self.stats.set_streaming(true);

        // Once whoever chose the symbols has gone they cannot change.
        let mut watching = true;
        loop {
            // Watch the receiver too: quotes already buffered in the channel
            // mean no further send would notice that the consumer has gone.
            let next = tokio::select! {
                next = socket.next() => next,
                () = updates.closed() => {
                    let _ = socket.close(None).await;
                    return Ended::ConsumerGone;
                }
                changed = wanted.changed(), if watching => {
                    if changed.is_err() {
                        watching = false;
                        continue;
                    }
                    let now = match within_limit(wanted.borrow_and_update().clone()) {
                        Ok(symbols) => symbols,
                        Err(error) => return Ended::Fatal(error),
                    };
                    let kept: HashSet<&OccSymbol> = now.iter().collect();
                    let held: HashSet<&OccSymbol> = subscribed.iter().collect();
                    let dropped: Vec<OccSymbol> =
                        subscribed.iter().filter(|s| !kept.contains(s)).cloned().collect();
                    let added: Vec<OccSymbol> =
                        now.iter().filter(|s| !held.contains(s)).cloned().collect();
                    for (action, symbols) in [("unsubscribe", &dropped), ("subscribe", &added)] {
                        if !symbols.is_empty()
                            && send(&mut socket, &subscription_frame(action, symbols))
                                .await
                                .is_err()
                        {
                            return Ended::Lost { subscribed: true };
                        }
                    }
                    tracing::info!(
                        dropped = dropped.len(),
                        added = added.len(),
                        "alpaca stream subscriptions changed"
                    );
                    subscribed = now;
                    continue;
                }
            };
            let bytes = match next {
                Some(Ok(Message::Binary(bytes))) => bytes,
                Some(Ok(Message::Text(_))) => {
                    // Text is JSON, which this stream never sends.
                    self.stats.count_malformed();
                    continue;
                }
                Some(Ok(Message::Close(_))) | Some(Err(_)) | None => {
                    tracing::info!("alpaca stream connection lost");
                    return Ended::Lost { subscribed: true };
                }
                Some(Ok(_)) => continue,
            };
            let Some(messages) = self.messages(&bytes) else {
                continue;
            };
            for message in messages {
                match message_type(&message) {
                    Some("q") => {
                        let Some(update) = quote_update(&message) else {
                            tracing::debug!("alpaca stream skipped a malformed quote");
                            self.stats.count_malformed();
                            continue;
                        };
                        if updates.send(update).await.is_err() {
                            let _ = socket.close(None).await;
                            return Ended::ConsumerGone;
                        }
                    }
                    Some("error") => return classify(&message, true),
                    _ => {}
                }
            }
        }
    }

    /// Reads until a `success` message with `msg` equal to `expected`.
    async fn await_success<S>(
        &self,
        socket: &mut WebSocketStream<S>,
        expected: &str,
    ) -> Result<(), Ended>
    where
        S: AsyncRead + AsyncWrite + Unpin,
    {
        loop {
            let bytes = match socket.next().await {
                Some(Ok(Message::Binary(bytes))) => bytes,
                Some(Ok(Message::Text(_))) => {
                    self.stats.count_malformed();
                    continue;
                }
                Some(Ok(Message::Close(_))) | Some(Err(_)) | None => {
                    return Err(Ended::Lost { subscribed: false });
                }
                Some(Ok(_)) => continue,
            };
            for message in self.messages(&bytes).unwrap_or_default() {
                match message_type(&message) {
                    Some("success") if text(&message, "msg") == Some(expected) => return Ok(()),
                    Some("error") => return Err(classify(&message, false)),
                    _ => {}
                }
            }
        }
    }

    /// The messages in a frame: every server frame is a msgpack array.
    fn messages(&self, bytes: &[u8]) -> Option<Vec<Value>> {
        let mut reader = bytes;
        match rmpv::decode::read_value(&mut reader) {
            Ok(Value::Array(messages)) if reader.is_empty() => Some(messages),
            _ => {
                tracing::debug!(len = bytes.len(), "alpaca stream skipped a malformed frame");
                self.stats.count_malformed();
                None
            }
        }
    }
}

/// What an `error` message means for the stream.
fn classify(message: &Value, subscribed: bool) -> Ended {
    let code = field(message, "code")
        .and_then(Value::as_i64)
        .unwrap_or_default();
    let text = text(message, "msg").unwrap_or_default().to_string();
    match code {
        402 => Ended::Fatal(StreamError::AuthFailed { message: text }),
        // Auth timeout, slow client, internal error: a new connection may do.
        404 | 407 | 500 => {
            tracing::warn!(code, %text, "alpaca stream error; reconnecting");
            Ended::Lost { subscribed }
        }
        _ => Ended::Fatal(StreamError::Rejected {
            code,
            message: text,
        }),
    }
}

async fn send<S>(socket: &mut WebSocketStream<S>, frame: &Value) -> Result<(), ()>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let mut bytes = Vec::new();
    rmpv::encode::write_value(&mut bytes, frame).expect("writing to a Vec cannot fail");
    socket
        .send(Message::Binary(bytes.into()))
        .await
        .map_err(|error| tracing::warn!(%error, "alpaca stream send failed"))
}

fn auth_frame(keys: &Credentials) -> Value {
    Value::Map(vec![
        ("action".into(), "auth".into()),
        ("key".into(), keys.key_id().into()),
        ("secret".into(), keys.secret_key().into()),
    ])
}

/// `symbols`, unless they are more than one connection allows.
fn within_limit(symbols: Vec<OccSymbol>) -> Result<Vec<OccSymbol>, StreamError> {
    if symbols.len() > QUOTE_SUBSCRIPTION_LIMIT {
        return Err(StreamError::TooManySymbols {
            requested: symbols.len(),
            limit: QUOTE_SUBSCRIPTION_LIMIT,
        });
    }
    Ok(symbols)
}

/// A `subscribe` or `unsubscribe` message for the quotes of `symbols`.
fn subscription_frame(action: &str, symbols: &[OccSymbol]) -> Value {
    let quotes = symbols.iter().map(|s| Value::from(s.to_string())).collect();
    Value::Map(vec![
        ("action".into(), action.into()),
        ("quotes".into(), Value::Array(quotes)),
    ])
}

fn field<'a>(message: &'a Value, name: &str) -> Option<&'a Value> {
    message
        .as_map()?
        .iter()
        .find(|(key, _)| key.as_str() == Some(name))
        .map(|(_, value)| value)
}

fn text<'a>(message: &'a Value, name: &str) -> Option<&'a str> {
    field(message, name)?.as_str()
}

fn message_type(message: &Value) -> Option<&str> {
    text(message, "T")
}

/// A `q` message as an update, or `None` if any field is missing or bad.
fn quote_update(message: &Value) -> Option<QuoteUpdate> {
    let symbol = OccSymbol::parse(text(message, "S")?).ok()?;
    let bid = decimal(field(message, "bp")?)?;
    let ask = decimal(field(message, "ap")?)?;
    let at = timestamp(field(message, "t")?)?;
    let quote = Quote::new(bid, ask, at).ok()?;
    Some(QuoteUpdate { symbol, quote })
}

/// A price as the decimal it was written as. A float's shortest
/// round-trip form is the text the sender wrote, for any price with fewer
/// than 15 significant digits.
fn decimal(value: &Value) -> Option<Decimal> {
    match value {
        Value::F64(f) => Decimal::from_str(&f.to_string()).ok(),
        Value::F32(f) => Decimal::from_str(&f.to_string()).ok(),
        Value::Integer(i) => i
            .as_i64()
            .map(Decimal::from)
            .or_else(|| i.as_u64().map(Decimal::from)),
        _ => None,
    }
}

/// Alpaca documents `t` as RFC 3339 text, but its SDKs read the msgpack
/// timestamp extension (type −1); both are accepted.
fn timestamp(value: &Value) -> Option<Timestamp> {
    match value {
        Value::String(s) => Timestamp::from_str(s.as_str()?).ok(),
        Value::Ext(-1, bytes) => {
            let (seconds, nanos) = match bytes.len() {
                4 => (i64::from(u32::from_be_bytes(bytes[..].try_into().ok()?)), 0),
                8 => {
                    let packed = u64::from_be_bytes(bytes[..].try_into().ok()?);
                    ((packed & 0x3_FFFF_FFFF) as i64, (packed >> 34) as u32)
                }
                12 => (
                    i64::from_be_bytes(bytes[4..].try_into().ok()?),
                    u32::from_be_bytes(bytes[..4].try_into().ok()?),
                ),
                _ => return None,
            };
            if nanos >= 1_000_000_000 {
                return None;
            }
            Timestamp::from_timestamp(seconds, nanos)
        }
        _ => None,
    }
}

/// Which contracts to stream when more are wanted than one connection
/// allows: every strategy leg, then the remaining candidates whose strikes
/// are nearest the forward, up to `limit`.
///
/// The result does not depend on the order of either input: ties in
/// distance go to the earlier expiry, then the lower strike, then calls,
/// then the root. It comes back sorted the same way.
pub fn select_quote_symbols(
    legs: &[OccSymbol],
    candidates: &[OccSymbol],
    forward: Decimal,
    limit: usize,
) -> Result<Vec<OccSymbol>, StreamError> {
    let order = |s: &OccSymbol| (s.expiry(), s.strike(), s.right(), s.root().clone());

    let mut chosen: Vec<OccSymbol> = legs.to_vec();
    chosen.sort_by_key(order);
    chosen.dedup();
    if chosen.len() > limit {
        return Err(StreamError::TooManySymbols {
            requested: chosen.len(),
            limit,
        });
    }

    let taken: HashSet<OccSymbol> = chosen.iter().cloned().collect();
    let mut rest: Vec<&OccSymbol> = candidates.iter().filter(|s| !taken.contains(*s)).collect();
    rest.sort_by_key(|s| ((s.strike().value() - forward).abs(), order(s)));
    rest.dedup();

    let room = limit - chosen.len();
    chosen.extend(rest.into_iter().take(room).cloned());
    chosen.sort_by_key(order);
    Ok(chosen)
}
