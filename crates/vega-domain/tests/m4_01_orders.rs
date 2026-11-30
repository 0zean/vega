//! Plan unit M4-01: order typestate and local validation. Check numbers
//! refer to docs/PLAN.md; check 1 is a pair of doctests on
//! `vega_app::ports::m4_01_submit_takes_only_a_reviewed_order`.

use std::str::FromStr;

use vega_domain::{
    Contract, Decimal, Deliverable, Expiry, Instrument, Intent, Leg, MAX_LEGS, OrderDraft,
    OrderError, Permissions, Quantity, ReviewId, Right, RiskSummary, Side, Strategy, Strike,
    Symbol,
};

fn uvxy() -> Symbol {
    Symbol::parse("UVXY").unwrap()
}

fn dec() -> Expiry {
    Expiry::from_ymd(2026, 12, 18).unwrap()
}

fn jan() -> Expiry {
    Expiry::from_ymd(2027, 1, 15).unwrap()
}

fn nov() -> Expiry {
    Expiry::from_ymd(2026, 11, 20).unwrap()
}

fn contract(expiry: Expiry, strike: &str, right: Right) -> Contract {
    Contract::standard(uvxy(), expiry, Strike::parse(strike).unwrap(), right)
}

fn leg(expiry: Expiry, strike: &str, right: Right, n: i32) -> Leg {
    Leg::option(contract(expiry, strike, right), Quantity::new(n).unwrap())
}

fn strategy(legs: impl IntoIterator<Item = Leg>) -> Strategy {
    Strategy::new(legs).unwrap()
}

const LEVEL_3: Permissions = Permissions {
    options_level: 3,
    shares_held: 0,
};

fn risk() -> RiskSummary {
    RiskSummary {
        max_loss: None,
        buying_power: None,
    }
}

fn priced(draft: OrderDraft) -> OrderDraft {
    draft.with_limit(Decimal::from_str("1.14").unwrap())
}

// Check 2

#[test]
fn m4_01_f4_becomes_one_unit_of_a_two_to_three_ratio() {
    let f4 = strategy([
        leg(dec(), "25", Right::Call, -2),
        leg(jan(), "30", Right::Call, 3),
    ]);
    let draft = OrderDraft::open(&f4);
    assert_eq!(draft.quantity(), 1);
    let legs: Vec<(&Instrument, Side, Intent, u32)> = draft
        .legs()
        .iter()
        .map(|l| (&l.instrument, l.side, l.intent, l.ratio))
        .collect();
    let dec25 = Instrument::Option(contract(dec(), "25", Right::Call));
    let jan30 = Instrument::Option(contract(jan(), "30", Right::Call));
    assert_eq!(
        legs,
        [
            (&dec25, Side::Sell, Intent::Open, 2),
            (&jan30, Side::Buy, Intent::Open, 3),
        ]
    );

    // −4 and +6 contracts: two units of the same ratio.
    let doubled = OrderDraft::open(&strategy([
        leg(dec(), "25", Right::Call, -4),
        leg(jan(), "30", Right::Call, 6),
    ]));
    assert_eq!(doubled.quantity(), 2);
    assert_eq!(doubled.legs(), draft.legs());

    // It passes every check at level 3 and can be reviewed.
    let reviewed = priced(draft)
        .review(&LEVEL_3, risk(), ReviewId::new(1))
        .unwrap();
    assert_eq!(reviewed.limit(), Decimal::from_str("1.14").unwrap());
    assert_eq!(reviewed.order().quantity(), 1);

    // Closing reverses each side.
    let close = OrderDraft::close(&f4);
    assert_eq!(close.legs()[0].side, Side::Buy);
    assert_eq!(close.legs()[1].side, Side::Sell);
    assert!(close.legs().iter().all(|l| l.intent == Intent::Close));
}

// Check 3

#[test]
fn m4_01_five_legs_are_refused_with_a_sequenced_plan() {
    // An iron condor with an extra long call far out.
    let five = strategy([
        leg(dec(), "20", Right::Put, 1),
        leg(dec(), "22", Right::Put, -1),
        leg(dec(), "28", Right::Call, -1),
        leg(dec(), "30", Right::Call, 1),
        leg(jan(), "40", Right::Call, 2),
    ]);
    let draft = priced(OrderDraft::open(&five));
    let Err(OrderError::TooManyLegs { legs, plan }) = draft.validate(&LEVEL_3) else {
        panic!("five legs should be refused");
    };
    assert_eq!(legs, 5);
    let plan = plan.expect("a plan exists");
    assert!(plan.warning.contains("2 orders"), "{}", plan.warning);
    assert_eq!(plan.orders.len(), 2);
    // Every piece is within the limit and covered on its own.
    for order in &plan.orders {
        assert!(order.legs().len() <= MAX_LEGS);
        assert_eq!(
            priced(order.clone()).validate(&LEVEL_3),
            Ok(()),
            "{order:?}"
        );
    }
    // Together they hold every leg, each at its full count.
    let counts = |o: &OrderDraft| {
        o.legs()
            .iter()
            .map(|l| (l.instrument.clone(), l.side, l.ratio * o.quantity()))
            .collect::<Vec<_>>()
    };
    let mut pieces: Vec<_> = plan.orders.iter().flat_map(counts).collect();
    let mut whole = counts(&draft);
    pieces.sort_by_key(|p| format!("{p:?}"));
    whole.sort_by_key(|p| format!("{p:?}"));
    assert_eq!(pieces, whole);
    // The lone long call is its own order, in lowest terms: 2 contracts of 1.
    let last = &plan.orders[1];
    assert_eq!(
        (last.legs().len(), last.quantity(), last.legs()[0].ratio),
        (1, 2, 1)
    );
}

