//! Streamed quotes for the live strategy on screen (plan unit M8-06).
//!
//! The screen says what it is showing ([`watch`]); for as long as it shows
//! a live underlying, [`follow`] keeps the option quote stream open on its
//! legs and the strikes nearest the money, applies every quote to the
//! market state and, at most once a window, takes the result into the
//! chain the shell holds and tells the screen which quotes moved.
//!
//! The 30-second poll carries on beside it: it brings the spot, the
//! contracts the stream is not subscribed to, and everything when the
//! stream is down. Whichever of a polled and a streamed quote is the later
//! is the one kept (`vega_app::chain::merge`).

use std::collections::BTreeMap;

use tokio::sync::{mpsc, watch};
use tokio::time::Instant;
use vega_alpaca::stream::{Connector, QUOTE_SUBSCRIPTION_LIMIT, QuoteStream, select_quote_symbols};
use vega_app::market::{Applied, MarketState, SNAPSHOT_WINDOW};
use vega_app::ports::Clock;
use vega_domain::{ChainSnapshot, OccSymbol, Quote, QuoteUpdate, Symbol};

use crate::commands::Shell;
use crate::dto::{IpcError, QuoteCellView, QuoteEvent, QuoteWatchRequest, rfc3339};

/// Quotes waiting between the stream and the market state. A burst larger
/// than this makes the stream wait, not drop.
const BUFFERED_QUOTES: usize = 1024;

/// What the screen is showing: a live underlying and the legs on it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Watched {
    pub underlying: Symbol,
    pub legs: Vec<OccSymbol>,
}

/// What the screen last said it is showing; `None` for an offline fixture
/// or nothing at all.
#[derive(Debug)]
pub struct Quotes {
    wanted: watch::Sender<Option<Watched>>,
}

impl Default for Quotes {
    fn default() -> Self {
        Self {
            wanted: watch::Sender::new(None),
        }
    }
}

impl Quotes {
    /// What is being watched now.
    pub fn wanted(&self) -> Option<Watched> {
        self.wanted.borrow().clone()
    }

    fn set(&self, wanted: Option<Watched>) {
        self.wanted.send_if_modified(|held| {
            let changed = *held != wanted;
            *held = wanted;
            changed
        });
    }
}

/// The screen shows `request`'s underlying live, with these legs: its
/// quotes are streamed from now on, in place of whatever was before.
pub fn watch<K: Clock, A>(
    shell: &Shell<K, A>,
    request: &QuoteWatchRequest,
) -> Result<(), IpcError> {
    let invalid = |message: String| IpcError::Invalid { message };
    let underlying =
        Symbol::parse(request.underlying.trim()).map_err(|e| invalid(e.to_string()))?;
    let legs = request
        .legs
        .iter()
        .map(|leg| OccSymbol::parse(leg).map_err(|e| invalid(e.to_string())))
        .collect::<Result<Vec<_>, _>>()?;
    shell.quotes().set(Some(Watched { underlying, legs }));
    Ok(())
}

/// The screen shows nothing live any more: the stream is closed.
pub fn unwatch<K: Clock, A>(shell: &Shell<K, A>) {
    shell.quotes().set(None);
}

/// The contracts to stream for `legs` on `chain`: every leg, then the
/// chain's contracts by how near their strike is to the money, each expiry
/// outward from it, up to the most one connection allows. The same every
/// time, and sorted by expiry, strike and right.
pub fn subscriptions(chain: &ChainSnapshot, legs: &[OccSymbol]) -> Vec<OccSymbol> {
    let mut candidates = Vec::with_capacity(chain.len());
    for slice in chain.slices() {
        for side in [slice.calls(), slice.puts()] {
            candidates.extend(side.rows().filter_map(|row| {
                let c = row.contract;
                OccSymbol::new(c.underlying.clone(), c.expiry, c.right, c.strike).ok()
            }));
        }
    }
    // More legs than a connection allows cannot all be streamed; no
    // strategy on screen comes near it.
    let legs = &legs[..legs.len().min(QUOTE_SUBSCRIPTION_LIMIT)];
    select_quote_symbols(
        legs,
        &candidates,
        chain.spot().value(),
        QUOTE_SUBSCRIPTION_LIMIT,
    )
    .unwrap_or_else(|_| legs.to_vec())
}

/// Streams quotes for whatever the screen is watching, for as long as the
/// shell lives. While it watches nothing live, no connection is open.
/// Each event for the screen is handed to `emit`.
pub async fn follow<C: Connector, K: Clock, A>(
    shell: &Shell<K, A>,
    stream: &QuoteStream<C>,
    emit: &(dyn Fn(QuoteEvent) + Send + Sync),
) {
    let mut wanted = shell.quotes().wanted.subscribe();
    loop {
        if wanted.wait_for(Option::is_some).await.is_err() {
            return;
        }
        session(shell, stream, &mut wanted, emit).await;
    }
}

