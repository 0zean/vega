//! Plan unit M1-07: the live chain. Check numbers refer to docs/PLAN.md.
//! Checks 4 and 5 are UI tests (`chain.test.tsx`); check 6 is the Alpaca
//! adapter's (`crates/vega-alpaca/tests/m1_07_live_chain.rs`).

use std::collections::VecDeque;
use std::str::FromStr;
use std::sync::Mutex;

use vega_app::AppError;
use vega_app::chain::{ChainListing, ListedEntry, LiveChains, Series, build_chain, merge};
use vega_app::ports::{LiveChainSource, PortError};
use vega_domain::{
    ChainSnapshot, Contract, Decimal, Deliverable, Expiry, Multiplier, OccSymbol, Price, Quote,
    Right, Strike, Symbol, TimeDelta, Timestamp,
};

fn dec(text: &str) -> Decimal {
    Decimal::from_str(text).unwrap()
}

fn uvxy() -> Symbol {
    Symbol::parse("UVXY").unwrap()
}

fn expiry(y: i32, m: u32, d: u32) -> Expiry {
    Expiry::from_ymd(y, m, d).unwrap()
}

/// 20:00 UTC on 27 Nov 2026, plus `seconds`.
fn at(seconds: i64) -> Timestamp {
    Timestamp::from_str("2026-11-27T20:00:00Z").unwrap() + TimeDelta::seconds(seconds)
}

fn standard(e: Expiry, strike: i64, right: Right, bid: &str, when: Timestamp) -> ListedEntry {
    let strike = Strike::new(Decimal::from(strike)).unwrap();
    let contract = Contract::standard(uvxy(), e, strike, right);
    ListedEntry {
        symbol: OccSymbol::new(uvxy(), e, right, strike).unwrap(),
        contract,
        quote: Quote::new(dec(bid), dec(bid) + dec("0.10"), when).unwrap(),
    }
}

/// An adjusted `UVXY1` series: 10 shares plus cash after a reverse split.
fn adjusted(e: Expiry, strike: i64, right: Right, bid: &str) -> ListedEntry {
    let strike = Strike::new(Decimal::from(strike)).unwrap();
    let contract = Contract {
        multiplier: Multiplier::STANDARD_OPTION,
        deliverable: Deliverable::NonStandard,
        ..Contract::standard(uvxy(), e, strike, right)
    };
    ListedEntry {
        symbol: OccSymbol::new(Symbol::parse("UVXY1").unwrap(), e, right, strike).unwrap(),
        contract,
        quote: Quote::new(dec(bid), dec(bid) + dec("0.10"), at(0)).unwrap(),
    }
}

fn listing(entries: Vec<ListedEntry>) -> ChainListing {
    ChainListing {
        underlying: uvxy(),
        as_of: at(0),
        spot: Price::new(dec("23.41")).unwrap(),
        entries,
    }
}

/// Three expiries, five strikes, calls and puts, in a scrambled order: the
/// order a broker's pages might arrive in, keyed by symbol text.
fn scrambled() -> Vec<ListedEntry> {
    let expiries = [
        expiry(2027, 1, 15),
        expiry(2026, 12, 18),
        expiry(2027, 3, 19),
    ];
    let mut entries = Vec::new();
    for e in expiries {
        for strike in [30, 20, 25, 35, 15] {
            for right in [Right::Put, Right::Call] {
                entries.push(standard(e, strike, right, "1.00", at(0)));
            }
        }
    }
    // A fixed permutation: every seventh entry, wrapping (30 is coprime to 7).
    (0..entries.len())
        .map(|i| entries[(i * 7) % entries.len()].clone())
        .collect()
}

/// Answers each `listing` call with the next scripted reply.
struct Scripted(Mutex<VecDeque<Result<ChainListing, PortError>>>);

impl Scripted {
    fn new(replies: impl IntoIterator<Item = Result<ChainListing, PortError>>) -> Self {
        Self(Mutex::new(replies.into_iter().collect()))
    }
}

