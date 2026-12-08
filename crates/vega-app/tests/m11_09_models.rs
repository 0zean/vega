//! Plan unit M11-09, the app layer: L3 and L4 in the analysis and its path
//! statistics. Check numbers refer to docs/PLAN.md. Checks 3 and 4, and the
//! shell's side of 1 and 2, are
//! `apps/desktop/src-tauri/tests/m11_09_models.rs`; the screen's are
//! `apps/desktop/ui/tests/models.test.tsx`.

use std::str::FromStr;
use std::sync::Arc;

use vega_analytics::etp::EtpFit;
use vega_app::analysis::{
    AnalysisRequest, Distribution, Entry, HISTORY_TOO_SHORT, L3_IMPLIED_WEIGHT, MarketParams,
    ModelChoice, NO_HISTORY, NOT_VOLATILITY_ETP, VOLATILITY_ETPS, analyze, is_volatility_etp,
};
use vega_app::history::{PriceHistory, etp_fit, price_history};
use vega_app::statistics::{StatisticsRequest, path_statistics};
use vega_domain::{Decimal, Money, NaiveDate, Stat, Symbol, TimeDelta};
use vega_testkit::bars::as_traded;
use vega_testkit::fixtures::test_chain;
use vega_testkit::strategies::f1;

fn symbol(text: &str) -> Symbol {
    Symbol::parse(text).unwrap()
}

fn last() -> NaiveDate {
    NaiveDate::from_str("2026-11-26").unwrap()
}

/// 600 seeded daily bars of TEST, adjusted and filtered.
fn history() -> Stat<Arc<PriceHistory>> {
    let test = symbol("TEST");
    price_history(&test, as_traded(&test, last(), 600, 100.0, &[]), &[]).map(Arc::new)
}

fn request(
    distribution: Distribution,
    history: &Stat<Arc<PriceHistory>>,
    etp: Stat<Arc<EtpFit>>,
) -> AnalysisRequest {
    AnalysisRequest {
        strategy: f1(),
        entry: Entry::Cost(Money::new(Decimal::from_str("-150").unwrap())),
        market: MarketParams {
            vol: 0.20,
            rate: 0.0,
            carry_yield: 0.0,
        },
        stale_after: TimeDelta::minutes(15),
        evaluate_on: None,
        model: ModelChoice {
            distribution,
            ..ModelChoice::default()
        },
        market_model: None,
        history: history.clone().map(|h| h.filtered.clone()),
        etp,
    }
}

fn not_marked() -> Stat<Arc<EtpFit>> {
    Stat::unavailable(NOT_VOLATILITY_ETP)
}

fn reason<T>(stat: &Stat<T>) -> &str {
    stat.reason().map_or("a value", |r| r.code())
}

// Check 1

#[test]
fn m11_09_the_comparison_lists_l3_and_l4_each_with_a_value_or_a_reason() {
    assert_eq!(
        Distribution::ALL,
        [
            Distribution::L0,
            Distribution::L1,
            Distribution::L2,
            Distribution::L3,
            Distribution::L4
        ]
    );
    // L3 is read from option prices, as L1 is: its scores start with them.
    assert!(Distribution::L3.implied_based() && !Distribution::L4.implied_based());

    let chain = test_chain().snapshot;
    let held = history();
    let with = analyze(
        &request(Distribution::L0, &held, not_marked()),
        &chain,
        chain.as_of(),
    )
    .unwrap();
    let levels: Vec<Distribution> = with.comparison.iter().map(|m| m.distribution).collect();
    assert_eq!(levels, Distribution::ALL);
    let pop = |level: usize| *with.comparison[level].pop.value().expect("a POP");

    // L3 has a value: the pool of the rescaled implied distribution and
    // L2, so its POP is their weighted mean and lies between L2's and the
    // rescaled one's. With equal weights that is twice L3 less L2.
    let (l2, l3) = (pop(2), pop(3));
    assert!(l3 > 0.0 && l3 < 1.0);
    assert_eq!(L3_IMPLIED_WEIGHT, 0.5);
    let rescaled = (l3 - (1.0 - L3_IMPLIED_WEIGHT) * l2) / L3_IMPLIED_WEIGHT;
    assert!((0.0..=1.0).contains(&rescaled), "{rescaled}");
    assert!(l3 != l2 && l3 != pop(1));
    // L4 has a reason: TEST is no volatility ETP.
    assert_eq!(reason(&with.comparison[4].pop), NOT_VOLATILITY_ETP);

    // L3 can be chosen: the headline POP, the lines and the density are its.
    let chosen = analyze(
        &request(Distribution::L3, &held, not_marked()),
        &chain,
        chain.as_of(),
    )
    .unwrap();
    assert_eq!(chosen.assumptions.distribution, Distribution::L3);
    assert_eq!(chosen.pop, l3);
    assert!(chosen.percentiles.low < chosen.percentiles.median);
    assert!(chosen.percentiles.median < chosen.percentiles.high);
    assert_ne!(chosen.percentiles, with.percentiles);
    // The density is L3's: most of its mass lies on the grid.
    let mass: f64 = chosen
        .grid
        .windows(2)
        .zip(chosen.density.windows(2))
        .map(|(x, d)| 0.5 * (d[0] + d[1]) * (x[1] - x[0]))
        .sum();
    eprintln!("m11_09: L3's density has {mass:.4} of its mass on the grid");
    assert!(mass > 0.9 && mass < 1.01, "{mass}");

    // Without a history L3 has L2's reason, and choosing it says so.
    for (history, code, says) in [
        (Stat::unavailable(NO_HISTORY), NO_HISTORY, "there is none"),
        (
            Stat::unavailable(HISTORY_TOO_SHORT),
            HISTORY_TOO_SHORT,
            "about a year",
        ),
    ] {
        let without = analyze(
            &request(Distribution::L0, &history, not_marked()),
            &chain,
            chain.as_of(),
        )
        .unwrap();
        assert_eq!(reason(&without.comparison[2].pop), code);
        assert_eq!(reason(&without.comparison[3].pop), code);
        assert_eq!(without.pop, with.pop);
        let refused = analyze(
            &request(Distribution::L3, &history, not_marked()),
            &chain,
            chain.as_of(),
        );
        let message = refused.unwrap_err().to_string();
        assert!(
            message.contains(": L3 ") && message.contains(says),
            "{message}"
        );
    }
}

