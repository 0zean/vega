//! Plan unit M11-07: backtest exits and settlement. Check numbers refer to
//! docs/PLAN.md. Check 6 (M6-01's five checks stand) is
//! `m6_01_backtest.rs` itself, which still passes as written.
//!
//! The quoted histories are M6-01's: `TEST` puts 95 and 90 expiring
//! 2026-12-18, and M3-09's short put spread (−1 put 95, +1 put 90).

use vega_analytics::backtest::{
    Action, Config, ExitPlan, ExitReason, Fidelity, Managed, Position, Report, Rule, run,
};
use vega_analytics::history::DailyBars;
use vega_analytics::iv_history::{BarRules, Excluded, OptionBar, closing_chain};
use vega_analytics::journal::{CalibrationRow, ClosedTrade, report};
use vega_analytics::pricer::BlackScholes;
use vega_analytics::replay::{ChainGrid, ModelReplay, RealisedVol, ReplayModel, Spread};
use vega_domain::{
    Bar, ChainEntry, ChainSnapshot, Decimal, Deliverable, Leg, Money, NaiveDate, Price, Quantity,
    Quote, Right, Stat, Strategy, Timestamp,
};
use vega_testkit::bars::weekdays;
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

fn date(month: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, month, day).unwrap()
}

/// A New York standard-time instant on a day of 2026 (UTC − 5).
fn new_york(month: u32, day: u32, hour: u32, minute: u32) -> Timestamp {
    date(month, day)
        .and_hms_opt(hour + 5, minute, 0)
        .unwrap()
        .and_utc()
}

/// 16:00 New York.
fn close(month: u32, day: u32) -> Timestamp {
    new_york(month, day, 16, 0)
}

/// A `TEST` chain at `at` with the Dec puts `quotes` as (strike, bid, ask).
fn snapshot(at: Timestamp, spot: &str, quotes: &[(&str, &str, &str)]) -> ChainSnapshot {
    let entries = quotes.iter().map(|(strike, bid, ask)| ChainEntry {
        contract: option("TEST", dec_expiry(), strike, Right::Put),
        quote: Quote::new(dec(bid), dec(ask), at).unwrap(),
    });
    ChainSnapshot::new(symbol("TEST"), at, price(spot), entries).unwrap()
}

const OPENING: &[(&str, &str, &str)] = &[("95", "2.00", "2.20"), ("90", "0.80", "0.90")];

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

fn quoted(history: &[ChainSnapshot], rule: &impl Rule) -> Report {
    run(history, Fidelity::Quoted, rule, &Config::default()).unwrap()
}

/// Enters on Nov 3 and never asks to leave.
fn never() -> Managed<impl Fn(&ChainSnapshot) -> Option<Strategy>> {
    Managed {
        entry: |s: &ChainSnapshot| (s.as_of() == close(11, 3)).then(short_put_spread),
        exits: ExitPlan::default(),
    }
}

// Check 1

/// The day the scripted path crosses 100.
fn crossing() -> NaiveDate {
    date(11, 4)
}

/// Weekday closes to the end of 2026: 98 and 99 in turn up to Nov 3, then
/// 101 and 102. The model replay's strike step is 1 up to a spot of 100
/// and 2.5 above it.
fn crossing_path() -> DailyBars {
    let dates = weekdays(date(12, 31), 90);
    let bars = dates
        .iter()
        .enumerate()
        .map(|(i, &day)| {
            let level = if day < crossing() { 98 } else { 101 };
            let p = Price::new(Decimal::from(level + (i % 2) as i64)).unwrap();
            Bar::new(day, p, p, p, p, Decimal::from(1000)).unwrap()
        })
        .collect();
    DailyBars::new(symbol("TEST"), bars).unwrap()
}

/// Short the 96 put, long the 93: both on the 1-wide grid and neither on
/// the 2.5-wide one.
fn off_grid_spread() -> Strategy {
    Strategy::new([
        Leg::option(
            option("TEST", dec_expiry(), "96", Right::Put),
            Quantity::new(-1).unwrap(),
        ),
        Leg::option(
            option("TEST", dec_expiry(), "93", Right::Put),
            Quantity::new(1).unwrap(),
        ),
    ])
    .unwrap()
}

