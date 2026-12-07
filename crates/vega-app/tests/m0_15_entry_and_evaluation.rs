//! Plan unit M0-15: what the shell needs from the use case beyond M0-14,
//! namely entry at mid and an evaluation date other than today.

use vega_analytics::pricer::BlackScholes;
use vega_analytics::profile::{FlatMarket, RiskProfile};
use vega_app::AppError;
use vega_app::analysis::{AnalysisRequest, Entry, MarketParams, ModelChoice, analyze};
use vega_domain::{Decimal, Money, NaiveDate, Price, Quote, TimeDelta};
use vega_testkit::fixtures::test_chain;
use vega_testkit::strategies::{f1, f2};

fn request(entry: Entry, evaluate_on: Option<NaiveDate>) -> AnalysisRequest {
    AnalysisRequest {
        strategy: f1(),
        entry,
        market: MarketParams {
            vol: 0.20,
            rate: 0.0,
            carry_yield: 0.0,
        },
        stale_after: TimeDelta::minutes(15),
        evaluate_on,
        model: ModelChoice::default(),
        market_model: None,
        history: vega_domain::Stat::unavailable(vega_app::analysis::NO_HISTORY),
        etp: vega_domain::Stat::unavailable(vega_app::analysis::NOT_VOLATILITY_ETP),
    }
}

fn date(day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 12, day).unwrap()
}

#[test]
fn m0_15_entry_at_mid_sums_the_leg_mids() {
    let fixture = test_chain();
    let chain = &fixture.snapshot;
    let analysis = analyze(&request(Entry::Mid, None), chain, chain.as_of()).unwrap();

    // F1 at mids: +1 put 90, -1 put 95, -1 call 105, +1 call 110.
    let mid = |strike: &str, right| {
        let row = chain
            .get(
                vega_testkit::strategies::dec_expiry(),
                vega_domain::Strike::parse(strike).unwrap(),
                right,
            )
            .unwrap();
        row.quote.mid().value()
    };
    use vega_domain::Right::{Call, Put};
    let per_share = mid("90", Put) - mid("95", Put) - mid("105", Call) + mid("110", Call);
    assert_eq!(
        analysis.entry_cost,
        Money::new(per_share * Decimal::from(100))
    );
    // Entered at mids, today's P&L at spot is only the gap between the
    // rounded quotes and the model: a few cents at most.
    assert!(
        analysis.pnl_at_spot.abs() < 0.05,
        "{}",
        analysis.pnl_at_spot
    );
}

#[test]
fn m0_15_entry_at_mid_needs_two_sided_quotes() {
    let fixture = test_chain();
    let chain = &fixture.snapshot;
    // Every quote one hour old: stale against a 15-minute threshold.
    let entries: Vec<_> = chain
        .slices()
        .iter()
        .flat_map(|s| s.calls().rows().chain(s.puts().rows()))
        .map(|row| vega_domain::ChainEntry {
            contract: row.contract.clone(),
            quote: Quote::new(
                row.quote.bid().value(),
                row.quote.ask().value(),
                row.quote.at() - TimeDelta::hours(1),
            )
            .unwrap(),
        })
        .collect();
    let stale = vega_domain::ChainSnapshot::new(
        chain.underlying().clone(),
        chain.as_of(),
        Price::parse("100").unwrap(),
        entries,
    )
    .unwrap();
    let result = analyze(&request(Entry::Mid, None), &stale, stale.as_of());
    assert!(
        matches!(&result, Err(AppError::Invalid(m)) if m.contains("quote_stale")),
        "{result:?}"
    );
}

#[test]
fn m0_15_evaluation_date_moves_the_curve_not_the_horizon() {
    let fixture = test_chain();
    let chain = &fixture.snapshot;
    let cost = Money::parse("-150").unwrap();
    let analysis = analyze(
        &request(Entry::Cost(cost), Some(date(3))),
        chain,
        chain.as_of(),
    )
    .unwrap();
    assert_eq!(analysis.evaluated.date, date(3));
    assert_eq!(analysis.horizon, date(18));

    let market = FlatMarket {
        as_of: NaiveDate::from_ymd_opt(2026, 11, 18).unwrap(),
        rate: 0.0,
        carry_yield: 0.0,
        vol: 0.20,
    };
    let profile = RiskProfile::new(&f1(), cost, market, BlackScholes).unwrap();
    let on_the_3rd = profile.at(date(3)).unwrap();
    assert_eq!(analysis.pnl_at_spot, on_the_3rd.pnl_at(100.0));
    assert_eq!(analysis.greeks, on_the_3rd.greeks_at(100.0));
}

#[test]
fn m0_15_evaluation_date_outside_the_life_is_invalid() {
    let fixture = test_chain();
    let chain = &fixture.snapshot;
    let mut late = request(Entry::Cost(Money::parse("800").unwrap()), Some(date(19)));
    late.strategy = f2();
    assert!(matches!(
        analyze(&late, chain, chain.as_of()),
        Err(AppError::Invalid(_))
    ));
    let early = request(
        Entry::Cost(Money::ZERO),
        Some(NaiveDate::from_ymd_opt(2026, 11, 17).unwrap()),
    );
    assert!(matches!(
        analyze(&early, chain, chain.as_of()),
        Err(AppError::Invalid(_))
    ));
}