#[test]
fn m11_09_path_statistics_are_weighted_to_l3_and_to_l4() {
    let chain = test_chain().snapshot;
    let held = history();
    let fit = etp_fit(&symbol("UVXY"), &held);
    let l0 = analyze(
        &request(Distribution::L0, &held, fit.clone()),
        &chain,
        chain.as_of(),
    )
    .unwrap();
    for (level, index) in [(Distribution::L3, 3), (Distribution::L4, 4)] {
        let statistics = path_statistics(
            &StatisticsRequest {
                analysis: request(level, &held, fit.clone()),
                target: None,
                limit: None,
                paths: 4_000,
                seed: 9,
            },
            &chain,
        )
        .unwrap();
        assert_eq!(statistics.distribution, level);
        assert!(statistics.effective_sample < 4_000.0);
        let weighted = statistics.weighted.value().expect("enough effective paths");
        // The paths' POP is the analysis's own under that level, to
        // sampling error.
        let closed = *l0.comparison[index].pop.value().unwrap();
        let gap = (weighted.pop.value - closed).abs();
        assert!(gap <= 5.0 * weighted.pop.error + 0.02, "{level:?}: {gap}");
    }
    // A level that cannot be built is refused, with its reason.
    let refused = path_statistics(
        &StatisticsRequest::standard(request(Distribution::L4, &held, not_marked()), None),
        &chain,
    );
    assert!(refused.unwrap_err().to_string().contains("not marked"));
}

// Check 2

#[test]
fn m11_09_l4_is_built_only_for_an_underlying_marked_a_volatility_etp() {
    // The marking is a list of long volatility products.
    for marked in VOLATILITY_ETPS {
        assert!(is_volatility_etp(&symbol(marked)), "{marked}");
    }
    for plain in ["TEST", "SPY", "AAPL", "SVXY"] {
        assert!(!is_volatility_etp(&symbol(plain)), "{plain}");
    }

    // The same closes give a fit under a marked symbol and none under
    // another, whatever the closes are.
    let held = history();
    assert_eq!(reason(&etp_fit(&symbol("TEST"), &held)), NOT_VOLATILITY_ETP);
    assert_eq!(
        reason(&etp_fit(&symbol("TEST"), &Stat::unavailable(NO_HISTORY))),
        NOT_VOLATILITY_ETP
    );
    let fit = etp_fit(&symbol("UVXY"), &held);
    let fitted = fit.value().expect("a fit").model;
    let last_close = *held.value().unwrap().closes.last().unwrap();
    assert!((fitted.spot / last_close - 1.0).abs() < 1e-12);
    // A marked symbol without closes has the history's reason.
    for code in [NO_HISTORY, HISTORY_TOO_SHORT, "history_failed"] {
        assert_eq!(
            reason(&etp_fit(&symbol("UVXY"), &Stat::unavailable(code))),
            code
        );
    }

    // In the analysis: a value where the request carries the fit, started
    // at the chain's spot; the reason, and a refusal, where it does not.
    let chain = test_chain().snapshot;
    let with = analyze(
        &request(Distribution::L4, &held, fit.clone()),
        &chain,
        chain.as_of(),
    )
    .unwrap();
    assert_eq!(with.assumptions.distribution, Distribution::L4);
    assert_eq!(with.pop, *with.comparison[4].pop.value().unwrap());
    assert!(with.pop > 0.0 && with.pop < 1.0);
    let spot = chain.spot().as_f64();
    assert!(with.percentiles.low < spot && spot < with.percentiles.high);

    let without = analyze(
        &request(Distribution::L0, &held, not_marked()),
        &chain,
        chain.as_of(),
    )
    .unwrap();
    assert_eq!(reason(&without.comparison[4].pop), NOT_VOLATILITY_ETP);
    let refused = analyze(
        &request(Distribution::L4, &held, not_marked()),
        &chain,
        chain.as_of(),
    );
    let message = refused.unwrap_err().to_string();
    assert!(
        message.contains(": L4 ") && message.contains("not marked"),
        "{message}"
    );
    // Marking changes nothing else.
    let l0 = analyze(
        &request(Distribution::L0, &held, fit),
        &chain,
        chain.as_of(),
    )
    .unwrap();
    assert_eq!(l0.pop, without.pop);
    assert_eq!(l0.comparison[..4], without.comparison[..4]);
}
