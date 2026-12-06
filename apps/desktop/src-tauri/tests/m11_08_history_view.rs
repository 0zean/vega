//! Plan unit M11-08: the history view's commands. Check numbers refer to
//! docs/PLAN.md. The view itself is `apps/desktop/ui/tests/history.test.tsx`.
//!
//! Check 1's golden is `fixtures/ipc/f1_backtest.json`, written by
//! `cargo xtask bindings` and checked against the code by `verify`. The
//! history is the test fixture's own: seeded, HAR at a vol of 0.20, ending
//! at the fixture's spot on its chain's date.

use std::cell::RefCell;
use std::path::PathBuf;
use std::str::FromStr;
use std::sync::{Arc, mpsc};

use vega_desktop::backtests::{
    ENTRY_WINDOW, REALISED_DAYS, backtest, backtest_watched, cancel, journal_report,
};
use vega_desktop::codegen::{
    BACKTEST_DAYS, StoppedClock, f1_backtest_request, fixture_as_of, fixture_shell, workspace_root,
};
use vega_desktop::commands::Shell;
use vega_desktop::dto::{
    BacktestProgress, BacktestRequest, BacktestView, CalibrationRowView, FidelityView, IpcError,
};
use vega_desktop::journal::{Journal, broker_symbol};
use vega_desktop::payload::{decode_message, encode_message};
use vega_domain::{
    Decimal, Execution, LegPrice, NaiveDate, OrderDraft, OrderUpdate, Permissions, ReviewId,
    RiskSummary, Strategy, SubmittedOrder, Timestamp, TradeEvent,
};
use vega_testkit::strategies::short_put_spread;

fn date(text: &str) -> NaiveDate {
    NaiveDate::parse_from_str(text, "%Y-%m-%d").unwrap()
}

fn dec(text: &str) -> Decimal {
    Decimal::from_str(text).unwrap()
}

