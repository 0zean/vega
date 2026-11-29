//! Plan unit M2-05: static arbitrage detection and repair. Check numbers
//! refer to docs/PLAN.md.
//!
//! F3's quotes enter as European call prices: calls at and above the
//! forward as they are, puts below it through put-call parity, and only
//! quotes with both a bid and an ask.

use vega_domain::Right::{Call, Put};
use vega_domain::{QuoteQuality, TimeDelta};
use vega_quant::arbitrage::{
    self, BandQuote, Kind, RepairError, Slice, TOLERANCE, call_equivalent, mids, repair, violations,
};
use vega_quant::black::{self, Market};
use vega_testkit::fixtures::{anchors, uvxy_chain};

const DEC: usize = 0;

/// F3 as call-price slices, Dec then Jan.
fn f3() -> Vec<Slice> {
    let chain = uvxy_chain();
    let snapshot = &chain.snapshot;
    let as_of = snapshot.as_of();
    let spot = snapshot.spot().as_f64();
    let rate = chain.model.rate;
    snapshot
        .slices()
        .iter()
        .map(|slice| {
            let years = slice.expiry().year_fraction(as_of.date_naive());
            let forward = spot * (rate * years).exp();
            let discount = (-rate * years).exp();
            let quotes = slice
                .calls()
                .rows()
                .filter_map(|call| {
                    let strike = call.contract.strike;
                    let k = strike.as_f64();
                    let (row, shift) = if k >= forward {
                        (call, 0.0)
                    } else {
                        (slice.puts().get(strike)?, discount * (forward - k))
                    };
                    let q = row.quote;
                    if q.quality(as_of, TimeDelta::seconds(30)) != QuoteQuality::TwoSided {
                        return None;
                    }
                    Some(BandQuote {
                        strike: k,
                        bid: q.bid().as_f64() + shift,
                        ask: q.ask().as_f64() + shift,
                        mid: q.mid().as_f64() + shift,
                    })
                })
                .collect();
            Slice {
                years,
                forward,
                discount,
                quotes,
            }
        })
        .collect()
}

fn index(slice: &Slice, strike: f64) -> usize {
    slice
        .quotes
        .iter()
        .position(|q| q.strike == strike)
        .unwrap()
}

/// F3 with the Dec 30 call's mid raised by 0.20 and its band set to
/// `half_band` either side of the new mid.
fn bumped(half_band: f64) -> Vec<Slice> {
    let mut slices = f3();
    let i = index(&slices[DEC], 30.0);
    let q = &mut slices[DEC].quotes[i];
    q.mid += 0.20;
    q.bid = q.mid - half_band;
    q.ask = q.mid + half_band;
    slices
}

fn involves_dec_30(v: &arbitrage::Violation) -> bool {
    v.points.iter().any(|p| p.slice == DEC && p.strike == 30.0)
}

// Check 1

#[test]
fn m2_05_f3_mids_are_free_of_arbitrage_and_repair_leaves_them() {
    let slices = f3();
    assert!(
        slices.iter().all(|s| s.quotes.len() >= 30),
        "F3 has its strikes"
    );
    assert_eq!(violations(&slices, &mids(&slices), TOLERANCE), vec![]);
    let repaired = repair(&slices).unwrap();
    let largest = mids(&slices)
        .iter()
        .flatten()
        .zip(repaired.prices.iter().flatten())
        .map(|(m, p)| (p - m).abs())
        .fold(0.0, f64::max);
    assert!(largest < 1e-12, "{largest}");
    assert_eq!(repaired.adjustment, 0.0);
}

// Check 2

#[test]
fn m2_05_a_rich_dec_30_call_is_the_only_culprit() {
    let slices = bumped(0.25);
    let found = violations(&slices, &mids(&slices), TOLERANCE);
    assert!(!found.is_empty());
    for v in &found {
        assert!(involves_dec_30(v), "{v:?} does not involve the Dec 30 call");
    }
    assert!(found.iter().any(|v| v.kind == Kind::Butterfly));
    eprintln!(
        "m2_05: the rich Dec 30 call breaks {} conditions: {:?}",
        found.len(),
        found.iter().map(|v| v.kind).collect::<Vec<_>>()
    );
}

// Check 3

