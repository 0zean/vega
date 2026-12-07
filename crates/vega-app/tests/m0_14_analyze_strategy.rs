//! Plan unit M0-14: the `analyze_strategy` use case with fakes. Check
//! numbers refer to docs/PLAN.md.

use vega_analytics::grid::SpotGrid;
use vega_analytics::payoff::ExpiryPayoff;
use vega_analytics::pricer::BlackScholes;
use vega_analytics::profile::{FlatMarket, RiskProfile};
use vega_analytics::stats::{Lognormal, expected_move, pop_at_expiry};
use vega_app::AppError;
use vega_app::analysis::{
    AnalysisRequest, Distribution, Entry, MarketParams, ModelChoice, PricerModel, VolDynamics,
};
use vega_app::service::Analyzer;
use vega_domain::{
    ChainSnapshot, Decimal, Money, NaiveDate, Strategy, TimeDelta, Timestamp, market_date,
};
use vega_testkit::fakes::{FakeChainSource, FixedClock, RecordingSink};
use vega_testkit::fixtures::{anchors, test_chain};
use vega_testkit::strategies::{dec_expiry, f1, f4};

const STALE_AFTER: TimeDelta = TimeDelta::minutes(15);

fn chain() -> ChainSnapshot {
    test_chain().snapshot
}

/// The instant the analysis is computed: a minute after the chain's as-of.
fn now() -> Timestamp {
    chain().as_of() + TimeDelta::minutes(1)
}

fn money(text: &str) -> Money {
    Money::parse(text).unwrap()
}

/// F1 for its 1.50 credit, on the TEST chain's own model parameters.
fn f1_request() -> AnalysisRequest {
    request(f1(), Entry::Cost(money("-150")))
}

fn request(strategy: Strategy, entry: Entry) -> AnalysisRequest {
    let model = test_chain().model;
    AnalysisRequest {
        strategy,
        entry,
        market: MarketParams {
            vol: model.volatility,
            rate: model.rate,
            carry_yield: model.carry_yield,
        },
        stale_after: STALE_AFTER,
        evaluate_on: None,
        model: ModelChoice::default(),
        market_model: None,
        history: vega_domain::Stat::unavailable(vega_app::analysis::NO_HISTORY),
        etp: vega_domain::Stat::unavailable(vega_app::analysis::NOT_VOLATILITY_ETP),
    }
}

type FakeAnalyzer = Analyzer<FakeChainSource, FixedClock, RecordingSink>;

fn analyzer(source: FakeChainSource) -> FakeAnalyzer {
    Analyzer::new(source, FixedClock(now()), RecordingSink::default())
}

// Check 1

#[tokio::test]
async fn m0_14_returns_the_analytics_values_unchanged() {
    let analysis = analyzer(FakeChainSource::new(chain()))
        .analyze_strategy(&f1_request())
        .await
        .unwrap();

    // The same computations, called directly.
    let cost = money("-150");
    let as_of = NaiveDate::from_ymd_opt(2026, 11, 18).unwrap();
    let expiry = NaiveDate::from_ymd_opt(2026, 12, 18).unwrap();
    let years = 30.0 / 365.0;
    let payoff = ExpiryPayoff::new(&f1(), cost).unwrap();
    let market = FlatMarket {
        as_of,
        rate: 0.0,
        carry_yield: 0.0,
        vol: 0.20,
    };
    let profile = RiskProfile::new(&f1(), cost, market, BlackScholes).unwrap();
    let grid = SpotGrid::for_strategy(&f1(), 100.0, 0.20, years).unwrap();
    let today = profile.at(as_of).unwrap();
    let l0 = Lognormal::new(100.0, 0.20, years).unwrap();

    // M0-10
    assert_eq!(analysis.max_profit, payoff.max_profit());
    assert_eq!(analysis.max_loss, payoff.max_loss());
    assert_eq!(analysis.breakevens, payoff.breakevens());
    // M0-11
    assert_eq!(analysis.horizon, expiry);
    assert_eq!(analysis.grid, grid.points());
    assert_eq!(analysis.evaluated.date, as_of);
    assert_eq!(analysis.evaluated.pnl, today.curve(&grid).pnl());
    assert_eq!(analysis.at_horizon.date, expiry);
    assert_eq!(
        analysis.at_horizon.pnl,
        profile.at(expiry).unwrap().curve(&grid).pnl()
    );
    assert_eq!(analysis.breakevens_evaluated, today.breakevens(&grid));
    assert_eq!(analysis.pnl_at_spot, today.pnl_at(100.0));
    // M0-12
    assert_eq!(analysis.pop, pop_at_expiry(&payoff, &l0));
    assert_eq!(analysis.greeks, today.greeks_at(100.0));
    let (low, high) = l0.sigma_lines();
    assert_eq!(
        (
            analysis.percentiles.low,
            analysis.percentiles.median,
            analysis.percentiles.high
        ),
        (low, l0.median(), high)
    );
    assert_eq!(
        analysis.expected_move,
        expected_move(&chain(), dec_expiry(), STALE_AFTER)
    );

    // And those are the plan's numbers.
    let a = anchors();
    assert_eq!(analysis.entry_cost, cost);
    assert_eq!(analysis.max_profit.amount(), Some(money("150")));
    assert_eq!(analysis.max_loss.amount(), Some(money("-350")));
    let breakevens = [Decimal::new(935, 1), Decimal::new(1065, 1)];
    assert_eq!(analysis.breakevens, breakevens);
    assert!((analysis.pnl_at_spot - a.number("f1.pnl_today_at_spot")).abs() < 1e-9);
    assert!((analysis.pop - a.number("f1.pop_l0")).abs() < 1e-12);
    assert!((analysis.greeks.delta_shares - a.number("f1.greeks.delta_shares")).abs() < 1e-9);
}

