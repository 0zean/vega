//! Plan unit M10-02, the app layer: bars and splits from the `History`
//! port become the filtered history an analysis carries. Check numbers
//! refer to docs/PLAN.md. Check 1 and the payloads of check 2 are
//! `crates/vega-alpaca/tests/m10_02_bars.rs`; checks 4 and 6 and the live
//! side of 3 and 5 are `apps/desktop/src-tauri/tests/m10_02_live_history.rs`.

use std::str::FromStr;

use vega_analytics::history::DailyBars;
use vega_app::analysis::{
    AnalysisRequest, Distribution, Entry, HISTORY_TOO_SHORT, HISTORY_UNUSABLE, MarketParams,
    ModelChoice, NO_HISTORY, analyze,
};
use vega_app::history::{Fetched, PriceHistory, fetch, history_start, price_history};
use vega_domain::{Bar, Decimal, Money, NaiveDate, Price, Split, Stat, Symbol, TimeDelta};
use vega_testkit::bars::{FixedHistory, as_traded, weekdays};
use vega_testkit::fixtures::test_chain;
use vega_testkit::strategies::f1;

fn day(text: &str) -> NaiveDate {
    NaiveDate::from_str(text).unwrap()
}

fn test() -> Symbol {
    Symbol::parse("TEST").unwrap()
}

fn last() -> NaiveDate {
    day("2026-11-26")
}

fn reverse_split(ex_date: &str) -> Split {
    Split::new(test(), day(ex_date), Decimal::from(10), Decimal::from(1)).unwrap()
}

fn history(stat: Stat<PriceHistory>) -> PriceHistory {
    match stat {
        Stat::Value(history) => history,
        Stat::Unavailable(reason) => panic!("no history: {}", reason.code()),
    }
}

fn reason<T>(stat: &Stat<T>) -> &str {
    stat.reason().map_or("a value", |r| r.code())
}

// Check 2

#[test]
fn m10_02_a_reverse_split_adjusts_earlier_closes_as_m3_04_does() {
    let split = reverse_split("2025-06-02");
    let bars = as_traded(&test(), last(), 600, 100.0, std::slice::from_ref(&split));
    let built = history(price_history(
        &test(),
        bars.clone(),
        std::slice::from_ref(&split),
    ));

    // The closes are M3-04's adjusted series, to the cent.
    let adjusted = DailyBars::new(test(), bars.clone())
        .unwrap()
        .adjusted(std::slice::from_ref(&split));
    let expected: Vec<f64> = adjusted.bars().iter().map(|b| b.close.as_f64()).collect();
    assert_eq!(built.closes, expected);
    assert_eq!(built.dates.len(), 600);
    assert_eq!(built.dates.last(), Some(&last()));
    assert_eq!(built.returns.len(), 599);

    // Before the ex-date every close is ten times what traded; from it,
    // the same.
    let ex = built
        .dates
        .iter()
        .position(|d| *d >= split.ex_date())
        .unwrap();
    assert!(ex > 100 && ex < 500);
    for (i, bar) in bars.iter().enumerate() {
        let k = if i < ex { 10.0 } else { 1.0 };
        assert!((built.closes[i] - k * bar.close.as_f64()).abs() < 1e-9);
    }
    // So the day of the split is an ordinary day, not a 230% one, which
    // the bars as traded have.
    assert!(built.returns.iter().all(|r| r.abs() < 0.2));
    let unadjusted = DailyBars::new(test(), bars.clone()).unwrap().log_returns();
    assert!(unadjusted[ex - 1].1 > 2.0);

    // A split of another symbol changes nothing.
    let other = Split::new(
        Symbol::parse("SRE").unwrap(),
        day("2025-06-02"),
        Decimal::from(1),
        Decimal::from(2),
    )
    .unwrap();
    assert_eq!(
        history(price_history(
            &test(),
            bars.clone(),
            &[split.clone(), other]
        )),
        built
    );
}

// Check 5, where the reasons come from

#[test]
fn m10_02_no_bars_is_no_history_and_bars_the_filter_cannot_use_are_unusable() {
    assert_eq!(reason(&price_history(&test(), Vec::new(), &[])), NO_HISTORY);

    // Ten days, or a day short of 250 returns: too short, which since
    // M11-04 has a reason of its own.
    for days in [10, 250] {
        let few = as_traded(&test(), last(), days, 100.0, &[]);
        assert_eq!(reason(&price_history(&test(), few, &[])), HISTORY_TOO_SHORT);
    }
    let enough = as_traded(&test(), last(), 251, 100.0, &[]);
    assert!(price_history(&test(), enough, &[]).is_available());

    // Out of date order.
    let mut swapped = as_traded(&test(), last(), 600, 100.0, &[]);
    swapped.swap(100, 101);
    assert_eq!(
        reason(&price_history(&test(), swapped, &[])),
        HISTORY_UNUSABLE
    );

    // A close of zero has no return.
    let mut zero = as_traded(&test(), last(), 600, 100.0, &[]);
    let z = Price::new(Decimal::ZERO).unwrap();
    zero[300] = Bar::new(zero[300].date, z, z, z, z, Decimal::ZERO).unwrap();
    assert_eq!(reason(&price_history(&test(), zero, &[])), HISTORY_UNUSABLE);

    // A price that never moves has no variance to filter.
    let flat: Vec<Bar> = weekdays(last(), 600)
        .into_iter()
        .map(|date| {
            let p = Price::parse("10").unwrap();
            Bar::new(date, p, p, p, p, Decimal::ZERO).unwrap()
        })
        .collect();
    assert_eq!(reason(&price_history(&test(), flat, &[])), HISTORY_UNUSABLE);

    // Bars as traded across a split nobody reported: a 230% day. Whatever
    // the filter makes of it, it is never taken for the adjusted history.
    let split = reverse_split("2025-06-02");
    let bars = as_traded(&test(), last(), 600, 100.0, std::slice::from_ref(&split));
    let unreported = price_history(&test(), bars.clone(), &[]);
    let adjusted = price_history(&test(), bars, &[split]);
    assert!(adjusted.is_available());
    assert_ne!(unreported, adjusted);
}

