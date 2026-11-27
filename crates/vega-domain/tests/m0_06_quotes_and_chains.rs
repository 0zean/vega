//! Plan unit M0-06: quotes and chain snapshots. Check numbers refer to
//! docs/PLAN.md; F3 is the synthetic UVXY chain defined there.

use std::str::FromStr;

use vega_domain::{
    ChainEntry, ChainError, ChainSnapshot, Contract, Decimal, Expiry, NaiveDate, Price, Quote,
    QuoteQuality, Right, Stat, Strike, Symbol, TimeDelta, Timestamp,
};

fn dec(text: &str) -> Decimal {
    Decimal::from_str(text).unwrap()
}

/// A time on 2026-11-27, given as UTC. 21:00 UTC is 16:00 in New York.
fn at(hour: u32, minute: u32, second: u32) -> Timestamp {
    NaiveDate::from_ymd_opt(2026, 11, 27)
        .unwrap()
        .and_hms_opt(hour, minute, second)
        .unwrap()
        .and_utc()
}

fn close() -> Timestamp {
    at(21, 0, 0)
}

fn quote(bid: &str, ask: &str) -> Quote {
    Quote::new(dec(bid), dec(ask), close()).unwrap()
}

const THIRTY_SECONDS: TimeDelta = TimeDelta::seconds(30);

fn quality(q: &Quote) -> QuoteQuality {
    q.quality(close(), THIRTY_SECONDS)
}

// Check 1

#[test]
fn m0_06_a_normal_quote_is_two_sided_with_an_exact_mid() {
    let q = quote("1.50", "1.70");
    assert_eq!(quality(&q), QuoteQuality::TwoSided);
    assert_eq!(q.mid(), Price::parse("1.60").unwrap());
    assert_eq!(q.bid(), Price::parse("1.50").unwrap());
    assert_eq!(q.ask(), Price::parse("1.70").unwrap());
}

#[test]
fn m0_06_mid_keeps_half_cents() {
    assert_eq!(quote("1.50", "1.55").mid(), Price::parse("1.525").unwrap());
}

#[test]
fn m0_06_a_locked_market_is_two_sided() {
    assert_eq!(quality(&quote("1.60", "1.60")), QuoteQuality::TwoSided);
}

// Check 2

#[test]
fn m0_06_structural_problems_are_classified() {
    assert_eq!(quality(&quote("1.00", "0.90")), QuoteQuality::Crossed);
    assert_eq!(quality(&quote("0", "0.05")), QuoteQuality::OneSided);
    assert_eq!(quality(&quote("0.05", "0")), QuoteQuality::OneSided);
    assert_eq!(quality(&quote("0", "0")), QuoteQuality::Empty);
}

#[test]
fn m0_06_a_negative_price_is_rejected() {
    assert!(Quote::new(dec("-0.01"), dec("0.05"), close()).is_err());
    assert!(Quote::new(dec("0.05"), dec("-0.01"), close()).is_err());
}

// Check 3

#[test]
fn m0_06_a_quote_goes_stale_strictly_after_the_threshold() {
    let q = Quote::new(dec("1.50"), dec("1.70"), at(21, 0, 0)).unwrap();
    assert_eq!(
        q.quality(at(21, 0, 0), THIRTY_SECONDS),
        QuoteQuality::TwoSided
    );
    assert_eq!(
        q.quality(at(21, 0, 30), THIRTY_SECONDS),
        QuoteQuality::TwoSided
    );
    assert_eq!(
        q.quality(at(21, 0, 31), THIRTY_SECONDS),
        QuoteQuality::Stale
    );
}

#[test]
fn m0_06_structure_wins_over_age() {
    let later = at(21, 5, 0);
    let stamped = |bid, ask| Quote::new(dec(bid), dec(ask), close()).unwrap();
    assert_eq!(
        stamped("1.00", "0.90").quality(later, THIRTY_SECONDS),
        QuoteQuality::Crossed
    );
    assert_eq!(
        stamped("0", "0.05").quality(later, THIRTY_SECONDS),
        QuoteQuality::OneSided
    );
    assert_eq!(
        stamped("0", "0").quality(later, THIRTY_SECONDS),
        QuoteQuality::Empty
    );
}

// Check 4

#[test]
fn m0_06_mark_is_the_mid_of_a_two_sided_quote() {
    let mark = quote("1.50", "1.70").mark(close(), THIRTY_SECONDS);
    assert_eq!(mark, Stat::Value(Price::parse("1.60").unwrap()));
}

#[test]
fn m0_06_mark_is_unavailable_otherwise_with_the_quality_as_reason() {
    let cases = [
        (quote("1.00", "0.90"), close(), "quote_crossed"),
        (quote("0", "0.05"), close(), "quote_one_sided"),
        (quote("0", "0"), close(), "quote_empty"),
        (quote("1.50", "1.70"), at(21, 0, 31), "quote_stale"),
    ];
    for (q, as_of, code) in cases {
        let mark = q.mark(as_of, THIRTY_SECONDS);
        assert_eq!(mark, Stat::unavailable(code));
        assert_eq!(
            q.quality(as_of, THIRTY_SECONDS).reason_code(),
            code,
            "the reason is the quality's own code"
        );
    }
}

// Checks 5 and 6 use a chain shaped like F3.

fn uvxy() -> Symbol {
    Symbol::parse("UVXY").unwrap()
}

fn dec_expiry() -> Expiry {
    Expiry::from_ymd(2026, 12, 18).unwrap()
}

fn jan_expiry() -> Expiry {
    Expiry::from_ymd(2027, 1, 15).unwrap()
}