#[tokio::test]
async fn m0_14_entry_from_leg_prices() {
    let missing = request(f1(), Entry::LegPrices);
    let result = analyzer(FakeChainSource::new(chain()))
        .analyze_strategy(&missing)
        .await;
    assert_eq!(
        result.err(),
        Some(AppError::Invalid("a leg has no entry price".into()))
    );
}

#[tokio::test]
async fn m0_14_refuses_what_it_cannot_analyse() {
    // F4 is on UVXY; the TEST chain does not fit it. (Spanning two expiries
    // was refused here too until M2-11 analysed such strategies.)
    let wrong_chain = analyzer(FakeChainSource::new(chain()))
        .analyze_strategy(&request(f4(), Entry::Cost(money("113.85"))))
        .await;
    assert_eq!(
        wrong_chain.err(),
        Some(AppError::Data("no chain for UVXY".into()))
    );
}

// Check 2

#[tokio::test]
async fn m0_14_assumptions_are_recorded() {
    let analysis = analyzer(FakeChainSource::new(chain()))
        .analyze_strategy(&f1_request())
        .await
        .unwrap();
    let assumptions = analysis.assumptions;
    assert_eq!(assumptions.distribution, Distribution::L0);
    assert_eq!(assumptions.vol_dynamics, VolDynamics::StickyStrike);
    assert_eq!(assumptions.pricer, PricerModel::Black76);
    assert_eq!(assumptions.as_of, test_chain().snapshot.as_of());
    assert_eq!(
        assumptions.as_of,
        "2026-11-18T21:00:00Z".parse::<Timestamp>().unwrap(),
        "the fixture timestamp: 16:00 New York"
    );
    assert_eq!(
        (assumptions.vol, assumptions.rate, assumptions.carry_yield),
        (0.20, 0.0, 0.0)
    );
    assert_eq!(analysis.computed_at, now());
}

// Check 3

#[tokio::test]
async fn m0_14_two_runs_serialise_identically() {
    let mut runs = Vec::new();
    for _ in 0..2 {
        let analysis = analyzer(FakeChainSource::new(chain()))
            .analyze_strategy(&f1_request())
            .await
            .unwrap();
        runs.push(serde_json::to_vec(&analysis).unwrap());
    }
    assert_eq!(runs[0], runs[1]);
    let text = String::from_utf8(runs[0].clone()).unwrap();
    assert!(text.contains(r#""distribution":"l0""#), "{}", &text[..200]);
}

// Check 4

#[tokio::test]
async fn m0_14_an_older_request_is_superseded() {
    let analyzer = analyzer(FakeChainSource::new(chain()));
    let mut hold = analyzer_source_hold(&analyzer);

    let request_a = f1_request();
    let request_b = f1_request();
    let (a, b) = tokio::join!(analyzer.analyze_strategy(&request_a), async {
        hold.reached().await;
        let b = analyzer.analyze_strategy(&request_b).await;
        hold.release();
        b
    });

    assert_eq!(a.err(), Some(AppError::Superseded));
    let b = b.expect("the newer request succeeds");
    let published = analyzer.sink().published();
    assert_eq!(published.len(), 1, "exactly one result is published");
    assert_eq!(published[0], b);
}

/// Holds the analyzer's next chain request at a barrier.
fn analyzer_source_hold(analyzer: &FakeAnalyzer) -> vega_testkit::fakes::Hold {
    analyzer.chains().hold_next()
}

#[tokio::test]
async fn m0_14_sequential_requests_each_publish() {
    let analyzer = analyzer(FakeChainSource::new(chain()));
    analyzer.analyze_strategy(&f1_request()).await.unwrap();
    analyzer.analyze_strategy(&f1_request()).await.unwrap();
    assert_eq!(analyzer.sink().published().len(), 2);
}

// Check 5

#[tokio::test]
async fn m0_14_failing_source_is_a_data_error() {
    let analyzer = analyzer(FakeChainSource::failing("connection reset by peer"));
    let result = analyzer.analyze_strategy(&f1_request()).await;
    assert_eq!(
        result.err(),
        Some(AppError::Data("connection reset by peer".into()))
    );
    assert!(analyzer.sink().published().is_empty());
}

// The trading date behind every day count.

#[test]
fn m0_14_market_date_is_new_york_date() {
    let at = |text: &str| text.parse::<Timestamp>().unwrap();
    let date = |y, m, d| NaiveDate::from_ymd_opt(y, m, d).unwrap();
    // 16:00 New York in winter (EST) and summer (EDT).
    assert_eq!(market_date(at("2026-11-18T21:00:00Z")), date(2026, 11, 18));
    assert_eq!(market_date(at("2026-07-15T20:00:00Z")), date(2026, 7, 15));
    // Evening in New York is already the next day in UTC.
    assert_eq!(market_date(at("2026-11-19T01:30:00Z")), date(2026, 11, 18));
    assert_eq!(market_date(at("2026-07-16T03:59:00Z")), date(2026, 7, 15));
    assert_eq!(market_date(at("2026-07-16T04:00:00Z")), date(2026, 7, 16));
}