impl LiveChainSource for Scripted {
    async fn listing(&self, _: &Symbol) -> Result<ChainListing, PortError> {
        self.0
            .lock()
            .unwrap()
            .pop_front()
            .expect("a reply is scripted")
    }
}

/// (expiry, right, strike) of every row, in the snapshot's order.
fn rows(chain: &ChainSnapshot) -> Vec<(Expiry, Right, Strike)> {
    chain
        .slices()
        .iter()
        .flat_map(|s| {
            [s.calls(), s.puts()].into_iter().flat_map(|side| {
                side.rows()
                    .map(|r| (r.contract.expiry, r.contract.right, r.contract.strike))
            })
        })
        .collect()
}

#[tokio::test]
async fn m1_07_1_load_chain_returns_expiries_and_strikes_ascending() {
    let source = Scripted::new([Ok(listing(scrambled()))]);
    let chain = LiveChains::new()
        .load(&source, &uvxy(), Series::Standard)
        .await
        .unwrap();
    let snapshot = &chain.snapshot;

    assert_eq!(snapshot.len(), 30);
    let expiries: Vec<Expiry> = snapshot.expiries().collect();
    assert_eq!(
        expiries,
        [
            expiry(2026, 12, 18),
            expiry(2027, 1, 15),
            expiry(2027, 3, 19)
        ]
    );
    let ascending: Vec<Strike> = [15, 20, 25, 30, 35]
        .map(|s| Strike::new(Decimal::from(s)).unwrap())
        .to_vec();
    for slice in snapshot.slices() {
        for right in [Right::Call, Right::Put] {
            let strikes: Vec<Strike> = slice.side(right).strikes().collect();
            assert_eq!(strikes, ascending, "{right:?} {}", slice.expiry());
        }
    }
    assert_eq!(snapshot.spot(), Price::new(dec("23.41")).unwrap());
}

#[tokio::test]
async fn m1_07_2_nonstandard_contracts_are_excluded_by_default_and_flagged_when_asked() {
    let dec18 = expiry(2026, 12, 18);
    let entries = || {
        vec![
            adjusted(dec18, 25, Right::Put, "0.40"),
            standard(dec18, 25, Right::Call, "2.15", at(0)),
            adjusted(dec18, 25, Right::Call, "0.30"),
            standard(dec18, 25, Right::Put, "1.85", at(0)),
            adjusted(dec18, 20, Right::Call, "0.50"),
        ]
    };
    let strike25 = Strike::new(Decimal::from(25)).unwrap();

    // Default: the standard pair only, though the adjusted call shares its terms.
    let chain = build_chain(listing(entries()), Series::default()).unwrap();
    assert_eq!(chain.snapshot.len(), 2);
    assert!(chain.nonstandard.is_empty());
    let call = chain.snapshot.get(dec18, strike25, Right::Call).unwrap();
    assert!(call.contract.is_standard());
    assert_eq!(call.quote.bid(), Price::new(dec("2.15")).unwrap());

    // Asked for: the same chain, and the adjusted series beside it, flagged.
    let chain = build_chain(listing(entries()), Series::All).unwrap();
    assert_eq!(chain.snapshot.len(), 2);
    let flagged: Vec<String> = chain
        .nonstandard
        .iter()
        .map(|e| e.symbol.to_string())
        .collect();
    assert_eq!(
        flagged,
        [
            "UVXY1261218C00020000",
            "UVXY1261218C00025000",
            "UVXY1261218P00025000"
        ]
    );
    assert!(
        chain
            .nonstandard
            .iter()
            .all(|e| e.contract.deliverable == Deliverable::NonStandard)
    );
}

