//! Plan unit M1-09: live baseline statistics. Check numbers refer to
//! docs/PLAN.md; check 3 runs through the live chain in
//! `crates/vega-app/tests/m1_09_live_path.rs`.

use vega_analytics::baseline::{
    EXPIRED, NO_ATM_IV, Rates, atm_iv, baseline, constant_maturity_iv, days_to,
};
use vega_analytics::stats::NO_ATM_QUOTE;
use vega_domain::{
    ChainEntry, ChainSnapshot, Decimal, Expiry, Quote, Right, Stat, Strike, TimeDelta,
};
use vega_testkit::fixtures::{anchors, uvxy_chain};

const STALE_AFTER: TimeDelta = TimeDelta::minutes(15);
/// F3's model: r = 0.04, q = 0.
const F3_RATES: Rates = Rates {
    rate: 0.04,
    carry_yield: 0.0,
};

fn dec18() -> Expiry {
    Expiry::from_ymd(2026, 12, 18).unwrap()
}

fn jan15() -> Expiry {
    Expiry::from_ymd(2027, 1, 15).unwrap()
}

/// F3 with every row passed through `change` first.
fn f3_with(change: impl Fn(&mut ChainEntry)) -> ChainSnapshot {
    let chain = uvxy_chain().snapshot;
    let mut entries = Vec::new();
    for slice in chain.slices() {
        for side in [slice.calls(), slice.puts()] {
            for row in side.rows() {
                let mut entry = ChainEntry {
                    contract: row.contract.clone(),
                    quote: row.quote,
                };
                change(&mut entry);
                entries.push(entry);
            }
        }
    }
    ChainSnapshot::new(
        chain.underlying().clone(),
        chain.as_of(),
        chain.spot(),
        entries,
    )
    .unwrap()
}

#[test]
fn m1_09_1_f3_dec_atm_iv_at_the_forward_is_one() {
    let chain = uvxy_chain().snapshot;
    let anchors = anchors();

    let dec = atm_iv(&chain, dec18(), F3_RATES, STALE_AFTER);
    let dec = dec.value().expect("F3's Dec ATM quotes are two-sided");
    assert!((dec.vol - 1.0).abs() <= 1e-5, "Dec ATM IV {}", dec.vol);
    assert!((dec.forward - anchors.number("f3.forward_dec")).abs() <= 1e-9);

    let jan = atm_iv(&chain, jan15(), F3_RATES, STALE_AFTER);
    let jan = jan.value().unwrap();
    assert!((jan.vol - 1.0).abs() <= 1e-5, "Jan ATM IV {}", jan.vol);
    assert!((jan.forward - anchors.number("f3.forward_jan")).abs() <= 1e-9);
    assert_eq!(days_to(&chain, dec18()), 21);
}

#[test]
fn m1_09_2_constant_maturity_iv_is_interpolated_in_total_variance() {
    let expected = anchors().number("m1_09.cm30_dec_1_00_jan_0_80");
    let iv = *constant_maturity_iv(&[(49, 0.80), (21, 1.00)], 30)
        .value()
        .unwrap();
    assert!((iv - expected).abs() <= 1e-6, "{iv} against {expected}");
    assert!((iv - 0.900555).abs() <= 1e-6);

    let f3 = baseline(&uvxy_chain().snapshot, F3_RATES, STALE_AFTER);
    let iv30 = *f3.iv30.value().unwrap();
    assert!((iv30 - 1.0).abs() <= 1e-5, "F3 30-day IV {iv30}");
}

#[test]
fn m1_09_2_outside_the_listed_maturities_the_nearest_vol_holds() {
    let points = [(21, 1.00), (49, 0.80)];
    assert_eq!(constant_maturity_iv(&points, 7), Stat::Value(1.00));
    assert_eq!(constant_maturity_iv(&points, 21), Stat::Value(1.00));
    assert_eq!(constant_maturity_iv(&points, 60), Stat::Value(0.80));
    assert_eq!(
        constant_maturity_iv(&[(0, 2.0)], 30),
        Stat::unavailable(NO_ATM_IV)
    );
    assert_eq!(constant_maturity_iv(&[], 30), Stat::unavailable(NO_ATM_IV));
}

#[test]
fn m1_09_4_no_two_sided_atm_quote_is_unavailable() {
    // The Dec 23 put, below the 23.46 forward, loses its bid.
    let strike23 = Strike::new(Decimal::from(23)).unwrap();
    let chain = f3_with(|e| {
        let c = &e.contract;
        if c.expiry == dec18() && c.strike == strike23 && c.right == Right::Put {
            e.quote = Quote::new(Decimal::ZERO, e.quote.ask().value(), e.quote.at()).unwrap();
        }
    });
    assert_eq!(
        atm_iv(&chain, dec18(), F3_RATES, STALE_AFTER),
        Stat::unavailable(NO_ATM_QUOTE)
    );
    // Jan is untouched, so the 30-day IV still has one point.
    let figures = baseline(&chain, F3_RATES, STALE_AFTER);
    assert_eq!(figures.expiries[0].atm_iv, Stat::unavailable(NO_ATM_QUOTE));
    assert!(figures.expiries[1].atm_iv.is_available());
    assert!(figures.iv30.is_available());

    // Quotes an hour older than the chain's as-of time are stale: no quote.
    let stale = f3_with(|e| {
        let q = e.quote;
        e.quote = Quote::new(
            q.bid().value(),
            q.ask().value(),
            q.at() - TimeDelta::hours(1),
        )
        .unwrap();
    });
    assert_eq!(
        atm_iv(&stale, dec18(), F3_RATES, STALE_AFTER),
        Stat::unavailable(NO_ATM_QUOTE)
    );
}

#[test]
fn m1_09_a_forward_outside_the_strikes_or_an_expired_slice_has_no_atm_iv() {
    // A 2,000% rate pushes the Jan forward past the top strike, 50.
    let far = Rates {
        rate: 20.0,
        carry_yield: 0.0,
    };
    assert_eq!(
        atm_iv(&uvxy_chain().snapshot, jan15(), far, STALE_AFTER),
        Stat::unavailable(NO_ATM_QUOTE)
    );

    // The same chain seen on Dec 18 itself: Dec has no time left.
    let chain = uvxy_chain().snapshot;
    let on_expiry = ChainSnapshot::new(
        chain.underlying().clone(),
        chain.as_of() + TimeDelta::days(21),
        chain.spot(),
        chain.slices().iter().flat_map(|s| {
            [s.calls(), s.puts()].into_iter().flat_map(|side| {
                side.rows().map(|r| ChainEntry {
                    contract: r.contract.clone(),
                    quote: Quote::new(
                        r.quote.bid().value(),
                        r.quote.ask().value(),
                        chain.as_of() + TimeDelta::days(21),
                    )
                    .unwrap(),
                })
            })
        }),
    )
    .unwrap();
    assert_eq!(
        atm_iv(&on_expiry, dec18(), F3_RATES, STALE_AFTER),
        Stat::unavailable(EXPIRED)
    );
}