// Check 4

#[test]
fn m4_01_a_short_call_needs_cover_of_the_same_or_a_later_expiry() {
    let naked = OrderDraft::open(&strategy([leg(dec(), "25", Right::Call, -1)]));
    assert_eq!(
        priced(naked).validate(&LEVEL_3),
        Err(OrderError::UncoveredShort { leg: 0 })
    );

    for cover in [dec(), jan()] {
        let covered = OrderDraft::open(&strategy([
            leg(dec(), "25", Right::Call, -1),
            leg(cover, "30", Right::Call, 1),
        ]));
        assert_eq!(priced(covered).validate(&LEVEL_3), Ok(()), "{cover}");
    }

    let earlier = OrderDraft::open(&strategy([
        leg(dec(), "25", Right::Call, -1),
        leg(nov(), "30", Right::Call, 1),
    ]));
    assert_eq!(
        priced(earlier).validate(&LEVEL_3),
        Err(OrderError::UncoveredShort { leg: 0 })
    );

    // Too few longs for the shorts: the ratio counts.
    let thin = OrderDraft::open(&strategy([
        leg(dec(), "25", Right::Call, -3),
        leg(jan(), "30", Right::Call, 2),
    ]));
    assert_eq!(
        priced(thin).validate(&LEVEL_3),
        Err(OrderError::UncoveredShort { leg: 0 })
    );

    // Shares held cover a short call: a covered call, level 1.
    let call = priced(OrderDraft::open(&strategy([leg(
        dec(),
        "25",
        Right::Call,
        -2,
    )])));
    let holding = |shares, options_level| Permissions {
        options_level,
        shares_held: shares,
    };
    assert_eq!(call.validate(&holding(200, 1)), Ok(()));
    assert_eq!(
        call.validate(&holding(199, 3)),
        Err(OrderError::UncoveredShort { leg: 0 })
    );

    // A lone short put is cash-secured; in a multi-leg order it needs a
    // long put like a call does.
    let put = priced(OrderDraft::open(&strategy([leg(
        dec(),
        "20",
        Right::Put,
        -1,
    )])));
    assert_eq!(put.validate(&holding(0, 1)), Ok(()));
    let put_ratio = priced(OrderDraft::open(&strategy([
        leg(dec(), "22", Right::Put, -2),
        leg(dec(), "20", Right::Put, 1),
    ])));
    assert_eq!(
        put_ratio.validate(&LEVEL_3),
        Err(OrderError::UncoveredShort { leg: 0 })
    );

    // Closing a short is a buy, which needs no cover.
    let close = priced(OrderDraft::close(&strategy([leg(
        dec(),
        "25",
        Right::Call,
        -1,
    )])));
    assert_eq!(close.validate(&holding(0, 1)), Ok(()));
}

// Check 5

#[test]
fn m4_01_a_spread_needs_level_three() {
    let spread = priced(OrderDraft::open(&strategy([
        leg(dec(), "25", Right::Call, 1),
        leg(dec(), "30", Right::Call, -1),
    ])));
    let at = |options_level| Permissions {
        options_level,
        shares_held: 0,
    };
    assert_eq!(
        spread.validate(&at(2)),
        Err(OrderError::LevelTooLow {
            required: 3,
            level: 2
        })
    );
    assert_eq!(spread.validate(&at(3)), Ok(()));
    // A long option needs 2, a covered call 1.
    let long = priced(OrderDraft::open(&strategy([leg(
        dec(),
        "25",
        Right::Call,
        1,
    )])));
    assert_eq!(
        long.validate(&at(1)),
        Err(OrderError::LevelTooLow {
            required: 2,
            level: 1
        })
    );
    assert_eq!(long.validate(&at(2)), Ok(()));
    // Rejected orders can never be reviewed.
    assert!(spread.review(&at(2), risk(), ReviewId::new(1)).is_err());
}

// Check 6

#[test]
fn m4_01_an_adjusted_contract_can_only_be_closed() {
    let adjusted = Contract {
        deliverable: Deliverable::NonStandard,
        ..contract(dec(), "25", Right::Call)
    };
    let held = strategy([Leg::option(adjusted, Quantity::new(1).unwrap())]);
    assert_eq!(
        priced(OrderDraft::open(&held)).validate(&LEVEL_3),
        Err(OrderError::CloseOnly { leg: 0 })
    );
    assert_eq!(priced(OrderDraft::close(&held)).validate(&LEVEL_3), Ok(()));
}

#[test]
fn m4_01_an_order_needs_a_limit_before_review() {
    let spread = OrderDraft::open(&strategy([
        leg(dec(), "25", Right::Call, 1),
        leg(dec(), "30", Right::Call, -1),
    ]));
    assert_eq!(spread.validate(&LEVEL_3), Err(OrderError::NoLimit));
}
