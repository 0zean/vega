//! Plan unit M6-01: the backtest engine. Check numbers refer to
//! docs/PLAN.md.
//!
//! Every history here is scripted: `TEST` puts 95 and 90 expiring
//! 2026-12-18, quoted at each snapshot's 16:00 New York close, and the
//! trade is M3-09's short put spread (−1 put 95, +1 put 90).

use vega_analytics::backtest::{
    Action, BacktestError, Config, Decision, ExitPlan, ExitReason, Fidelity, Fills, Managed,
    Position, Report, Rule, run,
};
use vega_domain::{
    ChainEntry, ChainSnapshot, Decimal, Money, NaiveDate, Price, Quote, Right, Stat, Strategy,
    Timestamp,
};
use vega_testkit::strategies::{dec_expiry, option, short_put_spread, symbol};

fn dec(text: &str) -> Decimal {
    text.parse().unwrap()
}

fn money(text: &str) -> Money {
    Money::parse(text).unwrap()
}

fn price(text: &str) -> Price {
    Price::parse(text).unwrap()
}

/// 16:00 New York (21:00 UTC, standard time) on a day of 2026.
fn close(month: u32, day: u32) -> Timestamp {
    NaiveDate::from_ymd_opt(2026, month, day)
        .unwrap()
        .and_hms_opt(21, 0, 0)
        .unwrap()
        .and_utc()
}

/// A `TEST` chain at `at` with the Dec puts `quotes` as (strike, bid, ask).
fn snapshot(at: Timestamp, spot: &str, quotes: &[(&str, &str, &str)]) -> ChainSnapshot {
    let entries = quotes.iter().map(|(strike, bid, ask)| ChainEntry {
        contract: option("TEST", dec_expiry(), strike, Right::Put),
        quote: Quote::new(dec(bid), dec(ask), at).unwrap(),
    });
    ChainSnapshot::new(symbol("TEST"), at, price(spot), entries).unwrap()
}

/// Enters the short put spread at one instant and signals an exit at
/// another.
struct Scripted {
    enter_at: Timestamp,
    exit_at: Timestamp,
}

impl Rule for Scripted {
    fn enter(&self, snapshot: &ChainSnapshot) -> Option<Strategy> {
        (snapshot.as_of() == self.enter_at).then(short_put_spread)
    }

    fn exit(&self, _: &Position<'_>, snapshot: &ChainSnapshot) -> Option<ExitReason> {
        (snapshot.as_of() == self.exit_at).then_some(ExitReason::Signal)
    }
}

/// The three-snapshot history of check 1: the spread decays a little each
/// day.
fn three_days() -> Vec<ChainSnapshot> {
    vec![
        snapshot(
            close(11, 3),
            "100",
            &[("95", "2.00", "2.20"), ("90", "0.80", "0.90")],
        ),
        snapshot(
            close(11, 4),
            "101",
            &[("95", "1.50", "1.70"), ("90", "0.50", "0.60")],
        ),
        snapshot(
            close(11, 5),
            "102",
            &[("95", "1.00", "1.10"), ("90", "0.30", "0.40")],
        ),
    ]
}

fn scripted() -> Scripted {
    Scripted {
        enter_at: close(11, 3),
        exit_at: close(11, 5),
    }
}

fn quoted(history: &[ChainSnapshot], rule: &impl Rule, config: &Config) -> Report {
    run(history, Fidelity::Quoted, rule, config).unwrap()
}

// Check 1

