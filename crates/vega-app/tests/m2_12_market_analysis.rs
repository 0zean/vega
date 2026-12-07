//! Plan unit M2-12: analysis on the market's own forwards, surface and
//! American pricer, app side. Check numbers refer to docs/PLAN.md; checks 3,
//! 5 and 6 are shell tests in `apps/desktop/src-tauri`, check 7 a Vitest
//! test in `apps/desktop/ui`.
//!
//! The chain is M2-04's synthetic American one: every mid an American
//! value at one vol (1.00) and carry, quoted a cent either side, strikes 15
//! to 35 on F3's two expiries, contracts worth under two cents left out.

use std::str::FromStr;
use std::sync::Arc;

use vega_analytics::dynamics::{StickyStrike, VolFn};
use vega_analytics::forward::{CarryCurve, ExpiryForward};
use vega_analytics::grid::SpotGrid;
use vega_analytics::market::{ExpiryQuotes, MarketModel, SliceQuotes, SurfaceQuality, VolQuote};
use vega_analytics::multi_expiry::{MultiExpiryProfile, RateCurve, SurfaceMarket};
use vega_analytics::pricer::{BlackScholes, LeisenReimer, MarketPoint, OptionTerms, Pricer};
use vega_app::analysis::{
    Analysis, AnalysisRequest, Entry, MarketParams, ModelChoice, PricerModel, analyze,
};
use vega_domain::Right::{self, Call, Put};
use vega_domain::{
    ChainEntry, ChainSnapshot, Decimal, ExerciseStyle, Expiry, Money, Price, Quote, Stat, Strategy,
    TimeDelta, Timestamp, market_date,
};
use vega_testkit::strategies::{dec_expiry, jan_expiry, leg, option, symbol};

const SPOT: f64 = 23.41;
const STALE: TimeDelta = TimeDelta::minutes(15);
/// The F4 table's spots.
const SPOTS: [f64; 8] = [15.0, 20.0, 23.41, 25.0, 30.0, 33.0, 40.0, 50.0];

fn as_of() -> Timestamp {
    Timestamp::from_str("2026-11-27T21:00:00Z").unwrap()
}

fn dec(x: f64) -> Decimal {
    Decimal::from_str(&format!("{x:.6}")).unwrap()
}

fn tree() -> LeisenReimer {
    LeisenReimer::default()
}

/// American value per share at vol 1.00 and carry `q`.
fn american(right: Right, strike: f64, years: f64, q: f64) -> f64 {
    let terms = OptionTerms {
        right,
        style: ExerciseStyle::American,
        strike,
        years,
    };
    let at = MarketPoint {
        spot: SPOT,
        rate: 0.04,
        carry_yield: q,
        vol: 1.0,
    };
    tree().value(&terms, &at)
}

