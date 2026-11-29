//! Plan unit M2-04: implied forward and carry. Check numbers refer to
//! docs/PLAN.md.

use std::str::FromStr;

use vega_analytics::forward::{ExpiryForward, MIN_PAIRS, TOO_FEW_PAIRS, implied_forwards};
use vega_domain::Right::{self, Call, Put};
use vega_domain::{
    ChainEntry, ChainSnapshot, Decimal, Price, Quote, Stat, TimeDelta, Timestamp, market_date,
};
use vega_quant::american;
use vega_quant::black::Market;
use vega_quant::rates::RateCurve;
use vega_testkit::fixtures::uvxy_chain;
use vega_testkit::strategies::{dec_expiry, jan_expiry, option};

const STALE: TimeDelta = TimeDelta::minutes(15);

fn curve() -> RateCurve {
    RateCurve::flat(0.04).unwrap()
}

fn as_of() -> Timestamp {
    Timestamp::from_str("2026-11-27T21:00:00Z").unwrap()
}

fn dec(x: f64) -> Decimal {
    Decimal::from_str(&format!("{x:.6}")).unwrap()
}

/// A UVXY chain whose mids are American values at one vol and carry, each
/// quoted a cent either side; strikes 15 to 35 on F3's two expiries. A
/// contract worth under two cents is left out.
fn american_chain(carry_yield: f64, corrupt: Option<(Right, f64, f64)>) -> ChainSnapshot {
    let market = Market {
        spot: 23.41,
        rate: 0.04,
        carry_yield,
    };
    let today = market_date(as_of());
    let mut entries = Vec::new();
    for expiry in [dec_expiry(), jan_expiry()] {
        let years = expiry.year_fraction(today);
        for k in 15..=35 {
            for right in [Call, Put] {
                let mut mid = american::value(right, &market, f64::from(k), 1.0, years, 201);
                if mid < 0.02 {
                    continue;
                }
                if let Some((r, strike, by)) = corrupt
                    && r == right
                    && strike == f64::from(k)
                    && expiry == dec_expiry()
                {
                    mid += by;
                }
                let quote = Quote::new(dec(mid - 0.01), dec(mid + 0.01), as_of()).unwrap();
                entries.push(ChainEntry {
                    contract: option("UVXY", expiry, &k.to_string(), right),
                    quote,
                });
            }
        }
    }
    ChainSnapshot::new(
        vega_testkit::strategies::symbol("UVXY"),
        as_of(),
        Price::parse("23.41").unwrap(),
        entries,
    )
    .unwrap()
}

fn carry(f: &ExpiryForward) -> f64 {
    *f.carry_yield
        .value()
        .unwrap_or_else(|| panic!("{}: {:?}", f.expiry, f.carry_yield))
}

/// What spot and the rate give with a carry `q`, on F3's day count.
fn forward_at(expiry: vega_domain::Expiry, q: f64) -> f64 {
    let years = expiry.year_fraction(market_date(as_of()));
    23.41 * ((0.04 - q) * years).exp()
}

fn assert_recovers(chain: &ChainSnapshot, q: f64) {
    for f in implied_forwards(chain, &curve(), STALE) {
        let got = carry(&f);
        assert!((got - q).abs() <= 0.005, "{}: q {got} vs {q}", f.expiry);
        let want = forward_at(f.expiry, q);
        assert!(
            (f.forward / want - 1.0).abs() <= 0.001,
            "{}: forward {} vs {want}",
            f.expiry,
            f.forward
        );
        assert!(!f.assumed);
        assert!(f.pairs >= MIN_PAIRS);
        assert_eq!(f.rate, 0.04);
    }
}

// Check 1

#[test]
fn m2_04_a_synthetic_american_chain_gives_back_its_borrow_cost() {
    let chain = american_chain(0.30, None);
    assert_recovers(&chain, 0.30);
    let forwards = implied_forwards(&chain, &curve(), STALE);
    eprintln!(
        "m2_04: q 0.30 recovered as {:.5} (Dec) and {:.5} (Jan) from {} and {} pairs",
        carry(&forwards[0]),
        carry(&forwards[1]),
        forwards[0].pairs,
        forwards[1].pairs
    );
    // The borrow puts the forward below spot.
    assert!(forwards.iter().all(|f| f.forward < 23.41));
}

