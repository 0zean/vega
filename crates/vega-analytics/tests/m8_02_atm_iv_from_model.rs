//! Plan unit M8-02: ATM IV and IV30 from the market model. Check numbers
//! refer to docs/PLAN.md; the archive's side (check 4) and the shell's are
//! `apps/desktop/src-tauri/tests/m8_02_live_iv.rs`.
//!
//! The chain is M2-04's: UVXY options whose mids are American values at
//! σ = 1.00 on a 4% rate and a 30% borrow cost, quoted a cent either side.

use std::str::FromStr;

use vega_analytics::baseline::{
    AtmSource, IV_METHOD_MODEL, IV_METHOD_QUOTES, Rates, atm_iv, baseline, baseline_on,
};
use vega_analytics::market::{MarketModel, SurfaceQuality};
use vega_domain::Right::{Call, Put};
use vega_domain::{
    ChainEntry, ChainSnapshot, Decimal, Expiry, Price, Quote, TimeDelta, Timestamp, market_date,
};
use vega_quant::american;
use vega_quant::black::Market;
use vega_quant::rates::RateCurve;
use vega_testkit::strategies::{dec_expiry, jan_expiry, option, symbol};

const STALE: TimeDelta = TimeDelta::minutes(15);
const SPOTS: [f64; 4] = [23.05, 23.41, 23.60, 23.95];

fn as_of() -> Timestamp {
    Timestamp::from_str("2026-11-27T21:00:00Z").unwrap()
}

fn dec(x: f64) -> Decimal {
    Decimal::from_str(&format!("{x:.6}")).unwrap()
}

/// The chain at `spot`, with strikes 15 to 35 on both expiries. `keep`
/// says which of an expiry's strikes are listed.
fn american_chain(spot: f64, keep: impl Fn(Expiry, i32) -> bool) -> ChainSnapshot {
    let market = Market {
        spot,
        rate: 0.04,
        carry_yield: 0.30,
    };
    let today = market_date(as_of());
    let mut entries = Vec::new();
    for expiry in [dec_expiry(), jan_expiry()] {
        let years = expiry.year_fraction(today);
        for k in (15..=35).filter(|&k| keep(expiry, k)) {
            for right in [Call, Put] {
                let mid = american::value(right, &market, f64::from(k), 1.0, years, 201);
                if mid < 0.02 {
                    continue;
                }
                entries.push(ChainEntry {
                    contract: option("UVXY", expiry, &k.to_string(), right),
                    quote: Quote::new(dec(mid - 0.01), dec(mid + 0.01), as_of()).unwrap(),
                });
            }
        }
    }
    ChainSnapshot::new(
        symbol("UVXY"),
        as_of(),
        Price::new(dec(spot)).unwrap(),
        entries,
    )
    .unwrap()
}

fn model_of(chain: &ChainSnapshot) -> MarketModel {
    MarketModel::build(chain, RateCurve::flat(0.04).unwrap(), STALE).unwrap()
}

// Check 1

#[test]
fn m8_02_each_expirys_atm_iv_is_the_vol_the_chain_was_made_at_wherever_spot_sits() {
    for spot in SPOTS {
        let chain = american_chain(spot, |_, _| true);
        let figures = baseline_on(&chain, &model_of(&chain), STALE);
        assert_eq!(figures.iv_method, IV_METHOD_MODEL);
        for e in &figures.expiries {
            let atm = e.atm_iv.value().expect("an ATM vol");
            assert!(
                (atm.vol - 1.0).abs() <= 0.01,
                "spot {spot}, {:?}: {}",
                e.expiry,
                atm.vol
            );
            assert_eq!(e.source, AtmSource::Surface);
            // Read at the forward the chain implies, below spot on a 30%
            // borrow cost.
            assert!(atm.forward < spot, "{} at spot {spot}", atm.forward);
        }
    }
}

#[test]
fn m8_02_the_first_method_misreads_the_same_chain_as_spot_moves_between_strikes() {
    // What M8-02 replaces: quotes around a forward on an assumed zero
    // carry, solved as European. On this chain it is off by several vol
    // points, and by a different amount at each spot.
    let assumed = Rates {
        rate: 0.04,
        carry_yield: 0.0,
    };
    let mut december = Vec::new();
    for spot in SPOTS {
        let chain = american_chain(spot, |_, _| true);
        let figures = baseline(&chain, assumed, STALE);
        assert_eq!(figures.iv_method, IV_METHOD_QUOTES);
        assert_eq!(figures.expiries[0].source, AtmSource::Quotes);
        december.push(figures.expiries[0].atm_iv.value().unwrap().vol);
    }
    let (low, high) = december
        .iter()
        .fold((f64::MAX, f64::MIN), |(l, h), &v| (l.min(v), h.max(v)));
    println!("m8_02: the first method reads December as {december:?}");
    assert!(
        december.iter().any(|v| (v - 1.0).abs() > 0.02),
        "{december:?}"
    );
    assert!(high - low > 0.02, "{december:?}");
}

// Check 2

#[test]
fn m8_02_iv30_on_that_chain_is_the_vol_it_was_made_at() {
    for spot in SPOTS {
        let chain = american_chain(spot, |_, _| true);
        let iv30 = *baseline_on(&chain, &model_of(&chain), STALE)
            .iv30
            .value()
            .expect("an IV30");
        assert!((iv30 - 1.0).abs() <= 0.01, "spot {spot}: {iv30}");
    }
}

// Check 3

#[test]
fn m8_02_an_expiry_missing_from_the_surface_takes_its_quotes_on_its_implied_carry_and_says_so() {
    // January lists only 23 and 24: two out-of-the-money quotes, too few
    // for a smile, so it is not on the surface.
    let chain = american_chain(23.41, |expiry, k| {
        expiry == dec_expiry() || k == 23 || k == 24
    });
    let model = model_of(&chain);
    let january = model
        .expiries()
        .iter()
        .find(|e| e.expiry == jan_expiry())
        .unwrap();
    assert_eq!(january.quality, SurfaceQuality::Missing);

    let figures = baseline_on(&chain, &model, STALE);
    assert_eq!(figures.expiries[0].source, AtmSource::Surface);
    let jan = &figures.expiries[1];
    assert_eq!(jan.expiry, jan_expiry());
    assert_eq!(jan.source, AtmSource::QuotesOnImpliedCarry);
    // It is M1-09's reading on the model's rate and this expiry's carry.
    let rates = Rates {
        rate: 0.04,
        carry_yield: january.carry_yield.value().copied().unwrap_or(0.0),
    };
    assert_eq!(jan.atm_iv, atm_iv(&chain, jan_expiry(), rates, STALE));
    assert!(jan.atm_iv.value().is_some());
    // IV30 still has both expiries to interpolate between.
    assert!(figures.iv30.value().is_some());
    assert_eq!(figures.iv_method, IV_METHOD_MODEL);
}

#[test]
fn m8_02_a_fitted_chain_flags_nothing() {
    let chain = american_chain(23.41, |_, _| true);
    let figures = baseline_on(&chain, &model_of(&chain), STALE);
    assert!(
        figures
            .expiries
            .iter()
            .all(|e| e.source == AtmSource::Surface)
    );
}