fn golden() -> BacktestView {
    let path = workspace_root().join("fixtures/ipc/f1_backtest.json");
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

// Check 1

#[test]
fn m11_08_the_rule_on_model_replay_equals_the_golden_report_labelled_synthetic() {
    let request = f1_backtest_request();
    assert_eq!(
        (request.entry_dte, request.profit_target, request.exit_dte),
        (45, Some(0.5), Some(21))
    );
    let view = backtest(&fixture_shell(), &request).unwrap();
    assert_eq!(view, golden());
    assert_eq!(view.fidelity, FidelityView::Synthetic);
    let json = serde_json::to_string(&view).unwrap();
    assert!(json.contains(r#""fidelity":"synthetic""#), "{json}");

    // It is the rule that was run: over the fixture's last closes, every
    // trade opened 45 days out or within the week after, and closed at
    // half its credit or 21 days out.
    assert_eq!(view.underlying, "TEST");
    assert_eq!(view.days, BACKTEST_DAYS);
    assert_eq!(view.to, "2026-11-18");
    assert_eq!(view.realised_days as usize, REALISED_DAYS);
    // The first closes have no trailing vol yet.
    assert_eq!(view.skipped as usize, REALISED_DAYS);
    assert!(view.closed >= 15, "{}", view.closed);
    let mut targets = 0;
    for trade in &view.trades {
        let front = trade
            .legs
            .iter()
            .filter_map(|leg| leg.expiry.as_deref())
            .map(date)
            .min()
            .unwrap();
        let out = (front - date(&trade.entered)).num_days();
        assert!(out <= 45 && out > 45 - ENTRY_WINDOW, "{trade:?}");
        assert_eq!(trade.legs.len(), 4);
        let credit = -dec(&trade.entry_cost);
        assert!(credit > Decimal::ZERO, "{trade:?}");
        let Some(exited) = &trade.exited else {
            // Only the last may still be open.
            assert_eq!(trade, view.trades.last().unwrap());
            continue;
        };
        let left = (front - date(exited)).num_days();
        let pnl = dec(trade.pnl.as_ref().unwrap());
        match trade.reason.as_deref() {
            Some("profitTarget") => {
                targets += 1;
                assert!(left > 21, "{trade:?}");
                // Max profit is the credit.
                assert!(pnl >= credit / Decimal::TWO, "{trade:?}");
            }
            Some("daysToExpiry") => {
                assert!(left <= 21, "{trade:?}");
                assert!(pnl < credit / Decimal::TWO, "{trade:?}");
            }
            other => panic!("{other:?}"),
        }
        assert!(!trade.approximate);
    }
    assert!(targets >= 3, "{targets}");
}

// Check 2: what the view shows, as the command gives it.

#[test]
fn m11_08_the_report_carries_win_rate_average_drawdown_and_could_not_exit() {
    let view = golden();
    let closed: Vec<Decimal> = view
        .trades
        .iter()
        .filter(|t| t.exited.is_some())
        .map(|t| dec(t.pnl.as_ref().unwrap()))
        .collect();
    assert_eq!(view.closed as usize, closed.len());
    let wins = closed.iter().filter(|p| **p > Decimal::ZERO).count();
    assert_eq!(view.wins as usize, wins);
    assert_eq!(view.win_rate, Some(wins as f64 / closed.len() as f64));
    let total: Decimal = closed.iter().sum();
    assert_eq!(dec(&view.total_pnl), total);
    assert_eq!(
        dec(view.average_pnl.as_ref().unwrap()),
        (total / Decimal::from(closed.len())).round_dp(2)
    );
    // The largest fall of the running total from an earlier high.
    let (mut running, mut high, mut drawdown) = (Decimal::ZERO, Decimal::ZERO, Decimal::ZERO);
    for pnl in &closed {
        running += pnl;
        high = high.max(running);
        drawdown = drawdown.max(high - running);
    }
    assert!(drawdown > Decimal::ZERO);
    assert_eq!(dec(&view.max_drawdown), drawdown);
    assert_eq!(view.could_not_exit, 0);
    assert!(view.caveats.is_empty());

    // With nothing closed there is no rate and no average: a rule that
    // enters further out than any expiry the replay lists.
    let never = BacktestRequest {
        entry_dte: 400,
        lookback_days: Some(120),
        ..f1_backtest_request()
    };
    let view = backtest(&fixture_shell(), &never).unwrap();
    assert_eq!((view.closed, view.wins), (0, 0));
    assert_eq!((view.win_rate, view.average_pnl), (None, None));
    assert_eq!(view.total_pnl, "0");
    assert!(view.trades.is_empty());
}

#[test]
fn m11_08_a_rule_that_is_not_one_is_refused() {
    let shell = fixture_shell();
    let refused = |request: BacktestRequest| match backtest(&shell, &request) {
        Err(IpcError::Invalid { message }) => message,
        other => panic!("{other:?}"),
    };
    let base = f1_backtest_request();
    assert!(
        refused(BacktestRequest {
            entry_dte: 0,
            ..base.clone()
        })
        .contains("at least one day")
    );
    assert!(
        refused(BacktestRequest {
            exit_dte: Some(45),
            ..base.clone()
        })
        .contains("nearer than the entry")
    );
    assert!(
        refused(BacktestRequest {
            profit_target: Some(0.0),
            ..base.clone()
        })
        .contains("above zero")
    );
    assert!(matches!(
        backtest(
            &shell,
            &BacktestRequest {
                lookback_days: Some(10),
                ..base
            }
        ),
        Err(IpcError::Data { .. })
    ));
}

// Check 3

struct TempDb {
    _dir: tempfile::TempDir,
    path: PathBuf,
}

fn temp_db() -> TempDb {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("vega.sqlite");
    TempDb { _dir: dir, path }
}

fn time(text: &str) -> Timestamp {
    Timestamp::from_str(text).unwrap()
}

/// F1's analysis as the screen was sent it, saying `pop` to `horizon`.
fn shown(pop: f64, horizon: &str) -> Vec<u8> {
    let bytes = std::fs::read(workspace_root().join("fixtures/ipc/f1_analysis.bin")).unwrap();
    let (mut header, curves): (serde_json::Value, Vec<Vec<f64>>) = decode_message(&bytes).unwrap();
    header["pop"] = pop.into();
    header["horizon"] = horizon.into();
    let curves: Vec<&[f64]> = curves.iter().map(Vec::as_slice).collect();
    encode_message(&header, &curves).unwrap()
}

/// The journal's side of a trade in the short put spread: opened on Nov 3
/// for a 110 credit, with `analysis` stored, and bought back at `closed_at`
/// for the 95 put at `back`.
struct Trade<'a> {
    number: u128,
    analysis: Option<&'a [u8]>,
    closed_at: &'a str,
    /// What the short 95 put is bought back at; the 90 is sold at 0.10.
    back: &'a str,
}

fn order(draft: OrderDraft, review: u128) -> SubmittedOrder {
    let order = draft
        .with_limit(dec("1.10"))
        .review(
            &Permissions {
                options_level: 3,
                shares_held: 0,
            },
            RiskSummary {
                max_loss: None,
                buying_power: None,
            },
            ReviewId::new(review),
        )
        .unwrap();
    SubmittedOrder {
        client_order_id: format!("vega-{review:032x}"),
        order,
        broker_id: format!("order-{review}"),
        replaces: None,
    }
}

fn fill(order: &SubmittedOrder, strategy: &Strategy, at: &str, prices: [&str; 2]) -> OrderUpdate {
    OrderUpdate {
        broker_id: order.broker_id.clone(),
        client_order_id: order.client_order_id.clone(),
        event: TradeEvent::Fill {
            execution: Execution {
                id: format!("exec-{}", order.broker_id),
                qty: Decimal::ONE,
                price: dec("1.10"),
                at: time(at),
                legs: strategy
                    .legs()
                    .iter()
                    .zip(prices)
                    .map(|(leg, price)| LegPrice {
                        symbol: broker_symbol(&leg.instrument),
                        price: dec(price),
                    })
                    .collect(),
            },
        },
    }
}

fn record(journal: &mut Journal, trade: &Trade<'_>) {
    let spread = short_put_spread();
    let opened = "2026-11-03T15:00:00Z";
    let open = order(OrderDraft::open(&spread), trade.number * 2);
    let id = journal
        .record_order(&open, time(opened), trade.analysis, None)
        .unwrap()
        .expect("a multi-leg order founds a strategy");
    assert!(
        journal
            .apply(&fill(&open, &spread, opened, ["2.00", "0.90"]))
            .unwrap()
    );
    let close = order(OrderDraft::close(&spread), trade.number * 2 + 1);
    journal
        .record_order(&close, time(trade.closed_at), None, Some(id))
        .unwrap();
    assert!(
        journal
            .apply(&fill(
                &close,
                &spread,
                trade.closed_at,
                [trade.back, "0.10"]
            ))
            .unwrap()
    );
}

fn shell_with(journal: Journal) -> Shell<StoppedClock> {
    let shell = Shell::new(StoppedClock(fixture_as_of()));
    shell
        .attach_journal(journal)
        .expect("the shell has no journal yet");
    shell
}

/// The afternoon of the spread's expiry: the analysis's horizon.
const AT_HORIZON: &str = "2026-12-18T20:30:00Z";

#[test]
fn m11_08_ten_closed_trades_at_pop_0_6_with_six_wins_make_one_row() {
    let db = temp_db();
    let mut journal = Journal::open(&db.path).unwrap();
    let analysis = shown(0.6, "2026-12-18");
    for number in 1..=10 {
        record(
            &mut journal,
            &Trade {
                number,
                analysis: Some(&analysis),
                closed_at: AT_HORIZON,
                // Six bought back for 40 (+70), four for 300 (−190).
                back: if number <= 6 { "0.50" } else { "3.10" },
            },
        );
    }
    let report = journal_report(&shell_with(journal)).unwrap();
    assert_eq!((report.trades, report.wins), (10, 6));
    assert_eq!(report.realised_pnl, (6 * 70 - 4 * 190).to_string());
    assert_eq!(
        report.pop.rows,
        [CalibrationRowView {
            predicted: 0.6,
            realised: 0.6,
            count: 10
        }]
    );
    // Six at (0.6 − 1)² and four at 0.6².
    let brier = report.pop.brier.unwrap();
    assert!((brier - 0.24).abs() < 1e-12, "{brier}");
    assert_eq!(
        (report.no_forecast, report.closed_early, report.unpriced),
        (0, 0, 0)
    );
    // Nothing recorded says whether a target was reached first.
    assert!(report.p50.rows.is_empty());
    assert_eq!(report.p50.brier, None);
}

#[test]
fn m11_08_a_trade_closed_early_or_without_a_forecast_is_counted_and_not_scored() {
    let db = temp_db();
    let mut journal = Journal::open(&db.path).unwrap();
    let analysis = shown(0.8, "2026-12-18");
    // Held to the horizon and won: scored.
    record(
        &mut journal,
        &Trade {
            number: 1,
            analysis: Some(&analysis),
            closed_at: AT_HORIZON,
            back: "0.50",
        },
    );
    // Closed a fortnight early for a gain: what it would have made at the
    // horizon is not known.
    record(
        &mut journal,
        &Trade {
            number: 2,
            analysis: Some(&analysis),
            closed_at: "2026-12-04T15:00:00Z",
            back: "0.50",
        },
    );
    // No analysis was stored with its order.
    record(
        &mut journal,
        &Trade {
            number: 3,
            analysis: None,
            closed_at: AT_HORIZON,
            back: "3.10",
        },
    );
    // Still open: not a closed trade at all.
    let spread = short_put_spread();
    let open = order(OrderDraft::open(&spread), 99);
    journal
        .record_order(&open, time("2026-11-03T15:00:00Z"), Some(&analysis), None)
        .unwrap();
    journal
        .apply(&fill(
            &open,
            &spread,
            "2026-11-03T15:00:00Z",
            ["2.00", "0.90"],
        ))
        .unwrap();

    let report = journal_report(&shell_with(journal)).unwrap();
    assert_eq!((report.trades, report.wins), (3, 2));
    assert_eq!(report.realised_pnl, (70 + 70 - 190).to_string());
    assert_eq!(
        report.pop.rows,
        [CalibrationRowView {
            predicted: 0.8,
            realised: 1.0,
            count: 1
        }]
    );
    assert_eq!((report.no_forecast, report.closed_early), (1, 1));

    // An empty journal reports nothing, and no journal says so.
    let empty = temp_db();
    let report = journal_report(&shell_with(Journal::open(&empty.path).unwrap())).unwrap();
    assert_eq!(report.trades, 0);
    assert!(report.pop.rows.is_empty());
    assert_eq!(report.pop.brier, None);
    assert!(matches!(
        journal_report(&fixture_shell()),
        Err(IpcError::Data { .. })
    ));
}

// Check 4

#[test]
fn m11_08_a_run_reports_its_progress_to_the_end() {
    let seen = RefCell::new(Vec::new());
    let view = backtest_watched(&fixture_shell(), &f1_backtest_request(), &|p| {
        seen.borrow_mut().push(p);
    })
    .unwrap();
    let seen = seen.into_inner();
    assert_eq!(view, golden());
    assert_eq!(
        seen.first(),
        Some(&BacktestProgress {
            done: 0,
            total: BACKTEST_DAYS
        })
    );
    assert_eq!(
        seen.last(),
        Some(&BacktestProgress {
            done: BACKTEST_DAYS,
            total: BACKTEST_DAYS
        })
    );
    assert!(seen.windows(2).all(|pair| pair[0].done < pair[1].done));
    assert!(seen.iter().all(|p| p.total == BACKTEST_DAYS));
    // About one a hundredth: enough to draw, not one a close.
    assert!((90..=110).contains(&seen.len()), "{}", seen.len());
}

#[test]
fn m11_08_a_run_is_cancelled_from_another_thread_and_the_next_one_runs() {
    // The run is on a thread of its own, as the async command is on the
    // runtime's; this thread, standing for the window's, is never held up
    // by it: it hears of progress, asks for the stop and gets its answer
    // while the run is still under way.
    let shell = Arc::new(fixture_shell());
    let (told, hears) = mpsc::channel();
    let (go, wait) = mpsc::channel::<()>();
    let runner = {
        let shell = Arc::clone(&shell);
        std::thread::spawn(move || {
            let after = RefCell::new(0_u32);
            let result = backtest_watched(&shell, &f1_backtest_request(), &|p| {
                if p.done == 0 {
                    told.send(p).unwrap();
                    // Held here until the other thread has cancelled.
                    wait.recv().unwrap();
                } else {
                    *after.borrow_mut() += 1;
                }
            });
            (result, after.into_inner())
        })
    };
    let first = hears.recv().unwrap();
    assert_eq!(first.done, 0);
    cancel(&*shell);
    go.send(()).unwrap();
    let (result, after) = runner.join().unwrap();
    assert_eq!(result, Err(IpcError::Superseded));
    // It stopped at the very next close: nothing more was reported.
    assert_eq!(after, 0);

    // Stopping is not sticky: the next run goes through.
    assert_eq!(backtest(&*shell, &f1_backtest_request()).unwrap(), golden());

    // A later run stops an earlier one too.
    let inner = RefCell::new(None);
    let outer = backtest_watched(&*shell, &f1_backtest_request(), &|p| {
        if p.done == 0 {
            *inner.borrow_mut() = Some(backtest(&*shell, &f1_backtest_request()));
        }
    });
    assert_eq!(outer, Err(IpcError::Superseded));
    assert_eq!(inner.into_inner().unwrap().unwrap(), golden());
}
