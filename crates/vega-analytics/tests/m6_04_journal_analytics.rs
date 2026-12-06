//! Plan unit M6-04: journal analytics. Check numbers refer to
//! docs/PLAN.md.
//!
//! Check 2's golden is `m6_04` in `fixtures/goldens/anchors.json`: thirty
//! hand-written trades scored in exact rational arithmetic by
//! `tools/goldens/generate.py`.

use vega_analytics::journal::{CalibrationRow, ClosedTrade, JournalError, calibration, report};
use vega_domain::Money;
use vega_testkit::fixtures::anchors;

fn closed(pop: f64, pnl: i64) -> ClosedTrade {
    ClosedTrade {
        pop: Some(pop),
        p50: None,
        pnl: Money::new(pnl.into()),
        horizon_pnl: Some(Money::new(pnl.into())),
        target_first: None,
    }
}

// Check 1

#[test]
fn m6_04_ten_trades_at_pop_0_6_with_six_wins_make_one_row() {
    let trades: Vec<ClosedTrade> = (0..10)
        .map(|i| closed(0.6, if i < 6 { 75 } else { -120 }))
        .collect();
    let report = report(&trades).unwrap();
    assert_eq!(
        report.pop.rows,
        [CalibrationRow {
            predicted: 0.6,
            realised: 0.6,
            count: 10
        }]
    );
    assert_eq!((report.trades, report.wins), (10, 6));
    assert_eq!(report.realised_pnl, Money::new((6 * 75 - 4 * 120).into()));
    // A breakeven close is not a win.
    let even = report_of(&[closed(0.6, 0)]);
    assert_eq!(even.pop.rows[0].realised, 0.0);
}

fn report_of(trades: &[ClosedTrade]) -> vega_analytics::journal::JournalReport {
    report(trades).unwrap()
}

// Check 2

#[test]
fn m6_04_brier_score_and_rows_equal_the_golden() {
    let anchors = anchors();
    let forecasts: Vec<(f64, bool)> = anchors
        .value("m6_04.entries")
        .as_array()
        .unwrap()
        .iter()
        .map(|e| (e["pop"].as_f64().unwrap(), e["won"].as_bool().unwrap()))
        .collect();
    assert_eq!(forecasts.len(), 30);
    let table = calibration(&forecasts);

    let brier = table.brier.unwrap();
    let golden = anchors.number("m6_04.brier");
    assert!((brier - golden).abs() <= 1e-12, "{brier} against {golden}");

    let rows = anchors.value("m6_04.rows").as_array().unwrap();
    assert_eq!(table.rows.len(), rows.len());
    for (ours, golden) in table.rows.iter().zip(rows) {
        assert_eq!(ours.count as u64, golden["count"].as_u64().unwrap());
        for (value, key) in [(ours.predicted, "predicted"), (ours.realised, "realised")] {
            let expected = golden[key].as_f64().unwrap();
            assert!(
                (value - expected).abs() <= 1e-12,
                "{key}: {value} against {expected}"
            );
        }
    }

    // Through a journal, with POP's outcome read from the profit and loss.
    let trades: Vec<ClosedTrade> = forecasts
        .iter()
        .map(|&(p, won)| closed(p, if won { 50 } else { -50 }))
        .collect();
    assert_eq!(report_of(&trades).pop, table);

    // A constant 0.5 scores 0.25, a perfect forecast 0.
    assert_eq!(calibration(&[(0.5, true), (0.5, false)]).brier, Some(0.25));
    assert_eq!(calibration(&[(1.0, true), (0.0, false)]).brier, Some(0.0));
}

#[test]
fn m6_04_p50_is_scored_against_reaching_half_the_max_profit() {
    let trade = |p50: Option<f64>, reached: Option<bool>| ClosedTrade {
        pop: None,
        p50,
        pnl: Money::new(10.into()),
        horizon_pnl: None,
        target_first: reached,
    };
    let trades = [
        trade(Some(0.55), Some(true)),
        trade(Some(0.55), Some(false)),
        // No outcome known, or no forecast: not scored.
        trade(Some(0.55), None),
        trade(None, Some(true)),
    ];
    let scored = report_of(&trades);
    assert_eq!(scored.p50.forecasts, 2);
    assert_eq!(scored.p50.rows[0].realised, 0.5);
    assert_eq!(scored.pop.forecasts, 0);
    assert_eq!(scored.trades, 4);

    assert_eq!(
        report(&[closed(1.2, 10)]).unwrap_err(),
        JournalError::BadProbability(0)
    );
}

// Check 3

#[test]
fn m6_04_an_empty_journal_gives_an_empty_report() {
    let report = report_of(&[]);
    assert!(report.is_empty());
    assert_eq!((report.trades, report.wins), (0, 0));
    assert_eq!(report.realised_pnl, Money::ZERO);
    for table in [&report.pop, &report.p50] {
        assert_eq!(table.forecasts, 0);
        assert!(table.rows.is_empty());
        assert_eq!(table.brier, None);
    }
}
