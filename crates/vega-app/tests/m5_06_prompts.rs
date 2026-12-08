//! Plan unit M5-06: lifecycle prompts. Check numbers refer to
//! docs/PLAN.md. Table-driven: each state maps to an exact set.

use std::collections::BTreeSet;

use vega_app::prompts::{Lifecycle, Prompt, Prompter, ShortLeg, VolWatch, prompts};
use vega_domain::{Expiry, Right};

use Prompt::{AssignmentShortStock, ExpiryRisk, HedgeDelta, TargetReached, VolOutsideBand};

fn dec() -> Expiry {
    Expiry::from_ymd(2026, 12, 18).unwrap()
}

fn jan() -> Expiry {
    Expiry::from_ymd(2027, 1, 15).unwrap()
}

/// F4 on a quiet day: inside the band, short of target, three weeks from
/// the Dec expiry, Jan vol where it was at entry.
fn quiet() -> Lifecycle {
    Lifecycle {
        adjusted_delta: 4.0,
        band_half_width: 5.69,
        pnl: 20.0,
        profit_target: Some(56.93),
        loss_limit: None,
        spot: 23.41,
        expected_move: 3.99,
        front_expiry: Some((dec(), 21)),
        shorts: vec![ShortLeg {
            right: Right::Call,
            strike: 25.0,
            expiry: dec(),
        }],
        hard_to_borrow: false,
        vols: vec![VolWatch {
            expiry: jan(),
            now: 1.00,
            entry: 1.00,
            band: 0.15,
        }],
    }
}

fn set(items: &[Prompt]) -> BTreeSet<Prompt> {
    items.iter().copied().collect()
}

/// The table: a change to the quiet state, and exactly what it raises.
/// One row: its name, the change to the quiet state, and what it raises.
type Row = (&'static str, Box<dyn Fn(&mut Lifecycle)>, BTreeSet<Prompt>);

fn table() -> Vec<Row> {
    vec![
        // Check 5: nothing.
        ("quiet", Box::new(|_| {}), set(&[])),
        // Check 1.
        (
            "delta above the band",
            Box::new(|s| s.adjusted_delta = 9.99),
            set(&[HedgeDelta]),
        ),
        (
            "delta below the band",
            Box::new(|s| s.adjusted_delta = -6.0),
            set(&[HedgeDelta]),
        ),
        (
            "delta on the edge",
            Box::new(|s| s.adjusted_delta = 5.69),
            set(&[]),
        ),
        // Check 2.
        (
            "at target",
            Box::new(|s| s.pnl = 56.93),
            set(&[TargetReached]),
        ),
        (
            "past target",
            Box::new(|s| s.pnl = 80.0),
            set(&[TargetReached]),
        ),
        (
            "no target",
            Box::new(|s| {
                s.pnl = 80.0;
                s.profit_target = None;
            }),
            set(&[]),
        ),
        // Check 3.
        (
            "expiry near, short within a move",
            Box::new(|s| s.front_expiry = Some((dec(), 5))),
            set(&[ExpiryRisk]),
        ),
        (
            "expiry near, hard to borrow",
            Box::new(|s| {
                s.front_expiry = Some((dec(), 3));
                s.hard_to_borrow = true;
            }),
            set(&[ExpiryRisk, AssignmentShortStock]),
        ),
        (
            "expiry six days out",
            Box::new(|s| s.front_expiry = Some((dec(), 6))),
            set(&[]),
        ),
        (
            "expiry near, short far from spot",
            Box::new(|s| {
                s.front_expiry = Some((dec(), 2));
                s.spot = 18.0;
            }),
            set(&[]),
        ),
        (
            "expiry near, hard to borrow, short put",
            Box::new(|s| {
                s.front_expiry = Some((dec(), 2));
                s.hard_to_borrow = true;
                s.shorts[0].right = Right::Put;
            }),
            // A short put's assignment leaves the account long stock.
            set(&[ExpiryRisk]),
        ),
        (
            "near short is in a later expiry",
            Box::new(|s| {
                s.front_expiry = Some((dec(), 2));
                s.shorts[0].expiry = jan();
            }),
            set(&[]),
        ),
        // Check 4.
        (
            "Jan vol up 20 points",
            Box::new(|s| s.vols[0].now = 1.20),
            set(&[VolOutsideBand]),
        ),
        (
            "Jan vol down 16 points",
            Box::new(|s| s.vols[0].now = 0.84),
            set(&[VolOutsideBand]),
        ),
        (
            "Jan vol up 10 points",
            Box::new(|s| s.vols[0].now = 1.10),
            set(&[]),
        ),
        // Several at once.
        (
            "spike into expiry",
            Box::new(|s| {
                s.adjusted_delta = 15.0;
                s.front_expiry = Some((dec(), 4));
                s.spot = 26.0;
                s.hard_to_borrow = true;
                s.vols[0].now = 1.40;
            }),
            set(&[HedgeDelta, ExpiryRisk, AssignmentShortStock, VolOutsideBand]),
        ),
    ]
}

fn check(names: &[&str]) {
    for (name, change, want) in table() {
        if !names.contains(&name) {
            continue;
        }
        let mut state = quiet();
        change(&mut state);
        assert_eq!(prompts(&state), want, "{name}");
    }
}

#[test]
fn m5_06_1_delta_outside_the_band_asks_for_a_hedge() {
    check(&[
        "delta above the band",
        "delta below the band",
        "delta on the edge",
    ]);
}

#[test]
fn m5_06_2_reaching_the_target_says_so() {
    check(&["at target", "past target", "no target"]);
}

#[test]
fn m5_06_3_a_near_short_into_expiry_is_a_risk_and_hard_to_borrow_adds_short_stock() {
    check(&[
        "expiry near, short within a move",
        "expiry near, hard to borrow",
        "expiry six days out",
        "expiry near, short far from spot",
        "expiry near, hard to borrow, short put",
        "near short is in a later expiry",
    ]);
}

#[test]
fn m5_06_4_surviving_vol_outside_the_entry_band() {
    check(&[
        "Jan vol up 20 points",
        "Jan vol down 16 points",
        "Jan vol up 10 points",
    ]);
}

#[test]
fn m5_06_5_nothing_raises_nothing_and_a_repeat_raises_nothing_new() {
    check(&["quiet", "spike into expiry"]);
    // Every row of the table, checked once more as a whole.
    for (name, change, want) in table() {
        let mut state = quiet();
        change(&mut state);
        assert_eq!(prompts(&state), want, "{name}");
    }

    let mut prompter = Prompter::new();
    assert!(prompter.update(&quiet()).is_empty());
    let mut hot = quiet();
    hot.adjusted_delta = 9.99;
    assert_eq!(prompter.update(&hot), set(&[HedgeDelta]));
    // The same state again: nothing new.
    assert!(prompter.update(&hot).is_empty());
    assert_eq!(prompter.active(), &set(&[HedgeDelta]));
    // A second condition joins: only it is new.
    hot.pnl = 60.0;
    assert_eq!(prompter.update(&hot), set(&[TargetReached]));
    // Back inside the band, then out again: raised again.
    hot.adjusted_delta = 1.0;
    assert!(prompter.update(&hot).is_empty());
    hot.adjusted_delta = 9.99;
    assert_eq!(prompter.update(&hot), set(&[HedgeDelta]));
}