// Check 2

#[test]
fn m2_04_f3_has_no_carry_and_its_forwards() {
    let chain = uvxy_chain().snapshot;
    let forwards = implied_forwards(&chain, &curve(), STALE);
    assert_eq!(forwards.len(), 2);
    for (f, want) in forwards.iter().zip([23.4639, 23.5360]) {
        let q = carry(f);
        assert!(q.abs() <= 0.005, "{}: q {q}", f.expiry);
        assert!(
            (f.forward - want).abs() <= 0.01,
            "{}: forward {}",
            f.expiry,
            f.forward
        );
        assert!(!f.assumed);
    }
    eprintln!(
        "m2_04: F3 q {:.5} / {:.5}, forwards {:.4} / {:.4}",
        carry(&forwards[0]),
        carry(&forwards[1]),
        forwards[0].forward,
        forwards[1].forward
    );
}

// Check 3

#[test]
fn m2_04_one_pair_off_by_fifty_cents_moves_nothing() {
    for right in [Call, Put] {
        for strike in [23.0, 24.0] {
            let chain = american_chain(0.30, Some((right, strike, 0.50)));
            assert_recovers(&chain, 0.30);
        }
    }
    // F3 with its Dec 23 call fifty cents rich.
    let f3 = uvxy_chain().snapshot;
    let entries = f3.slices().iter().flat_map(|slice| {
        let expiry = slice.expiry();
        [Call, Put].into_iter().flat_map(move |right| {
            slice.side(right).rows().map(move |row| {
                let mut quote = row.quote;
                if expiry == dec_expiry() && right == Call && row.contract.strike.as_f64() == 23.0 {
                    let bump = Decimal::from_str("0.50").unwrap();
                    quote = Quote::new(
                        quote.bid().value() + bump,
                        quote.ask().value() + bump,
                        quote.at(),
                    )
                    .unwrap();
                }
                ChainEntry {
                    contract: row.contract.clone(),
                    quote,
                }
            })
        })
    });
    let corrupted = ChainSnapshot::new(
        f3.underlying().clone(),
        f3.as_of(),
        f3.spot(),
        entries.collect::<Vec<_>>(),
    )
    .unwrap();
    for (f, want) in implied_forwards(&corrupted, &curve(), STALE)
        .iter()
        .zip([23.4639, 23.5360])
    {
        assert!(carry(f).abs() <= 0.005, "{}", f.expiry);
        assert!((f.forward - want).abs() <= 0.01, "{}", f.expiry);
    }
}

// Check 4

#[test]
fn m2_04_too_few_pairs_assumes_no_carry_and_says_so() {
    let full = american_chain(0.30, None);
    // Keep only two strikes with both a call and a put.
    let kept = full
        .slices()
        .iter()
        .flat_map(|slice| {
            [Call, Put].into_iter().flat_map(move |right| {
                slice.side(right).rows().filter_map(move |row| {
                    let k = row.contract.strike.as_f64();
                    let keep = k == 23.0 || k == 24.0 || right == Call;
                    keep.then(|| ChainEntry {
                        contract: row.contract.clone(),
                        quote: row.quote,
                    })
                })
            })
        })
        .collect::<Vec<_>>();
    let sparse =
        ChainSnapshot::new(full.underlying().clone(), full.as_of(), full.spot(), kept).unwrap();
    for f in implied_forwards(&sparse, &curve(), STALE) {
        assert_eq!(
            f.carry_yield,
            Stat::unavailable(TOO_FEW_PAIRS),
            "{}",
            f.expiry
        );
        assert!(f.assumed);
        assert_eq!(f.pairs, 0);
        let want = forward_at(f.expiry, 0.0);
        assert!((f.forward - want).abs() <= 1e-12, "{} vs {want}", f.forward);
    }
}