fn half_or_21() -> Managed<impl Fn(&ChainSnapshot) -> Option<Strategy>> {
    Managed {
        entry: |s: &ChainSnapshot| (s.as_of() == close(11, 3)).then(off_grid_spread),
        exits: ExitPlan::half_profit_or_21_dte(),
    }
}

#[test]
fn m11_07_a_trade_is_valued_and_closed_after_its_strikes_leave_the_grid() {
    let history = crossing_path();
    let replay = ModelReplay::new(
        &history,
        ReplayModel {
            ratio: 1.25,
            realised: RealisedVol::Trailing { days: 20 },
            rate: 0.0,
            carry_yield: 0.0,
        },
        ChainGrid::default(),
        Spread::default(),
        &BlackScholes,
    )
    .unwrap();
    let index_of = |day: NaiveDate| history.bars().iter().position(|b| b.date == day).unwrap();
    let lists = |chain: &ChainSnapshot, strike: &str| {
        let wanted = option("TEST", dec_expiry(), strike, Right::Put);
        chain
            .get(wanted.expiry, wanted.strike, wanted.right)
            .is_some()
    };

    // The step does change under the trade: the day before the crossing
    // lists both strikes, the day of it neither.
    let before = replay.day(index_of(date(11, 3))).unwrap().snapshot;
    assert!(lists(&before, "96") && lists(&before, "93"));
    let after = replay.day(index_of(crossing())).unwrap().snapshot;
    assert!(!lists(&after, "96") && !lists(&after, "93"));
    assert!(lists(&after, "97.5") && lists(&after, "95"));

    let report = replay
        .backtest(&half_or_21(), &Config::default())
        .unwrap()
        .backtest;
    assert_eq!(report.trades.len(), 1);
    let trade = &report.trades[0];
    assert_eq!(trade.entered, close(11, 3));

    // Held and valued at every close from the crossing on, then out at
    // half the credit on the scripted day.
    let held: Vec<&Action> = report
        .decisions
        .iter()
        .filter(|d| d.as_of > close(11, 3) && d.as_of < close(11, 17))
        .map(|d| &d.action)
        .collect();
    assert_eq!(held.len(), 9);
    for action in &held {
        assert!(
            matches!(
                action,
                Action::Held {
                    trade: 0,
                    pnl: Stat::Value(_)
                }
            ),
            "{action:?}"
        );
    }
    let exit = trade.exit.as_ref().unwrap();
    assert_eq!(
        (exit.at, exit.reason),
        (close(11, 17), ExitReason::ProfitTarget)
    );
    assert!(!exit.approximate);
    let Stat::Value(max) = trade.max_profit else {
        panic!("{:?}", trade.max_profit)
    };
    assert!(exit.pnl.amount() >= max.amount() / Decimal::TWO);
    assert_eq!(report.summary.could_not_exit, 0);
    assert!(
        report
            .decisions
            .iter()
            .all(|d| !matches!(d.action, Action::CouldNotExit { .. }))
    );

    // Over the plain chains, which forget the trade, it cannot be valued
    // on the crossing day and is never closed by the rule.
    let plain: Vec<ChainSnapshot> = replay
        .chains()
        .filter_map(Result::ok)
        .map(|c| c.snapshot)
        .collect();
    let blind = run(
        &plain,
        Fidelity::Synthetic,
        &half_or_21(),
        &Config::default(),
    )
    .unwrap();
    let at_crossing = blind
        .decisions
        .iter()
        .find(|d| d.as_of == close(11, 4))
        .unwrap();
    assert!(
        matches!(
            at_crossing.action,
            Action::Held {
                pnl: Stat::Unavailable(_),
                ..
            }
        ),
        "{at_crossing:?}"
    );
    assert_ne!(
        blind.trades[0].exit.as_ref().map(|e| e.reason),
        Some(ExitReason::ProfitTarget)
    );
}