#[test]
fn m2_05_repair_mends_every_condition_inside_the_bands_at_the_lp_optimum() {
    let slices = bumped(0.25);
    let repaired = repair(&slices).unwrap();
    assert_eq!(violations(&slices, &repaired.prices, 1e-9), vec![]);
    for (slice, prices) in slices.iter().zip(&repaired.prices) {
        for (q, p) in slice.quotes.iter().zip(prices) {
            assert!(
                q.bid <= *p && *p <= q.ask,
                "{} outside [{}, {}] at {}",
                p,
                q.bid,
                q.ask,
                q.strike
            );
        }
    }
    let optimum = anchors().number("m2_05.dec30_bump_0_20_optimum");
    assert!(
        (repaired.adjustment - optimum).abs() <= 1e-6,
        "adjustment {} vs the golden {optimum}",
        repaired.adjustment
    );
    // The mend is the Dec 30 call coming down: nothing else moves.
    let i = index(&slices[DEC], 30.0);
    let moved: Vec<(usize, f64)> = mids(&slices)
        .iter()
        .zip(&repaired.prices)
        .enumerate()
        .flat_map(|(s, (m, p))| {
            m.iter()
                .zip(p)
                .zip(&slices[s].quotes)
                .filter(|((m, p), _)| (*p - *m).abs() > 1e-9)
                .map(move |(_, q)| (s, q.strike))
        })
        .collect();
    assert_eq!(moved, [(DEC, slices[DEC].quotes[i].strike)]);
}

// Check 4

#[test]
fn m2_05_bands_too_tight_to_mend_are_infeasible_and_change_nothing() {
    let slices = bumped(0.01);
    match repair(&slices) {
        Err(RepairError::Infeasible { violations, prices }) => {
            assert!(!violations.is_empty());
            assert!(violations.iter().all(involves_dec_30), "{violations:?}");
            assert_eq!(prices, mids(&slices));
        }
        other => panic!("expected Infeasible, got {other:?}"),
    }
}

// Check 5

#[test]
fn m2_05_less_total_variance_further_out_is_a_calendar_violation() {
    let market = Market {
        spot: 23.41,
        rate: 0.04,
        carry_yield: 0.0,
    };
    let (t_dec, t_jan) = (21.0 / 365.0, 49.0 / 365.0);
    // Jan's vol at strike 24 such that its total variance is a fifth below
    // Dec's: σ² · 49 = 0.8 · 1.00² · 21.
    let low = (0.8 * 21.0 / 49.0_f64).sqrt();
    let slice = |years: f64, vol_at: &dyn Fn(f64) -> f64| {
        let forward = market.forward(years);
        let discount = market.discount(years);
        Slice {
            years,
            forward,
            discount,
            quotes: (15..=35)
                .map(|k| {
                    let k = f64::from(k);
                    let price = if k >= forward {
                        black::price(Call, &market, k, vol_at(k), years)
                    } else {
                        let put = black::price(Put, &market, k, vol_at(k), years);
                        call_equivalent(put, k, forward, discount)
                    };
                    BandQuote {
                        strike: k,
                        bid: price - 0.001,
                        ask: price + 0.001,
                        mid: price,
                    }
                })
                .collect(),
        }
    };
    let flat = |_k: f64| 1.0;
    let dented = move |k: f64| if k == 24.0 { low } else { 1.0 };
    let clean = vec![slice(t_dec, &flat), slice(t_jan, &flat)];
    assert_eq!(violations(&clean, &mids(&clean), TOLERANCE), vec![]);

    let slices = vec![slice(t_dec, &flat), slice(t_jan, &dented)];
    let found = violations(&slices, &mids(&slices), TOLERANCE);
    let calendar: Vec<_> = found.iter().filter(|v| v.kind == Kind::Calendar).collect();
    assert!(!calendar.is_empty(), "{found:?}");
    assert!(
        calendar
            .iter()
            .all(|v| v.points.iter().any(|p| p.slice == 1 && p.strike == 24.0)),
        "{calendar:?}"
    );
}

#[test]
fn m2_05_malformed_slices_are_refused() {
    let mut slices = f3();
    slices.swap(0, 1);
    assert!(matches!(repair(&slices), Err(RepairError::Invalid(_))));
    let mut slices = f3();
    slices[0].quotes.swap(3, 4);
    assert!(matches!(repair(&slices), Err(RepairError::Invalid(_))));
}
