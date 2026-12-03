//! Assignment, exercise and expiry, read from the account's activities and
//! written into the journal (plan unit M10-04; docs/DESIGN.md sections 8
//! and 9).
//!
//! These never reach the trade stream. They are read at the times
//! `vega_app::reconcile::poll_due` names: every weekday's open, and 21:15
//! New York on a day a held contract expires. The journal keeps when they
//! were last read, so a time that passed while the app was closed is
//! answered at the first chance after, and none is answered twice.
//!
//! What is read goes through M4-06's and M7-06's `Book`, built from the
//! journal's own strategies, one activity at a time. Whatever an activity
//! changes in the book becomes lots in the journal: the option leaving at
//! a price of nothing, shares arriving (or closing shares held) at the
//! strike, each in the strategy the book put it in. M4-07's ledger then
//! gives the Positions drawer the same holdings and the same realised
//! P&L the book works out, with no second arithmetic here. The journal
//! keeps each activity's id, so a page read again changes nothing; one
//! that matches nothing held is left for the next read.

use vega_app::ports::{AccountSource, Clock};
use vega_app::reconcile::{Activity, Book, Holding, StrategyKey, poll_due};
use vega_domain::{
    Decimal, Instrument, Money, NaiveDate, Stat, Timestamp, market_date, new_york_time,
};

use crate::commands::Shell;
use crate::journal::{ActivityLot, Journal, JournalError, Lot};
use crate::positions::ledger;
use crate::store::nanos;

/// How often the app asks whether a read is due.
pub const TICK: std::time::Duration = std::time::Duration::from_secs(60);

/// What applying activities did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Applied {
    /// The activities applied now, oldest first.
    pub applied: Vec<String>,
    /// Those that matched nothing the journal holds: tried again next time.
    pub unmatched: Vec<String>,
}

/// What a tick did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Poll {
    /// No time to read at has come since the last read, or there is no
    /// journal or no account to read with.
    NotDue,
    /// A time came, and the journal holds no option an activity could be
    /// about: nothing was asked.
    NothingHeld,
    /// The activities were read.
    Read(Applied),
}

fn lock<T>(mutex: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|p| p.into_inner())
}

/// `lots` netted per instrument, in the order first filled, each with
/// when it was first filled; what nets to nothing is left out.
fn net(lots: &[Lot]) -> Vec<(Instrument, i64, i64)> {
    let mut held: Vec<(Instrument, i64, i64)> = Vec::new();
    for lot in lots {
        match held.iter_mut().find(|(i, _, _)| *i == lot.instrument) {
            Some((_, quantity, first)) => {
                *quantity += lot.quantity;
                *first = (*first).min(lot.at_ns);
            }
            None => held.push((lot.instrument.clone(), lot.quantity, lot.at_ns)),
        }
    }
    held.retain(|(_, quantity, _)| *quantity != 0);
    held
}

/// What `lots` hold for `strategy`, each at the ledger's cost. Where a
/// lot's price is not known the cost is not either, and is put at nothing:
/// the book needs it only for the P&L it reports, which nothing here keeps.
fn holdings(strategy: StrategyKey, lots: &[Lot]) -> Vec<Holding> {
    match ledger(lots) {
        Some(ledger) => ledger
            .marked(|_| Stat::unavailable("not_marked"))
            .legs
            .into_iter()
            .map(|leg| Holding {
                strategy,
                instrument: leg.instrument,
                quantity: leg.quantity,
                cost: leg.cost,
            })
            .collect(),
        None => net(lots)
            .into_iter()
            .map(|(instrument, quantity, _)| Holding {
                strategy,
                instrument,
                quantity,
                cost: Money::ZERO,
            })
            .collect(),
    }
}

/// Every lot of the journal with the strategy it is in: strategies oldest
/// first, then the ungrouped.
fn lots_by_strategy(journal: &Journal) -> Result<Vec<(StrategyKey, Vec<Lot>)>, JournalError> {
    let mut all: Vec<(StrategyKey, Vec<Lot>)> = journal
        .strategies()?
        .into_iter()
        .map(|strategy| (Some(strategy.id), strategy.lots))
        .collect();
    all.push((None, journal.ungrouped()?));
    Ok(all)
}

type Quantities = Vec<((StrategyKey, Instrument), i64)>;

fn quantities(book: &Book) -> Quantities {
    let mut out: Quantities = Vec::new();
    for holding in book.holdings() {
        let key = (holding.strategy, holding.instrument.clone());
        match out.iter_mut().find(|(k, _)| *k == key) {
            Some((_, quantity)) => *quantity += holding.quantity,
            None => out.push((key, holding.quantity)),
        }
    }
    out
}