#[test]
fn m11_07_a_held_contract_leaves_the_chain_once_it_expires() {
    let history = crossing_path();
    let replay = ModelReplay::new(
        &history,
        ReplayModel {
            ratio: 1.25,
            realised: RealisedVol::Trailing { days: 20 },
            rate: 0.0,
            carry_yield: 0.0,
        },
        ChainGrid::default(),
        Spread::default(),
        &BlackScholes,
    )
    .unwrap();
    let held = [option("TEST", dec_expiry(), "96", Right::Put)];
    let index_of = |day: NaiveDate| history.bars().iter().position(|b| b.date == day).unwrap();
    let has = |day: NaiveDate| {
        let chain = replay.day_holding(index_of(day), &held).unwrap().snapshot;
        chain
            .get(held[0].expiry, held[0].strike, held[0].right)
            .is_some()
    };
    assert!(has(date(12, 17)));
    // On its expiry day it is settled, not quoted.
    assert!(!has(date(12, 18)));
    assert!(!has(date(12, 21)));

    // Nothing else in the chain moves for holding it.
    let with = replay
        .day_holding(index_of(date(12, 1)), &held)
        .unwrap()
        .snapshot;
    let without = replay.day(index_of(date(12, 1))).unwrap().snapshot;
    assert_eq!(with.len(), without.len() + 1);
    for slice in without.slices() {
        for right in [Right::Call, Right::Put] {
            for row in slice.side(right).rows() {
                let c = row.contract;
                let same = with.get(c.expiry, c.strike, c.right).unwrap();
                assert_eq!(same.quote, row.quote);
            }
        }
    }
}

// Check 2

#[test]
fn m11_07_a_worthless_long_closes_at_zero_and_a_no_bid_short_at_its_ask() {
    // The short 95 has no bid and an ask of 0.05; the long 90 wing is
    // offered at 0.01 with no bid.
    let history = vec![
        snapshot(close(11, 3), "100", OPENING),
        snapshot(
            close(11, 4),
            "110",
            &[("95", "0", "0.05"), ("90", "0", "0.01")],
        ),
    ];
    let rule = Scripted {
        enter_at: close(11, 3),
        exit_at: close(11, 4),
    };
    let report = quoted(&history, &rule);
    assert_eq!(
        report.decisions[1].action,
        Action::Exited {
            trade: 0,
            reason: ExitReason::Signal
        }
    );
    let trade = &report.trades[0];
    let exits: Vec<Option<Price>> = trade.legs.iter().map(|l| l.exit).collect();
    assert_eq!(exits, [Some(price("0.05")), Some(price("0"))]);
    let exit = trade.exit.as_ref().unwrap();
    // Buying the 95 back costs 5; the wing brings nothing in.
    assert_eq!(exit.value, money("-5"));
    assert_eq!(exit.pnl, money("105"));
    assert!(!exit.approximate);
    assert_eq!(report.summary.could_not_exit, 0);

    // The same quotes value the trade while it is held.
    let holding = quoted(&history, &never());
    assert_eq!(
        holding.decisions[1].action,
        Action::Held {
            trade: 0,
            pnl: Stat::Value(money("105"))
        }
    );
}

#[test]
fn m11_07_a_no_bid_quote_still_opens_nothing_and_no_ask_closes_nothing() {
    // Opening: the long 90 could be bought at its ask, but the short 95
    // cannot be sold with no bid, and neither is opened on such a quote.
    let no_bid = &[("95", "0", "2.20"), ("90", "0", "0.90")];
    let history = vec![snapshot(close(11, 3), "100", no_bid)];
    let report = quoted(&history, &never());
    assert!(
        matches!(report.decisions[0].action, Action::CouldNotEnter { .. }),
        "{:?}",
        report.decisions
    );
    assert!(report.trades.is_empty());

    // Closing: a short leg with a bid and no ask cannot be bought back.
    let history = vec![
        snapshot(close(11, 3), "100", OPENING),
        snapshot(
            close(11, 4),
            "100",
            &[("95", "1.00", "0"), ("90", "0", "0.01")],
        ),
    ];
    let rule = Scripted {
        enter_at: close(11, 3),
        exit_at: close(11, 4),
    };
    let report = quoted(&history, &rule);
    assert!(
        matches!(
            report.decisions[1].action,
            Action::CouldNotExit {
                trade: 0,
                reason: ExitReason::Signal,
                ..
            }
        ),
        "{:?}",
        report.decisions
    );
}