/// The market one underlying's quotes are applied to, and the quotes that
/// changed it since the screen was last told.
struct Market {
    underlying: Symbol,
    state: MarketState,
    moved: BTreeMap<String, Quote>,
    /// When the window the first of those opened closes.
    closes: Option<Instant>,
}

/// One stretch of watching: from the first live underlying on screen until
/// nothing live is. The connection is open for exactly that long.
async fn session<C: Connector, K: Clock, A>(
    shell: &Shell<K, A>,
    stream: &QuoteStream<C>,
    wanted: &mut watch::Receiver<Option<Watched>>,
    emit: &(dyn Fn(QuoteEvent) + Send + Sync),
) {
    let (symbols, subscribed) = watch::channel(Vec::new());
    let (sender, mut updates) = mpsc::channel::<QuoteUpdate>(BUFFERED_QUOTES);
    let stats = stream.stats();
    let mut streaming = stats.watch_streaming();
    let mut market: Option<Market> = None;

    // Subscribes to what `watched` needs and, for a new underlying, starts
    // its market from the chain held.
    let turn_to = |market: &mut Option<Market>, watched: &Watched| {
        let chain = shell.live().latest(&watched.underlying);
        if market
            .as_ref()
            .is_none_or(|m| m.underlying != watched.underlying)
        {
            *market = chain.as_deref().map(|chain| Market {
                underlying: watched.underlying.clone(),
                state: MarketState::new(chain),
                moved: BTreeMap::new(),
                closes: None,
            });
        }
        let wanted = match chain.as_deref() {
            Some(chain) => subscriptions(chain, &watched.legs),
            // No chain is held to choose strikes from: the legs alone.
            None => watched.legs.clone(),
        };
        symbols.send_replace(wanted);
    };

    let Some(first) = wanted.borrow_and_update().clone() else {
        return;
    };
    turn_to(&mut market, &first);
    // Until the stream says otherwise the poll is all there is.
    emit(QuoteEvent::Status {
        streaming: *streaming.borrow_and_update(),
    });

    let run = stream.follow(subscribed, sender);
    tokio::pin!(run);
    // False once the stream has stopped for good: bad keys, or a plan
    // without the feed. The poll carries on, and so does this, so that
    // the next strategy put on screen tries again.
    let mut running = true;
    loop {
        let closes = market.as_ref().and_then(|m| m.closes);
        tokio::select! {
            biased;
            changed = wanted.changed() => {
                if changed.is_err() {
                    return;
                }
                let Some(watched) = wanted.borrow_and_update().clone() else {
                    return;
                };
                turn_to(&mut market, &watched);
            }
            () = tokio::time::sleep_until(closes.unwrap_or_else(Instant::now)), if closes.is_some() => {
                if let Some(market) = market.as_mut() {
                    publish(shell, market, emit);
                }
            }
            Ok(()) = streaming.changed() => {
                emit(QuoteEvent::Status { streaming: *streaming.borrow_and_update() });
            }
            update = updates.recv(), if running => {
                let (Some(update), Some(market)) = (update, market.as_mut()) else {
                    continue;
                };
                if market.state.apply(&update) == Applied::Updated {
                    market.moved.insert(update.symbol.to_string(), update.quote);
                    market.closes.get_or_insert_with(|| Instant::now() + SNAPSHOT_WINDOW);
                }
            }
            result = &mut run, if running => {
                // Its sender went with it: nothing more is read from it.
                running = false;
                if let Err(error) = result {
                    eprintln!("vega: the quote stream stopped: {error}");
                }
            }
        }
    }
}

/// Closes a window: the market as it stands goes into the chain the shell
/// holds, and the screen is told which quotes moved.
fn publish<K: Clock, A>(
    shell: &Shell<K, A>,
    market: &mut Market,
    emit: &(dyn Fn(QuoteEvent) + Send + Sync),
) {
    market.closes = None;
    let moved = std::mem::take(&mut market.moved);
    let Some(snapshot) = market.state.snapshot() else {
        return;
    };
    // No chain held any more: nothing on screen to bring up to date.
    let Some(held) = shell.live().streamed(&snapshot) else {
        return;
    };
    emit(QuoteEvent::Quotes {
        underlying: market.underlying.to_string(),
        as_of: rfc3339(held.as_of()),
        quotes: moved
            .into_iter()
            .map(|(symbol, quote)| QuoteCellView {
                symbol,
                bid: quote.bid().as_f64(),
                ask: quote.ask().as_f64(),
                stale: false,
            })
            .collect(),
    });
}