fn entry(expiry: Expiry, strike: u32, right: Right) -> ChainEntry {
    let contract = Contract::standard(uvxy(), expiry, Strike::new(strike.into()).unwrap(), right);
    // A quote that identifies its contract, so a misfiled row would show.
    let ask = Decimal::from(strike) + Decimal::ONE;
    ChainEntry {
        contract,
        quote: Quote::new(Decimal::from(strike), ask, close()).unwrap(),
    }
}

/// F3's shape: two expiries, strikes 10 to 50, calls and puts. 164 contracts.
fn f3_entries() -> Vec<ChainEntry> {
    let mut entries = Vec::new();
    for expiry in [dec_expiry(), jan_expiry()] {
        for strike in 10..=50 {
            for right in [Right::Call, Right::Put] {
                entries.push(entry(expiry, strike, right));
            }
        }
    }
    entries
}

fn snapshot(entries: Vec<ChainEntry>) -> Result<ChainSnapshot, ChainError> {
    ChainSnapshot::new(uvxy(), close(), Price::parse("23.41").unwrap(), entries)
}

// Check 5

#[test]
fn m0_06_a_duplicate_contract_is_rejected() {
    let mut entries = f3_entries();
    entries.push(entry(jan_expiry(), 30, Right::Call));
    assert_eq!(
        snapshot(entries),
        Err(ChainError::DuplicateContract {
            expiry: jan_expiry(),
            strike: Strike::parse("30").unwrap(),
            right: Right::Call,
        })
    );
}

#[test]
fn m0_06_the_same_strike_in_another_expiry_or_right_is_not_a_duplicate() {
    let entries = vec![
        entry(dec_expiry(), 30, Right::Call),
        entry(dec_expiry(), 30, Right::Put),
        entry(jan_expiry(), 30, Right::Call),
    ];
    assert_eq!(snapshot(entries).unwrap().len(), 3);
}

#[test]
fn m0_06_strikes_and_expiries_are_stored_ascending_whatever_the_input_order() {
    // Deterministic scramble: reverse, then interleave the two halves.
    let mut scrambled = f3_entries();
    scrambled.reverse();
    let (front, back) = scrambled.split_at(scrambled.len() / 2);
    let scrambled: Vec<ChainEntry> = back
        .iter()
        .zip(front)
        .flat_map(|(a, b)| [a.clone(), b.clone()])
        .collect();
    assert_ne!(scrambled, f3_entries());

    let chain = snapshot(scrambled).unwrap();
    assert_eq!(
        chain.expiries().collect::<Vec<_>>(),
        [dec_expiry(), jan_expiry()]
    );
    let ascending: Vec<Strike> = (10..=50u32)
        .map(|k| Strike::new(k.into()).unwrap())
        .collect();
    for slice in chain.slices() {
        assert_eq!(slice.calls().strikes().collect::<Vec<_>>(), ascending);
        assert_eq!(slice.puts().strikes().collect::<Vec<_>>(), ascending);
    }
    assert_eq!(
        chain,
        snapshot(f3_entries()).unwrap(),
        "order in does not matter"
    );
}

#[test]
fn m0_06_a_contract_on_another_underlying_is_rejected() {
    let mut entries = f3_entries();
    let mut stray = entry(dec_expiry(), 30, Right::Call);
    stray.contract.underlying = Symbol::parse("TEST").unwrap();
    entries.push(stray);
    assert_eq!(
        snapshot(entries),
        Err(ChainError::WrongUnderlying {
            expected: uvxy(),
            found: Symbol::parse("TEST").unwrap(),
        })
    );
}

// Check 6

#[test]
fn m0_06_lookup_finds_every_one_of_the_164_contracts() {
    let chain = snapshot(f3_entries()).unwrap();
    assert_eq!(chain.len(), 164);
    assert!(!chain.is_empty());

    let mut found = 0;
    for expected in f3_entries() {
        let c = &expected.contract;
        let row = chain
            .get(c.expiry, c.strike, c.right)
            .unwrap_or_else(|| panic!("missing {c:?}"));
        assert_eq!(row.contract, c);
        assert_eq!(
            row.quote, expected.quote,
            "the quote belongs to its contract"
        );
        found += 1;
    }
    assert_eq!(found, 164);
}

#[test]
fn m0_06_lookup_of_a_missing_contract_is_none() {
    let chain = snapshot(f3_entries()).unwrap();
    let strike = |text| Strike::parse(text).unwrap();
    assert!(chain.get(dec_expiry(), strike("51"), Right::Call).is_none());
    assert!(chain.get(dec_expiry(), strike("9"), Right::Put).is_none());
    assert!(
        chain
            .get(dec_expiry(), strike("25.5"), Right::Call)
            .is_none()
    );
    let february = Expiry::from_ymd(2027, 2, 19).unwrap();
    assert!(chain.get(february, strike("25"), Right::Call).is_none());
    assert!(chain.slice(february).is_none());
}

#[test]
fn m0_06_snapshot_reports_its_market() {
    let chain = snapshot(f3_entries()).unwrap();
    assert_eq!(chain.underlying(), &uvxy());
    assert_eq!(chain.as_of(), close());
    assert_eq!(chain.spot(), Price::parse("23.41").unwrap());

    let slice = chain.slice(dec_expiry()).unwrap();
    assert_eq!(slice.side(Right::Call).len(), 41);
    assert_eq!(slice.calls().quotes().len(), 41);
    assert_eq!(slice.puts().rows().len(), 41);
}

#[test]
fn m0_06_an_empty_chain_is_allowed() {
    let chain = snapshot(Vec::new()).unwrap();
    assert!(chain.is_empty());
    assert_eq!(chain.expiries().len(), 0);
}