/// The synthetic chain at carry `q`, keeping the contracts `keep` accepts.
fn chain_where(q: f64, keep: impl Fn(Expiry, Right) -> bool) -> ChainSnapshot {
    let today = market_date(as_of());
    let mut entries = Vec::new();
    for expiry in [dec_expiry(), jan_expiry()] {
        let years = expiry.year_fraction(today);
        for k in 15..=35 {
            for right in [Call, Put] {
                let mid = american(right, f64::from(k), years, q);
                if mid < 0.02 || !keep(expiry, right) {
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
        Price::parse("23.41").unwrap(),
        entries,
    )
    .unwrap()
}

fn chain(q: f64) -> ChainSnapshot {
    chain_where(q, |_, _| true)
}

fn model_of(chain: &ChainSnapshot) -> MarketModel {
    MarketModel::build(chain, RateCurve::flat(0.04).unwrap(), STALE).unwrap()
}

fn f4_shaped() -> Strategy {
    Strategy::new([
        leg("UVXY", dec_expiry(), "25", Call, -2),
        leg("UVXY", jan_expiry(), "30", Call, 3),
    ])
    .unwrap()
}

fn put_calendar() -> Strategy {
    Strategy::new([
        leg("UVXY", dec_expiry(), "20", Put, -1),
        leg("UVXY", jan_expiry(), "20", Put, 1),
    ])
    .unwrap()
}

const COST: &str = "100";

fn analysed(strategy: &Strategy, chain: &ChainSnapshot, model: MarketModel, q: f64) -> Analysis {
    let request = AnalysisRequest {
        strategy: strategy.clone(),
        entry: Entry::Cost(Money::parse(COST).unwrap()),
        market: MarketParams {
            vol: 1.0,
            rate: 0.04,
            carry_yield: q,
        },
        stale_after: STALE,
        evaluate_on: None,
        model: ModelChoice::default(),
        market_model: Some(Arc::new(model)),
        history: vega_domain::Stat::unavailable(vega_app::analysis::NO_HISTORY),
        etp: vega_domain::Stat::unavailable(vega_app::analysis::NOT_VOLATILITY_ETP),
    };
    analyze(&request, chain, as_of()).unwrap()
}

/// P&L on the analysis's horizon curve at `spot`, linear between grid points.
fn on_curve(analysis: &Analysis, spot: f64) -> f64 {
    let (grid, pnl) = (&analysis.grid, &analysis.at_horizon.pnl);
    let i = grid
        .partition_point(|&g| g <= spot)
        .clamp(1, grid.len() - 1);
    let w = (spot - grid[i - 1]) / (grid[i] - grid[i - 1]);
    pnl[i - 1] + w * (pnl[i] - pnl[i - 1])
}

/// The same strategy straight through M2-09's profile, flat vol 1.00 at
/// carry `q`, under `pricer`: its front-expiry P&L at `spots`, and its
/// breakevens on the analysis's grid.
fn direct<P: Pricer>(
    strategy: &Strategy,
    q: f64,
    pricer: P,
    spots: &[f64],
) -> (Vec<f64>, Vec<f64>) {
    let rates = RateCurve::flat(0.04).unwrap();
    let carry = CarryCurve::flat(q);
    let vols = VolFn {
        today: market_date(as_of()),
        spot: SPOT,
        vol: |_: f64, _: f64| 1.0,
    };
    let market = SurfaceMarket {
        rates: &rates,
        carry: &carry,
        vols: &vols,
        dynamics: &StickyStrike,
    };
    let profile =
        MultiExpiryProfile::new(strategy, Money::parse(COST).unwrap(), market, pricer).unwrap();
    let front = profile.at(dec_expiry().date()).unwrap();
    let years = dec_expiry().year_fraction(market_date(as_of()));
    let grid = SpotGrid::for_strategy(strategy, SPOT, 1.0, years).unwrap();
    (
        spots.iter().map(|&s| front.pnl_at(s)).collect(),
        front.breakevens(&grid),
    )
}

// Check 1

#[test]
fn m2_12_the_full_path_matches_the_direct_calculation_on_an_american_chain() {
    let chain = chain(0.30);
    let model = model_of(&chain);
    for e in model.expiries() {
        let q = *e.carry_yield.value().unwrap();
        assert!((q - 0.30).abs() <= 0.005, "{}: q {q}", e.expiry);
        assert!(!e.carry_assumed);
        assert_eq!(e.quality, SurfaceQuality::Fitted, "{}", e.expiry);
        assert!(e.quotes >= 10, "{}: {} quotes", e.expiry, e.quotes);
    }
    // Every quoted strike reads 1.00 off the surface at its own expiry.
    use vega_analytics::dynamics::ImpliedVols;
    for slice in chain.slices() {
        let days = slice.expiry().days_from(market_date(as_of())) as f64;
        for row in slice.calls().rows().chain(slice.puts().rows()) {
            let k = row.contract.strike.as_f64();
            let vol = model.vol(k, days);
            assert!((vol - 1.0).abs() <= 0.01, "{} K={k}: {vol}", slice.expiry());
        }
    }

    let strategy = f4_shaped();
    let analysis = analysed(&strategy, &chain, model, 0.30);
    assert_eq!(analysis.assumptions.pricer, PricerModel::LeisenReimer);
    let (want, breakevens) = direct(&strategy, 0.30, tree(), &SPOTS);
    let mut worst: f64 = 0.0;
    for (spot, want) in SPOTS.iter().zip(&want) {
        let got = on_curve(&analysis, *spot);
        worst = worst.max((got - want).abs());
        assert!((got - want).abs() <= 2.0, "spot {spot}: {got} vs {want}");
    }
    let got: Vec<f64> = analysis
        .breakevens
        .iter()
        .map(|b| f64::try_from(*b).unwrap())
        .collect();
    assert_eq!(got.len(), breakevens.len(), "{got:?} vs {breakevens:?}");
    for (g, w) in got.iter().zip(&breakevens) {
        assert!((g - w).abs() <= 0.05, "breakeven {g} vs {w}");
    }
    eprintln!(
        "m2_12: the full path is within ${worst:.3} of the direct calculation at the F4 spots"
    );
}

// Check 2

#[test]
fn m2_12_puts_are_valued_with_early_exercise() {
    let chain = chain(0.0);
    let model = model_of(&chain);
    let strategy = put_calendar();
    let analysis = analysed(&strategy, &chain, model.clone(), 0.0);
    assert_eq!(analysis.assumptions.pricer, PricerModel::LeisenReimer);

    // The same position on the same model, priced with Black-76: the Dec
    // put is intrinsic either way, so the gap is the Jan put's.
    let rates = model.rates().clone();
    let market = SurfaceMarket {
        rates: &rates,
        carry: model.carry(),
        vols: &model,
        dynamics: &StickyStrike,
    };
    let black =
        MultiExpiryProfile::new(&strategy, Money::parse(COST).unwrap(), market, BlackScholes)
            .unwrap();
    let front = black.at(dec_expiry().date()).unwrap();
    let mut checked = 0;
    for (spot, tree_pnl) in analysis.grid.iter().zip(&analysis.at_horizon.pnl) {
        if *spot >= 20.0 {
            continue;
        }
        let premium = tree_pnl - front.pnl_at(*spot);
        assert!(premium > 0.0, "spot {spot}: early exercise adds {premium}");
        checked += 1;
    }
    assert!(checked >= 50, "{checked}");
}

// Check 4

/// A W-shaped smile no eSSVI slice can follow, around the Jan forward.
fn w_shaped() -> Vec<VolQuote> {
    (-8..=8)
        .map(|i| {
            let k = 0.05 * f64::from(i);
            let vol = 1.0 + 0.6 * (k / 0.2).powi(2) * (1.0 - (k / 0.4).powi(2)).abs();
            VolQuote {
                log_moneyness: k,
                bid: vol - 0.005,
                ask: vol + 0.005,
                mid: vol,
            }
        })
        .collect()
}

#[test]
fn m2_12_assumed_carry_and_a_fallback_smile_are_reported_not_fatal() {
    // Dec without puts: no pairs, so its carry is assumed zero.
    let sparse = chain_where(0.0, |expiry, right| expiry != dec_expiry() || right == Call);
    let model = model_of(&sparse);
    let dec_market = &model.expiries()[0];
    assert!(dec_market.carry_assumed);
    assert_eq!(dec_market.carry_yield, Stat::unavailable("too_few_pairs"));
    assert_eq!(
        dec_market.quality,
        SurfaceQuality::Fitted,
        "its calls still fit"
    );
    let analysis = analysed(&f4_shaped(), &sparse, model, 0.0);
    let reported = analysis.assumptions.market.as_ref().unwrap();
    assert!(reported[0].carry_assumed && !reported[1].carry_assumed);

    // Jan's smile replaced by a W: the fit is rejected and the surface
    // uses its quotes.
    let chain = chain(0.0);
    let today = market_date(as_of());
    let rates = RateCurve::flat(0.04).unwrap();
    let forwards: Vec<ExpiryForward> =
        vega_analytics::forward::implied_forwards(&chain, &rates, STALE);
    let mut quotes: Vec<Option<ExpiryQuotes>> = Vec::new();
    for f in &forwards {
        let years = f.days as f64 / Expiry::DAYS_PER_YEAR;
        let smile = if f.expiry == jan_expiry() {
            w_shaped()
        } else {
            // Dec: a flat 1.00 smile on its quoted range.
            (-4..=4)
                .map(|i| VolQuote {
                    log_moneyness: 0.05 * f64::from(i),
                    bid: 0.995,
                    ask: 1.005,
                    mid: 1.0,
                })
                .collect()
        };
        quotes.push(Some(ExpiryQuotes {
            expiry: f.expiry,
            quotes: SliceQuotes {
                years,
                quotes: smile,
            },
        }));
    }
    let model = MarketModel::from_parts(today, SPOT, rates, forwards, quotes).unwrap();
    let qualities: Vec<SurfaceQuality> = model.expiries().iter().map(|e| e.quality).collect();
    assert_eq!(
        qualities,
        [SurfaceQuality::Fitted, SurfaceQuality::Fallback]
    );
    let analysis = analysed(&f4_shaped(), &chain, model, 0.0);
    let reported = analysis.assumptions.market.as_ref().unwrap();
    assert_eq!(reported[1].quality, SurfaceQuality::Fallback);
    assert!(analysis.max_loss_range.is_some());
}