/// What changed between two states of the book, as lots: an option at a
/// price of nothing, shares at the strike of the option that left.
fn changes(before: &Quantities, after: &Quantities) -> Vec<ActivityLot> {
    let of = |all: &Quantities, key: &(StrategyKey, Instrument)| {
        all.iter().find(|(k, _)| k == key).map_or(0, |(_, q)| *q)
    };
    let mut moved: Vec<(StrategyKey, Instrument, i64)> = before
        .iter()
        .map(|(key, was)| (key.0, key.1.clone(), of(after, key) - was))
        .collect();
    moved.extend(
        after
            .iter()
            .filter(|(key, _)| !before.iter().any(|(k, _)| k == key))
            .map(|(key, now)| (key.0, key.1.clone(), *now)),
    );
    moved.retain(|(_, _, quantity)| *quantity != 0);
    let strike = moved
        .iter()
        .find_map(|(_, instrument, _)| match instrument {
            Instrument::Option(contract) => Some(contract.strike.value()),
            Instrument::Shares(_) => None,
        });
    moved
        .into_iter()
        .map(|(strategy, instrument, quantity)| ActivityLot {
            strategy,
            price: match &instrument {
                Instrument::Option(_) => Decimal::ZERO,
                Instrument::Shares(_) => {
                    strike.expect("shares move only when an option delivers them")
                }
            },
            instrument,
            quantity,
        })
        .collect()
}

/// Applies each of `activities` the journal has not applied, oldest first,
/// and records it with the lots it makes.
pub fn apply(
    journal: &mut Journal,
    activities: &[Activity],
    at_ns: i64,
) -> Result<Applied, JournalError> {
    let held = lots_by_strategy(journal)?
        .iter()
        .flat_map(|(strategy, lots)| holdings(*strategy, lots))
        .collect();
    let mut book = Book::new(held, journal.applied_activities()?);
    let mut ordered: Vec<&Activity> = activities.iter().collect();
    ordered.sort_by(|a, b| (a.date, &a.id).cmp(&(b.date, &b.id)));
    ordered.dedup_by(|a, b| a.id == b.id);

    let mut done = Applied::default();
    for activity in ordered {
        let before = quantities(&book);
        let outcome = book.reconcile(std::slice::from_ref(activity));
        done.unmatched.extend(outcome.unmatched);
        if outcome.applied.is_empty() {
            continue;
        }
        let lots = changes(&before, &quantities(&book));
        if journal.apply_activity(activity, &lots, at_ns)? {
            done.applied.push(activity.id.clone());
        }
    }
    Ok(done)
}

/// What a poll needs to know of the journal.
struct Standing {
    /// When activities were last read.
    last: Option<Timestamp>,
    /// The days the options held expire.
    expiries: Vec<NaiveDate>,
    /// The day the oldest of them was first filled.
    since: Option<NaiveDate>,
}

fn standing(journal: &Journal) -> Result<Standing, JournalError> {
    let mut expiries = Vec::new();
    let mut first: Option<i64> = None;
    for (_, lots) in lots_by_strategy(journal)? {
        for (instrument, _, at_ns) in net(&lots) {
            if let Instrument::Option(contract) = instrument {
                expiries.push(contract.expiry.date());
                first = Some(first.map_or(at_ns, |f| f.min(at_ns)));
            }
        }
    }
    Ok(Standing {
        last: journal
            .activities_polled()?
            .map(Timestamp::from_timestamp_nanos),
        expiries,
        since: first.map(|ns| market_date(Timestamp::from_timestamp_nanos(ns))),
    })
}

/// Reads the account's activities if a time to read them has come since
/// the last read, and applies them to the journal. A read that fails is
/// said so and not counted, so the next tick asks again.
pub async fn poll_if_due<K: Clock, A: AccountSource>(shell: &Shell<K, A>) -> Result<Poll, String> {
    let (Some(journal), Some(account)) = (shell.journal(), shell.account()) else {
        return Ok(Poll::NotDue);
    };
    let now = shell.clock().now();
    let problem = |e: JournalError| {
        shell
            .trading()
            .note_journal_problem(format!("The journal could not take the activities: {e}"))
    };
    let standing = standing(&lock(journal)).map_err(problem)?;
    // A journal never read from starts today: only today's times count.
    let last = standing
        .last
        .or_else(|| new_york_time(market_date(now), 0, 0))
        .unwrap_or(now);
    if !poll_due(last, now, &standing.expiries) {
        return Ok(Poll::NotDue);
    }
    let at_ns = nanos(now).map_err(|e| e.to_string())?;
    let Some(since) = standing.since else {
        lock(journal)
            .note_activities_polled(at_ns)
            .map_err(problem)?;
        return Ok(Poll::NothingHeld);
    };
    let activities = account.activities(since).await.map_err(|e| e.message)?;
    let mut journal = lock(journal);
    let applied = apply(&mut journal, &activities, at_ns).map_err(problem)?;
    journal.note_activities_polled(at_ns).map_err(problem)?;
    Ok(Poll::Read(applied))
}
