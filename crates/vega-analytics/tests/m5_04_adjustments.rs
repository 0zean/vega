//! Plan unit M5-04: adjustment candidates and ranking. Check numbers refer
//! to docs/PLAN.md; the golden is `m5_04` in `fixtures/goldens/anchors.json`,
//! replayed independently by the goldens generator.

use std::str::FromStr;

use vega_analytics::adjusted_delta::{Scaling, SpotVol, adjusted_delta};
use vega_analytics::adjustments::{Candidate, Inputs, Kind, RiskModel, candidates, rank};
use vega_analytics::dynamics::{StickyStrike, VolFn};
use vega_analytics::forward::CarryCurve;
use vega_analytics::multi_expiry::{MultiExpiryProfile, SurfaceMarket};
use vega_analytics::pricer::BlackScholes;
use vega_domain::{
    ChainSnapshot, Decimal, Instrument, Money, NaiveDate, OccSymbol, Permissions, Right, Strategy,
};
use vega_quant::rates::RateCurve;
use vega_testkit::fixtures::{anchors, uvxy_chain};
use vega_testkit::strategies::{dec_expiry, f4, jan_expiry, leg};

const SPOT: f64 = 23.41;

fn today() -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 11, 27).unwrap()
}

const LEVEL_3: Permissions = Permissions {
    options_level: 3,
    shares_held: 0,
};

/// `body` with F3's market today: flat 1.00 vols, r = 0.04, q = 0.
fn with_market<R>(body: impl FnOnce(SurfaceMarket<'_>) -> R) -> R {
    let rates = RateCurve::flat(0.04).unwrap();
    let vols = VolFn {
        today: today(),
        spot: SPOT,
        vol: |_: f64, _: f64| 1.00,
    };
    let carry = CarryCurve::flat(0.0);
    body(SurfaceMarket {
        rates: &rates,
        carry: &carry,
        vols: &vols,
        dynamics: &StickyStrike,
    })
}

/// M5-02's adjusted delta today, c = 0.02 per $ scaled by tenor.
fn adjusted(position: &Strategy) -> f64 {
    with_market(|market| {
        let profile = MultiExpiryProfile::new(position, Money::ZERO, market, BlackScholes).unwrap();
        let greeks = profile.at(today()).unwrap().greeks_at(SPOT);
        let response = SpotVol {
            per_dollar: 0.02,
            scaling: Scaling::TenorScaled,
        };
        adjusted_delta(&greeks, &response).adjusted
    })
}

fn inputs<'a>(position: &'a Strategy, chain: &'a ChainSnapshot) -> Inputs<'a> {
    Inputs {
        position,
        chain,
        delta_shares: adjusted(position),
        borrowable: true,
        permissions: LEVEL_3,
        fill: Decimal::from_str("0.5").unwrap(),
        share_half_spread: Decimal::from_str("0.01").unwrap(),
    }
}

fn kind_name(kind: Kind) -> &'static str {
    match kind {
        Kind::Shares => "shares",
        Kind::RollDown => "roll_down",
        Kind::RollUp => "roll_up",
        Kind::AddLong => "add_long",
        Kind::RemoveLong => "remove_long",
        Kind::CloseHalf => "close_half",
        Kind::CloseAll => "close_all",
    }
}

/// A candidate's trades as the golden writes them: symbol and quantity.
fn trades(candidate: &Candidate) -> Vec<(String, i64)> {
    candidate
        .trades
        .iter()
        .map(|(instrument, n)| {
            let name = match instrument {
                Instrument::Option(c) => {
                    OccSymbol::new(c.underlying.clone(), c.expiry, c.right, c.strike)
                        .unwrap()
                        .to_string()
                }
                Instrument::Shares(symbol) => symbol.to_string(),
            };
            (name, *n)
        })
        .collect()
}

fn golden_rows() -> Vec<serde_json_free::Row> {
    serde_json_free::rows()
}