// Checks 3 and 5, in the analysis

fn request(distribution: Distribution, history: Stat<PriceHistory>) -> AnalysisRequest {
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
        history: history.map(|h| h.filtered),
        etp: vega_domain::Stat::unavailable(vega_app::analysis::NOT_VOLATILITY_ETP),
    }
}

#[test]
fn m10_02_an_analysis_with_bars_lists_l2_with_a_value_and_without_says_why() {
    let chain = test_chain().snapshot;
    let split = reverse_split("2025-06-02");
    let bars = as_traded(&test(), last(), 600, 100.0, std::slice::from_ref(&split));
    let good = || price_history(&test(), bars.clone(), std::slice::from_ref(&split));

    let with = analyze(&request(Distribution::L0, good()), &chain, chain.as_of()).unwrap();
    let l2 = &with.comparison[2];
    assert_eq!(l2.distribution, Distribution::L2);
    let pop = *l2.pop.value().expect("L2 has a POP");
    // A 20% history ending in an ordinary month: near L0's 74%.
    assert!(pop > 0.5 && pop < 0.95, "{pop}");
    // And L2 can be chosen: the headline POP is then that one.
    let chosen = analyze(&request(Distribution::L2, good()), &chain, chain.as_of()).unwrap();
    assert_eq!(chosen.pop, pop);

    for (history, code, says) in [
        (
            price_history(&test(), Vec::new(), &[]),
            NO_HISTORY,
            "there is none",
        ),
        (
            price_history(&test(), as_traded(&test(), last(), 10, 100.0, &[]), &[]),
            HISTORY_TOO_SHORT,
            "about a year",
        ),
        (
            price_history(
                &test(),
                {
                    let mut swapped = as_traded(&test(), last(), 600, 100.0, &[]);
                    swapped.swap(100, 101);
                    swapped
                },
                &[],
            ),
            HISTORY_UNUSABLE,
            "cannot be built from",
        ),
    ] {
        let a = analyze(
            &request(Distribution::L0, history.clone()),
            &chain,
            chain.as_of(),
        )
        .unwrap();
        assert_eq!(reason(&a.comparison[2].pop), code);
        // The rest of the analysis stands.
        assert_eq!(a.pop, with.pop);
        assert!(a.comparison[1].pop.is_available());
        let refused = analyze(&request(Distribution::L2, history), &chain, chain.as_of());
        let message = refused.unwrap_err().to_string();
        assert!(message.contains(says), "{message}");
    }

    // A reason the shell gives of its own passes through as it is.
    let failed = analyze(
        &request(Distribution::L0, Stat::unavailable("history_failed")),
        &chain,
        chain.as_of(),
    )
    .unwrap();
    assert_eq!(reason(&failed.comparison[2].pop), "history_failed");
    let refused = analyze(
        &request(Distribution::L2, Stat::unavailable("history_failed")),
        &chain,
        chain.as_of(),
    );
    assert!(refused.unwrap_err().to_string().contains("history_failed"));
}

// The port, as the shell asks it

#[tokio::test]
async fn m10_02_a_fetch_asks_for_the_days_wanted_and_every_split_since_2016() {
    let split = reverse_split("2025-06-02");
    let source = FixedHistory::new(
        as_traded(&test(), last(), 600, 100.0, std::slice::from_ref(&split)),
        vec![split.clone()],
    );
    // Bars are held up to 20 November: only the days since are asked for,
    // but the splits are asked for whole, since held bars stay as traded.
    let fetched = fetch(&source, &test(), day("2026-11-21"), last())
        .await
        .unwrap();
    let dates: Vec<NaiveDate> = fetched.bars.iter().map(|b| b.date).collect();
    assert_eq!(
        dates,
        ["2026-11-23", "2026-11-24", "2026-11-25", "2026-11-26"].map(day)
    );
    assert_eq!(fetched.splits, std::slice::from_ref(&split));
    assert_eq!(
        source.asked(),
        [
            "bars TEST 2026-11-21 2026-11-26".to_string(),
            format!("splits TEST {} 2026-11-26", history_start()),
        ]
    );

    // Nothing new to ask of the bars: the splits alone.
    source.asked.lock().unwrap().clear();
    let none = fetch(&source, &test(), day("2026-11-27"), last())
        .await
        .unwrap();
    assert_eq!(
        none,
        Fetched {
            bars: Vec::new(),
            splits: vec![split]
        }
    );
    assert_eq!(source.asked().len(), 1);

    // A source that fails is a failure, not an empty history.
    source.fail_next(1);
    assert!(
        fetch(&source, &test(), day("2026-11-21"), last())
            .await
            .is_err()
    );
}