// Check 3

#[test]
fn m11_07_settlement_uses_the_last_spot_on_or_before_the_close() {
    // Expiry day's last snapshot is at 15:59 with spot 93; the next is
    // Monday's close with spot 99. Settled against Monday's spot both puts
    // would be worthless.
    let history = vec![
        snapshot(close(11, 3), "100", OPENING),
        snapshot(new_york(12, 18, 15, 59), "93", &[]),
        snapshot(close(12, 21), "99", &[]),
    ];
    let report = quoted(&history, &never());
    assert_eq!(
        report.decisions[2].action,
        Action::Exited {
            trade: 0,
            reason: ExitReason::Expiry
        }
    );
    let trade = &report.trades[0];
    let exit = trade.exit.as_ref().unwrap();
    assert_eq!((exit.at, exit.reason), (close(12, 18), ExitReason::Expiry));
    assert!(exit.approximate);
    let settled: Vec<Option<Price>> = trade.legs.iter().map(|l| l.exit).collect();
    assert_eq!(settled, [Some(price("2")), Some(price("0"))]);
    assert_eq!(exit.value, money("-200"));
    assert_eq!(exit.pnl, money("-90"));
    let json = serde_json::to_string(&report).unwrap();
    assert!(json.contains(r#""approximate":true"#), "{json}");

    // A snapshot at the close itself is the closing spot: not approximate.
    let exact = vec![
        snapshot(close(11, 3), "100", OPENING),
        snapshot(new_york(12, 18, 15, 59), "97", &[]),
        snapshot(close(12, 18), "93", &[]),
    ];
    let report = quoted(&exact, &never());
    let exit = report.trades[0].exit.as_ref().unwrap();
    assert_eq!((exit.at, exit.pnl), (close(12, 18), money("-90")));
    assert!(!exit.approximate);

    // No snapshot on the expiry day at all: the last one before it.
    let gap = vec![
        snapshot(close(11, 3), "100", OPENING),
        snapshot(close(12, 17), "94", OPENING),
        snapshot(close(12, 21), "99", &[]),
    ];
    let report = quoted(&gap, &never());
    let exit = report.trades[0].exit.as_ref().unwrap();
    assert_eq!(exit.at, close(12, 18));
    assert!(exit.approximate);
    // The 95 put is worth 1 against 94.
    assert_eq!(exit.pnl, money("10"));
}

// Check 4

#[test]
fn m11_07_a_summary_says_how_often_a_close_could_not_be_filled() {
    // The signal comes on Nov 4, when the 95 put has no quote, and the
    // 21-DTE exit asks again on Nov 27 and 30 with the 90 put stale.
    struct Insistent;
    impl Rule for Insistent {
        fn enter(&self, snapshot: &ChainSnapshot) -> Option<Strategy> {
            (snapshot.as_of() == close(11, 3)).then(short_put_spread)
        }
        fn exit(&self, position: &Position<'_>, _: &ChainSnapshot) -> Option<ExitReason> {
            ExitPlan {
                days_to_expiry: Some(44),
                ..ExitPlan::default()
            }
            .check(position)
        }
    }
    let one_leg = &[("90", "0.80", "0.90")];
    let history = vec![
        snapshot(close(11, 3), "100", OPENING),
        snapshot(close(11, 4), "100", one_leg),
        snapshot(close(11, 5), "100", one_leg),
        snapshot(close(11, 6), "100", OPENING),
    ];
    let report = quoted(&history, &Insistent);
    let stuck = report
        .decisions
        .iter()
        .filter(|d| matches!(d.action, Action::CouldNotExit { .. }))
        .count();
    assert_eq!(stuck, 2);
    assert_eq!(report.summary.could_not_exit, 2);
    assert_eq!(
        report.summary.caveats,
        [
            "A close could not be filled at 2 snapshots (1 trade). Those trades stayed open \
             past their rule, so these totals are not the rule's."
        ]
    );
    // It did close in the end, and the total still carries the warning.
    assert_eq!(report.summary.closed, 1);
    let json = serde_json::to_string(&report.summary).unwrap();
    assert!(json.contains(r#""could_not_exit":2"#), "{json}");

    // One snapshot reads in the singular.
    let report = quoted(&history[..2], &Insistent);
    assert_eq!(report.summary.could_not_exit, 1);
    assert!(
        report.summary.caveats[0]
            .starts_with("A close could not be filled at 1 snapshot (1 trade)."),
        "{:?}",
        report.summary.caveats
    );

    // A clean run has neither.
    let clean = quoted(
        &[
            snapshot(close(11, 3), "100", OPENING),
            snapshot(close(11, 4), "100", OPENING),
        ],
        &Insistent,
    );
    assert_eq!(clean.summary.could_not_exit, 0);
    assert!(clean.summary.caveats.is_empty());
    assert_eq!(clean.summary.closed, 1);
}

// Check 5

fn journal(pop: f64, p50: f64, pnl: i64, horizon: Option<i64>, first: Option<bool>) -> ClosedTrade {
    ClosedTrade {
        pop: Some(pop),
        p50: Some(p50),
        pnl: Money::new(pnl.into()),
        horizon_pnl: horizon.map(|h| Money::new(h.into())),
        target_first: first,
    }
}

#[test]
fn m11_07_pop_is_scored_at_the_horizon_and_p50_on_reaching_the_target_first() {
    let trades = [
        // Closed early for a gain, and the position went on to lose by
        // the horizon: a win in the journal, a miss for POP.
        journal(0.7, 0.4, 60, Some(-200), Some(true)),
        // Stopped out for a loss, and it would have finished in profit: a
        // hit for POP. The stop came before the target: a miss for P50.
        journal(0.7, 0.4, -150, Some(80), Some(false)),
        // Closed at 21 DTE with more than the target's profit, which it
        // first reached that day: the other exit came first.
        journal(0.7, 0.4, 90, Some(90), Some(false)),
        // Held to the horizon in profit without touching the target.
        journal(0.7, 0.4, 20, Some(20), Some(false)),
    ];
    let scored = report(&trades).unwrap();
    assert_eq!((scored.trades, scored.wins), (4, 3));
    assert_eq!(scored.realised_pnl, Money::new(20.into()));
    // POP: three of four in profit at the horizon, though three of four
    // realised a gain on other trades.
    assert_eq!(
        scored.pop.rows,
        [CalibrationRow {
            predicted: 0.7,
            realised: 0.75,
            count: 4
        }]
    );
    // P50: one of four reached the target before any other exit.
    assert_eq!(
        scored.p50.rows,
        [CalibrationRow {
            predicted: 0.4,
            realised: 0.25,
            count: 4
        }]
    );

    // A trade whose event is not known is left out of that table, not
    // scored on its realised result.
    let unknown = [
        journal(0.7, 0.4, 60, None, None),
        journal(0.7, 0.4, 60, Some(60), None),
    ];
    let scored = report(&unknown).unwrap();
    assert_eq!(scored.wins, 2);
    assert_eq!(scored.pop.rows[0].count, 1);
    assert!(scored.p50.rows.is_empty());
    assert_eq!(scored.p50.brier, None);
}

// Build: non-standard contracts are left out.

#[test]
fn m11_07_a_non_standard_contract_is_left_out_of_a_reconstructed_chain() {
    let day = date(11, 3);
    let standard = option("TEST", dec_expiry(), "95", Right::Put);
    let mut adjusted = option("TEST", dec_expiry(), "90", Right::Put);
    adjusted.deliverable = Deliverable::NonStandard;
    let bar = |contract: &vega_domain::Contract| OptionBar {
        contract: contract.clone(),
        close: price("2.10"),
        volume: 500,
        last_trade: new_york(11, 3, 15, 55),
    };
    let (chain, excluded) = closing_chain(
        symbol("TEST"),
        day,
        price("100"),
        &[bar(&standard), bar(&adjusted)],
        &BarRules::default(),
    )
    .unwrap();
    assert_eq!(chain.len(), 1);
    assert!(
        chain
            .get(standard.expiry, standard.strike, standard.right)
            .is_some()
    );
    assert_eq!(excluded, [(adjusted.clone(), Excluded::NonStandard)]);
    assert_eq!(
        BarRules::default().check(&bar(&adjusted), day),
        Err(Excluded::NonStandard)
    );
}