/// Reading the golden's list of records without naming serde_json.
mod serde_json_free {
    use vega_testkit::fixtures::anchors;

    pub struct Row {
        pub kind: String,
        pub trades: Vec<(String, i64)>,
        pub cash: String,
        pub friction: String,
        pub cvar: f64,
        pub variance: f64,
    }

    pub fn rows() -> Vec<Row> {
        let a = anchors();
        a.value("m5_04.candidates")
            .as_array()
            .unwrap()
            .iter()
            .map(|r| Row {
                kind: r["kind"].as_str().unwrap().to_string(),
                trades: r["trades"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|t| (t[0].as_str().unwrap().to_string(), t[1].as_i64().unwrap()))
                    .collect(),
                cash: r["cash"].as_str().unwrap().to_string(),
                friction: r["friction"].as_str().unwrap().to_string(),
                cvar: r["cvar"].as_f64().unwrap(),
                variance: r["variance"].as_f64().unwrap(),
            })
            .collect()
    }
}

fn f4_candidates() -> Vec<Candidate> {
    let chain = uvxy_chain().snapshot;
    let position = f4();
    candidates(&inputs(&position, &chain)).unwrap()
}

// Check 1

#[test]
fn m5_04_f4_candidates_are_the_golden_list_in_order() {
    let got = f4_candidates();
    let want = golden_rows();
    let kinds: Vec<&str> = got.iter().map(|c| kind_name(c.kind)).collect();
    let golden: Vec<&str> = want.iter().map(|r| r.kind.as_str()).collect();
    assert_eq!(kinds, golden);
    assert_eq!(
        golden,
        [
            "shares",
            "roll_down",
            "roll_up",
            "add_long",
            "remove_long",
            "close_half",
            "close_all"
        ]
    );
    for (c, r) in got.iter().zip(&want) {
        assert_eq!(trades(c), r.trades, "{}", c.label);
    }
    // Adjusted delta 9.99 shares: sell 10.
    assert!((adjusted(&f4()) - anchors().number("m5_04.adjusted_delta")).abs() < 1e-9);
    assert_eq!(got[0].label, "Sell 10 UVXY");
}

// Check 2

#[test]
fn m5_04_hard_to_borrow_offers_no_short_shares() {
    let chain = uvxy_chain().snapshot;
    let position = f4();
    let hard = Inputs {
        borrowable: false,
        ..inputs(&position, &chain)
    };
    let got = candidates(&hard).unwrap();
    assert!(got.iter().all(|c| c.kind != Kind::Shares));
    assert!(got.iter().all(|c| {
        c.trades
            .iter()
            .all(|(i, n)| !matches!(i, Instrument::Shares(_)) || *n > 0)
    }));
    // The option candidates are all still there.
    assert_eq!(got.len(), 6);

    // Buying shares is still offered: it shorts nothing.
    let short_delta = Inputs {
        delta_shares: -7.4,
        ..hard
    };
    let got = candidates(&short_delta).unwrap();
    assert_eq!(got[0].kind, Kind::Shares);
    assert_eq!(got[0].label, "Buy 7 UVXY");
}

// Check 3

#[test]
fn m5_04_each_cost_is_its_legs_at_mid_plus_or_minus_half_a_half_spread() {
    let got = f4_candidates();
    for (c, r) in got.iter().zip(golden_rows()) {
        assert_eq!(c.cash, Decimal::from_str(&r.cash).unwrap(), "{}", c.label);
        assert_eq!(
            c.friction,
            Decimal::from_str(&r.friction).unwrap(),
            "{}",
            c.label
        );
        assert!(c.friction >= Decimal::ZERO);
    }
    // By hand for the roll down: buy 2 Dec 25C, sell 2 Dec 24C.
    let chain = uvxy_chain().snapshot;
    let side = |strike: &str| {
        let row = chain
            .get(
                dec_expiry(),
                vega_domain::Strike::parse(strike).unwrap(),
                Right::Call,
            )
            .unwrap();
        (row.quote.bid().value(), row.quote.ask().value())
    };
    let fill = |(bid, ask): (Decimal, Decimal), buy: bool| {
        let mid = (bid + ask) / Decimal::TWO;
        let quarter = (ask - bid) / Decimal::from(4);
        if buy { mid + quarter } else { mid - quarter }
    };
    let hundred = Decimal::ONE_HUNDRED;
    let by_hand = Decimal::TWO * hundred * fill(side("25"), true)
        - Decimal::TWO * hundred * fill(side("24"), false);
    assert_eq!(got[1].cash, by_hand);
}