#[test]
fn m6_01_entering_at_1_and_exiting_at_3_gives_the_exact_trade_and_pnl() {
    let report = quoted(&three_days(), &scripted(), &Config::default());

    let actions: Vec<&Action> = report.decisions.iter().map(|d| &d.action).collect();
    assert_eq!(
        actions,
        [
            &Action::Entered { trade: 0 },
            // Closing at snapshot 2's fills: buy the 95 at 1.70, sell the
            // 90 at 0.50, for −120 against the 110 credit.
            &Action::Held {
                trade: 0,
                pnl: Stat::Value(money("-10"))
            },
            &Action::Exited {
                trade: 0,
                reason: ExitReason::Signal
            },
        ]
    );

    assert_eq!(report.trades.len(), 1);
    let trade = &report.trades[0];
    assert_eq!(trade.entered, close(11, 3));
    let fills: Vec<(i32, Price, Option<Price>)> = trade
        .legs
        .iter()
        .map(|leg| (leg.quantity.get(), leg.entry, leg.exit))
        .collect();
    assert_eq!(
        fills,
        [
            (-1, price("2.00"), Some(price("1.10"))),
            (1, price("0.90"), Some(price("0.30"))),
        ]
    );
    // A 110 credit; closing pays 110 for the 95 and brings 30 in for the 90.
    assert_eq!(trade.entry_cost, money("-110"));
    assert_eq!(trade.max_profit, Stat::Value(money("110")));
    let exit = trade.exit.as_ref().unwrap();
    assert_eq!(exit.at, close(11, 5));
    assert_eq!(exit.reason, ExitReason::Signal);
    assert_eq!(exit.value, money("-80"));
    assert_eq!(exit.pnl, money("30"));
    assert_eq!(trade.open_pnl, None);

    let summary = &report.summary;
    assert_eq!(summary.closed, 1);
    assert_eq!(summary.wins, 1);
    assert_eq!(summary.total_pnl, money("30"));
    assert_eq!(summary.best, Some(money("30")));
    assert_eq!(summary.worst, Some(money("30")));
    assert_eq!(summary.max_drawdown, Money::ZERO);
    assert_eq!(report.fidelity, Fidelity::Quoted);
}

// Check 2

fn bits(decisions: &[Decision]) -> String {
    format!("{decisions:?}")
}

#[test]
fn m6_01_altering_snapshot_3_leaves_decisions_1_and_2_unchanged() {
    let history = three_days();
    let mut altered = history.clone();
    altered[2] = snapshot(
        close(11, 5),
        "80",
        &[("95", "15.00", "16.00"), ("90", "10.00", "11.00")],
    );
    check_prefix(&history, &altered, &scripted());
    check_prefix(&history, &altered, &half_or_21());
}

/// Decisions 1 and 2 are the same on `history` and `altered`, which differ
/// only at snapshot 3.
fn check_prefix(history: &[ChainSnapshot], altered: &[ChainSnapshot], rule: &impl Rule) {
    let config = Config::default();
    let (base, changed) = (
        quoted(history, rule, &config),
        quoted(altered, rule, &config),
    );
    assert_eq!(base.decisions[..2], changed.decisions[..2]);
    assert_eq!(bits(&base.decisions[..2]), bits(&changed.decisions[..2]));
    assert_eq!(
        serde_json::to_string(&base.decisions[..2]).unwrap(),
        serde_json::to_string(&changed.decisions[..2]).unwrap()
    );
    assert_eq!(base.trades[0].entered, changed.trades[0].entered);
    assert_eq!(base.trades[0].entry_cost, changed.trades[0].entry_cost);
    // The alteration itself is seen, at snapshot 3.
    assert_ne!(base.decisions[2], changed.decisions[2]);

    // The same two decisions as a history that stops at snapshot 2.
    let cut = quoted(&history[..2], rule, &config);
    assert_eq!(bits(&cut.decisions), bits(&base.decisions[..2]));
}

// Check 3

#[test]
fn m6_01_fills_take_the_full_half_spread_by_default() {
    assert_eq!(Fills::default().share_of_half_spread, Decimal::ONE);
    assert_eq!(Config::default().fills, Fills::default());

    let report = quoted(&three_days(), &scripted(), &Config::default());
    let legs = &report.trades[0].legs;
    // Sell the 95 at its bid and buy the 90 at its ask to open; buy the 95
    // at its ask and sell the 90 at its bid to close.
    assert_eq!(legs[0].entry.value(), dec("2.00"));
    assert_eq!(legs[1].entry.value(), dec("0.90"));
    assert_eq!(legs[0].exit.unwrap().value(), dec("1.10"));
    assert_eq!(legs[1].exit.unwrap().value(), dec("0.30"));
    assert_eq!(report.fills, Fills::default());

    // Other shares move from mid by exactly that share of the half-spread.
    let at = |share: &str| {
        let config = Config {
            fills: Fills {
                share_of_half_spread: dec(share),
            },
            ..Config::default()
        };
        let trade = quoted(&three_days(), &scripted(), &config).trades[0].clone();
        let entry: Vec<Decimal> = trade.legs.iter().map(|l| l.entry.value()).collect();
        let exit: Vec<Decimal> = trade.legs.iter().map(|l| l.exit.unwrap().value()).collect();
        (entry, exit, trade.exit.unwrap().pnl)
    };
    assert_eq!(
        at("0"),
        (
            vec![dec("2.10"), dec("0.85")],
            vec![dec("1.05"), dec("0.35")],
            money("55")
        )
    );
    assert_eq!(
        at("0.5"),
        (
            vec![dec("2.05"), dec("0.875")],
            vec![dec("1.075"), dec("0.325")],
            money("42.5")
        )
    );
    let too_far = Config {
        fills: Fills {
            share_of_half_spread: dec("1.5"),
        },
        ..Config::default()
    };
    assert_eq!(
        run(three_days(), Fidelity::Quoted, &scripted(), &too_far).unwrap_err(),
        BacktestError::BadFills
    );
}

