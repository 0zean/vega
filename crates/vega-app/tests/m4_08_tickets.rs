//! Plan unit M4-08: close and roll tickets. Check numbers refer to
//! docs/PLAN.md.

use std::str::FromStr;

use vega_app::tickets::{self, TicketError};
use vega_domain::{
    Decimal, Expiry, Instrument, Intent, OrderDraft, OrderError, OrderLeg, Permissions, Right, Side,
};
use vega_testkit::strategies::{dec_expiry, f4, jan_expiry, option};

const LEVEL_3: Permissions = Permissions {
    options_level: 3,
    shares_held: 0,
};

fn uvxy_call(expiry: Expiry, strike: &str) -> Instrument {
    Instrument::Option(option("UVXY", expiry, strike, Right::Call))
}

/// Each leg with its whole contract count.
fn counts(draft: &OrderDraft) -> Vec<(Instrument, Side, Intent, u32)> {
    draft
        .legs()
        .iter()
        .map(|l: &OrderLeg| {
            (
                l.instrument.clone(),
                l.side,
                l.intent,
                l.ratio * draft.quantity(),
            )
        })
        .collect()
}

fn priced(draft: OrderDraft, limit: &str) -> OrderDraft {
    draft.with_limit(Decimal::from_str(limit).unwrap())
}

// Check 1

#[test]
fn m4_08_closing_f4_reverses_each_leg() {
    let close = tickets::close(&f4());
    assert_eq!(
        counts(&close),
        [
            (uvxy_call(dec_expiry(), "25"), Side::Buy, Intent::Close, 2),
            (uvxy_call(jan_expiry(), "30"), Side::Sell, Intent::Close, 3),
        ]
    );
    // Closing needs no cover and no level beyond what was held.
    let none = Permissions {
        options_level: 0,
        shares_held: 0,
    };
    assert_eq!(priced(close, "-1.00").validate(&none), Ok(()));
}

// Check 2

#[test]
fn m4_08_rolling_the_short_leg_to_jan_25_is_covered_by_the_jan_30s() {
    let jan25 = option("UVXY", jan_expiry(), "25", Right::Call);
    let roll = tickets::roll(&f4(), &uvxy_call(dec_expiry(), "25"), jan25).unwrap();
    assert_eq!(
        counts(&roll),
        [
            (uvxy_call(dec_expiry(), "25"), Side::Buy, Intent::Close, 2),
            (uvxy_call(jan_expiry(), "25"), Side::Sell, Intent::Open, 2),
        ]
    );
    // Two units of one each.
    assert_eq!(roll.quantity(), 2);
    let roll = priced(roll, "-0.40");
    assert_eq!(roll.validate(&LEVEL_3), Ok(()));
    // The Jan 30 longs are what covers it: without them it is naked.
    let bare = priced(
        OrderDraft::of_counts(roll.underlying().clone(), roll_legs()),
        "-0.40",
    );
    assert_eq!(
        bare.validate(&LEVEL_3),
        Err(OrderError::UncoveredShort { leg: 1 })
    );
    // A spread made by roll still needs level 3.
    assert_eq!(
        roll.validate(&Permissions {
            options_level: 2,
            shares_held: 0
        }),
        Err(OrderError::LevelTooLow {
            required: 3,
            level: 2
        })
    );
}

fn roll_legs() -> Vec<(Instrument, Side, Intent, u64)> {
    vec![
        (uvxy_call(dec_expiry(), "25"), Side::Buy, Intent::Close, 2),
        (uvxy_call(jan_expiry(), "25"), Side::Sell, Intent::Open, 2),
    ]
}

// Check 3

#[test]
fn m4_08_a_roll_that_leaves_a_short_uncovered_is_refused() {
    // The short rolled past the longs' expiry: Jan 30s cannot cover a Feb.
    let feb = Expiry::from_ymd(2027, 2, 19).unwrap();
    let roll = tickets::roll(
        &f4(),
        &uvxy_call(dec_expiry(), "25"),
        option("UVXY", feb, "25", Right::Call),
    )
    .unwrap();
    assert_eq!(
        priced(roll, "-0.80").validate(&LEVEL_3),
        Err(OrderError::UncoveredShort { leg: 1 })
    );

    // The longs rolled to before the short's expiry leave it bare too.
    let nov = Expiry::from_ymd(2026, 11, 20).unwrap();
    let roll = tickets::roll(
        &f4(),
        &uvxy_call(jan_expiry(), "30"),
        option("UVXY", nov, "30", Right::Call),
    )
    .unwrap();
    assert_eq!(
        priced(roll, "0.10").validate(&LEVEL_3),
        Err(OrderError::LeavesShortUncovered {
            contract: option("UVXY", dec_expiry(), "25", Right::Call)
        })
    );
    // Rolling them later instead keeps the short covered.
    let feb = Expiry::from_ymd(2027, 2, 19).unwrap();
    let later = tickets::roll(
        &f4(),
        &uvxy_call(jan_expiry(), "30"),
        option("UVXY", feb, "30", Right::Call),
    )
    .unwrap();
    assert_eq!(priced(later, "0.10").validate(&LEVEL_3), Ok(()));

    // Tickets only roll what is held, into something new.
    let jan30 = option("UVXY", jan_expiry(), "30", Right::Call);
    assert_eq!(
        tickets::roll(&f4(), &uvxy_call(jan_expiry(), "35"), jan30.clone()),
        Err(TicketError::NotHeld)
    );
    assert_eq!(
        tickets::roll(&f4(), &uvxy_call(dec_expiry(), "25"), jan30),
        Err(TicketError::AlreadyHeld)
    );
}