#[tokio::test]
async fn m1_07_3_a_refresh_merges_without_reordering_and_drops_vanished_contracts() {
    let dec18 = expiry(2026, 12, 18);
    let jan15 = expiry(2027, 1, 15);
    let first = vec![
        standard(dec18, 20, Right::Call, "4.00", at(0)),
        standard(dec18, 25, Right::Call, "2.00", at(0)),
        standard(dec18, 30, Right::Call, "1.00", at(30)),
        standard(jan15, 25, Right::Put, "2.50", at(0)),
    ];
    let refreshed = vec![
        // 20C has gone; 35C is new.
        standard(dec18, 35, Right::Call, "0.50", at(60)),
        standard(jan15, 25, Right::Put, "2.60", at(60)),
        standard(dec18, 25, Right::Call, "2.10", at(60)),
        // The poll's 30C quote is older than the one held: the held one stays.
        standard(dec18, 30, Right::Call, "0.90", at(10)),
    ];
    let chains = LiveChains::new();
    let source = Scripted::new([Ok(listing(first)), Ok(listing(refreshed))]);

    let before = chains
        .load(&source, &uvxy(), Series::Standard)
        .await
        .unwrap();
    let after = chains
        .load(&source, &uvxy(), Series::Standard)
        .await
        .unwrap();

    let strike = |s: i64| Strike::new(Decimal::from(s)).unwrap();
    assert_eq!(
        rows(&after.snapshot),
        [
            (dec18, Right::Call, strike(25)),
            (dec18, Right::Call, strike(30)),
            (dec18, Right::Call, strike(35)),
            (jan15, Right::Put, strike(25)),
        ]
    );
    // The rows both chains hold are in the same relative order.
    let kept: Vec<_> = rows(&before.snapshot)
        .into_iter()
        .filter(|r| rows(&after.snapshot).contains(r))
        .collect();
    let survivors: Vec<_> = rows(&after.snapshot)
        .into_iter()
        .filter(|r| kept.contains(r))
        .collect();
    assert_eq!(kept, survivors);

    let bid = |e, s, r| after.snapshot.get(e, strike(s), r).unwrap().quote.bid();
    assert_eq!(
        bid(dec18, 25, Right::Call),
        Price::new(dec("2.10")).unwrap()
    );
    assert_eq!(
        bid(dec18, 30, Right::Call),
        Price::new(dec("1.00")).unwrap()
    );
    assert_eq!(bid(jan15, 25, Right::Put), Price::new(dec("2.60")).unwrap());
    assert!(after.snapshot.get(dec18, strike(20), Right::Call).is_none());
    assert_eq!(after.snapshot.as_of(), at(60));

    // What is held is the merged chain, and the one handed out first is unchanged.
    assert_eq!(chains.latest(&uvxy()).unwrap(), after.snapshot);
    assert_eq!(before.snapshot.len(), 4);
    assert!(
        before
            .snapshot
            .get(dec18, strike(20), Right::Call)
            .is_some()
    );
}

#[test]
fn m1_07_3_merge_into_an_identical_chain_changes_nothing() {
    let chain = build_chain(listing(scrambled()), Series::Standard).unwrap();
    assert_eq!(merge(&chain.snapshot, &chain.snapshot), *chain.snapshot);
}

#[tokio::test]
async fn m1_07_a_failing_or_mismatched_source_is_a_data_error() {
    let mut other = listing(scrambled());
    other.underlying = Symbol::parse("VXX").unwrap();
    let source = Scripted::new([
        Err(PortError::new("Alpaca refused the API keys (401)")),
        Ok(other),
    ]);
    let chains = LiveChains::new();

    assert_eq!(
        chains.load(&source, &uvxy(), Series::Standard).await,
        Err(AppError::Data("Alpaca refused the API keys (401)".into()))
    );
    assert_eq!(
        chains.load(&source, &uvxy(), Series::Standard).await,
        Err(AppError::Data(
            "asked for UVXY, the broker listed VXX".into()
        ))
    );
    assert!(chains.latest(&uvxy()).is_none());
}