// Check 4

fn half_or_21() -> Managed<impl Fn(&ChainSnapshot) -> Option<Strategy>> {
    Managed {
        entry: |s: &ChainSnapshot| (s.as_of() == close(11, 3)).then(short_put_spread),
        exits: ExitPlan::half_profit_or_21_dte(),
    }
}

fn exit_of(report: &Report) -> (Timestamp, ExitReason) {
    let exit = report.trades[0].exit.as_ref().unwrap();
    (exit.at, exit.reason)
}

#[test]
fn m6_01_half_profit_or_21_dte_fires_on_the_right_snapshot() {
    let config = Config::default();

    // The target is half the 110 credit, 55, on the profit from closing at
    // the fills. On Nov 5 the mid shows 60 but the fills only 45; on Nov 6
    // the fills show exactly 55.
    let target_path = vec![
        snapshot(
            close(11, 3),
            "100",
            &[("95", "2.00", "2.20"), ("90", "0.80", "0.90")],
        ),
        snapshot(
            close(11, 4),
            "100",
            &[("95", "1.40", "1.60"), ("90", "0.50", "0.60")],
        ),
        snapshot(
            close(11, 5),
            "102",
            &[("95", "0.80", "1.00"), ("90", "0.35", "0.45")],
        ),
        snapshot(
            close(11, 6),
            "104",
            &[("95", "0.60", "0.70"), ("90", "0.15", "0.20")],
        ),
        snapshot(
            close(11, 9),
            "105",
            &[("95", "0.40", "0.50"), ("90", "0.10", "0.15")],
        ),
    ];
    let report = quoted(&target_path, &half_or_21(), &config);
    assert_eq!(
        report.decisions[2].action,
        Action::Held {
            trade: 0,
            pnl: Stat::Value(money("45"))
        }
    );
    assert_eq!(exit_of(&report), (close(11, 6), ExitReason::ProfitTarget));
    assert_eq!(report.trades[0].exit.as_ref().unwrap().pnl, money("55"));
    assert_eq!(report.decisions[4].action, Action::Flat);

    // Never near the target: the 21-DTE exit fires on Nov 27, 21 days
    // before the Dec 18 expiry, and not on Nov 26 at 22.
    let flat = &[("95", "2.00", "2.20"), ("90", "0.80", "0.90")];
    let dte_path: Vec<ChainSnapshot> = [(11, 3), (11, 25), (11, 26), (11, 27), (11, 30)]
        .iter()
        .map(|&(m, d)| snapshot(close(m, d), "100", flat))
        .collect();
    let report = quoted(&dte_path, &half_or_21(), &config);
    let actions: Vec<&Action> = report.decisions.iter().map(|d| &d.action).collect();
    assert!(matches!(actions[2], Action::Held { .. }), "{actions:?}");
    assert_eq!(exit_of(&report), (close(11, 27), ExitReason::DaysToExpiry));
    assert_eq!(actions[4], &Action::Flat);

    // Both on the same snapshot: the target is checked first.
    let mut both = dte_path.clone();
    both[3] = snapshot(
        close(11, 27),
        "104",
        &[("95", "0.60", "0.70"), ("90", "0.15", "0.20")],
    );
    let report = quoted(&both, &half_or_21(), &config);
    assert_eq!(exit_of(&report), (close(11, 27), ExitReason::ProfitTarget));
}