fn risk_model<'a>(market: SurfaceMarket<'a>) -> RiskModel<'a> {
    RiskModel {
        market,
        horizon: dec_expiry().date(),
        vol: 1.00,
        rate: 0.04,
        carry_yield: 0.0,
        years: 21.0 / 365.0,
        seed: anchors().integer("m5_04.seed"),
        paths: anchors().integer("m5_04.paths") as usize,
        level: anchors().number("m5_04.level"),
    }
}

// Check 4

#[test]
fn m5_04_closing_everything_leaves_no_risk() {
    with_market(|market| {
        let (_, ranked) = rank(&f4(), f4_candidates(), &risk_model(market));
        let all = ranked
            .iter()
            .find(|s| s.candidate.kind == Kind::CloseAll)
            .unwrap();
        assert_eq!(all.candidate.result, None);
        assert_eq!((all.risk.cvar, all.risk.variance), (0.0, 0.0));
    });
}

// Check 5

#[test]
fn m5_04_ranking_by_cvar_removed_per_dollar_is_the_golden_order() {
    let a = anchors();
    with_market(|market| {
        let (before, ranked) = rank(&f4(), f4_candidates(), &risk_model(market));
        let close = |got: f64, want: f64, what: &str| {
            assert!(
                (got - want).abs() <= 1e-6 * want.abs().max(1.0),
                "{what}: {got} vs {want}"
            );
        };
        close(before.cvar, a.number("m5_04.cvar_before"), "CVaR before");
        for row in golden_rows() {
            let scored = ranked
                .iter()
                .find(|s| kind_name(s.candidate.kind) == row.kind)
                .unwrap();
            close(scored.risk.cvar, row.cvar, &row.kind);
            close(scored.risk.variance, row.variance, &row.kind);
        }
        let order: Vec<&str> = ranked.iter().map(|s| kind_name(s.candidate.kind)).collect();
        let golden: Vec<String> = a
            .value("m5_04.ranking")
            .as_array()
            .unwrap()
            .iter()
            .map(|k| k.as_str().unwrap().to_string())
            .collect();
        assert_eq!(order, golden);
    });
}

// Check 6

#[test]
fn m5_04_candidates_that_fail_the_order_checks_are_left_out() {
    let chain = uvxy_chain().snapshot;
    // A 1:1 calendar: selling one long would leave a short Dec call bare.
    let calendar = Strategy::new([
        leg("UVXY", dec_expiry(), "25", Right::Call, -2),
        leg("UVXY", jan_expiry(), "30", Right::Call, 2),
    ])
    .unwrap();
    let got = candidates(&inputs(&calendar, &chain)).unwrap();
    assert!(got.iter().all(|c| c.kind != Kind::RemoveLong));
    assert!(got.iter().any(|c| c.kind == Kind::AddLong));
    assert!(got.iter().any(|c| c.kind == Kind::CloseHalf));

    // At level 2, no candidate may open a short option: no rolls.
    let position = f4();
    let level_2 = Inputs {
        permissions: Permissions {
            options_level: 2,
            shares_held: 0,
        },
        ..inputs(&position, &chain)
    };
    let got = candidates(&level_2).unwrap();
    assert!(
        got.iter()
            .all(|c| !matches!(c.kind, Kind::RollDown | Kind::RollUp))
    );
    assert!(got.iter().any(|c| c.kind == Kind::CloseAll));
}