#[test]
fn m6_01_a_trade_open_at_its_expiry_is_settled_at_intrinsic_value() {
    // A rule that never exits: the engine settles the spread at the Dec 18
    // close with spot at 93, the 95 put worth 2 and the 90 put nothing.
    let never = Managed {
        entry: |s: &ChainSnapshot| (s.as_of() == close(11, 3)).then(short_put_spread),
        exits: ExitPlan::default(),
    };
    let history = vec![
        snapshot(
            close(11, 3),
            "100",
            &[("95", "2.00", "2.20"), ("90", "0.80", "0.90")],
        ),
        snapshot(
            close(12, 17),
            "93",
            &[("95", "2.00", "2.10"), ("90", "0.01", "0.05")],
        ),
        snapshot(close(12, 18), "93", &[]),
    ];
    let report = quoted(&history, &never, &Config::default());
    let trade = &report.trades[0];
    let exit = trade.exit.as_ref().unwrap();
    assert_eq!((exit.at, exit.reason), (close(12, 18), ExitReason::Expiry));
    assert_eq!(exit.value, money("-200"));
    assert_eq!(exit.pnl, money("-90"));
    let settled: Vec<Option<Price>> = trade.legs.iter().map(|l| l.exit).collect();
    assert_eq!(settled, [Some(price("2")), Some(price("0"))]);

    // Stopping a day early leaves it open, valued at the last fills.
    let report = quoted(&history[..2], &never, &Config::default());
    assert_eq!(report.trades[0].exit, None);
    assert_eq!(report.trades[0].open_pnl, Some(Stat::Value(money("-99"))));
    assert_eq!(report.summary.closed, 0);
}

// Check 5

#[test]
fn m6_01_two_runs_give_byte_identical_reports() {
    // Re-enters whenever flat, so the history holds several trades and
    // every kind of decision.
    let always = Managed {
        entry: |_: &ChainSnapshot| Some(short_put_spread()),
        exits: ExitPlan {
            profit_target: Some(dec("0.5")),
            stop_loss: Some(money("100")),
            days_to_expiry: Some(21),
        },
    };
    let history = vec![
        snapshot(
            close(11, 3),
            "100",
            &[("95", "2.00", "2.20"), ("90", "0.80", "0.90")],
        ),
        snapshot(
            close(11, 4),
            "104",
            &[("95", "0.60", "0.70"), ("90", "0.15", "0.20")],
        ),
        snapshot(
            close(11, 5),
            "103",
            &[("95", "0.90", "1.00"), ("90", "0.20", "0.25")],
        ),
        snapshot(
            close(11, 6),
            "96",
            &[("95", "2.40", "2.60"), ("90", "0.70", "0.80")],
        ),
        snapshot(
            close(11, 9),
            "92",
            &[("95", "0", "3.70"), ("90", "1.00", "1.10")],
        ),
        snapshot(
            close(11, 10),
            "92",
            &[("95", "3.50", "3.70"), ("90", "1.00", "1.10")],
        ),
        snapshot(
            close(11, 27),
            "93",
            &[("95", "3.00", "3.10"), ("90", "0.90", "1.00")],
        ),
        snapshot(
            close(11, 30),
            "99",
            &[("95", "1.00", "1.10"), ("90", "0.30", "0.35")],
        ),
    ];
    let first = serde_json::to_vec(&quoted(&history, &always, &Config::default())).unwrap();
    let second = serde_json::to_vec(&quoted(&history, &always, &Config::default())).unwrap();
    assert_eq!(first, second);

    let report = quoted(&history, &always, &Config::default());
    let reasons: Vec<ExitReason> = report
        .trades
        .iter()
        .filter_map(|t| t.exit.as_ref().map(|e| e.reason))
        .collect();
    assert_eq!(
        reasons,
        [
            ExitReason::ProfitTarget,
            ExitReason::StopLoss,
            ExitReason::DaysToExpiry
        ]
    );
    assert!(
        report
            .decisions
            .iter()
            .any(|d| matches!(d.action, Action::CouldNotEnter { .. })),
        "{:?}",
        report.decisions
    );
    let text = String::from_utf8(first).unwrap();
    assert!(text.contains(r#""fidelity":"quoted""#), "{text}");
}
