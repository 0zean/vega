//! Plan unit M0-13: strategy templates. Check numbers refer to docs/PLAN.md.

use proptest::prelude::*;
use proptest::strategy::Strategy as Generator;
use proptest::test_runner::TestRunner;
use vega_analytics::templates::{Direction, RatioLeg, Template, TemplateError};
use vega_domain::Right::{Call, Put};
use vega_domain::{ChainSnapshot, Expiry, Instrument, Right, Strategy, Strike};
use vega_testkit::fixtures::{test_chain, uvxy_chain};
use vega_testkit::strategies::{dec_expiry, f1, f2, f4, jan_expiry, leg};

fn strike(text: &str) -> Strike {
    Strike::parse(text).unwrap()
}

fn feb_expiry() -> Expiry {
    Expiry::from_ymd(2027, 2, 19).unwrap()
}

fn condor(long_put: &str, short_put: &str, short_call: &str, long_call: &str) -> Template {
    Template::IronCondor {
        expiry: dec_expiry(),
        long_put: strike(long_put),
        short_put: strike(short_put),
        short_call: strike(short_call),
        long_call: strike(long_call),
    }
}

fn back_ratio(short: (Expiry, &str, u32), long: (Expiry, &str, u32)) -> Template {
    Template::CalendarBackRatio {
        right: Call,
        short: RatioLeg {
            expiry: short.0,
            strike: strike(short.1),
            contracts: short.2,
        },
        long: RatioLeg {
            expiry: long.0,
            strike: strike(long.1),
            contracts: long.2,
        },
    }
}

// Check 1

#[test]
fn m0_13_iron_condor_is_f1() {
    let built = condor("90", "95", "105", "110").build(&test_chain().snapshot);
    assert_eq!(built, Ok(f1()));
}

// Check 2

#[test]
fn m0_13_straddle_is_f2() {
    let template = Template::Straddle {
        expiry: dec_expiry(),
        strike: strike("100"),
        direction: Direction::Long,
    };
    assert_eq!(template.build(&test_chain().snapshot), Ok(f2()));

    let short = Template::Straddle {
        expiry: dec_expiry(),
        strike: strike("100"),
        direction: Direction::Short,
    };
    let expected = Strategy::new([
        leg("TEST", dec_expiry(), "100", Call, -1),
        leg("TEST", dec_expiry(), "100", Put, -1),
    ])
    .unwrap();
    assert_eq!(short.build(&test_chain().snapshot), Ok(expected));
}

// Check 3

#[test]
fn m0_13_calendar_back_ratio_is_f4() {
    let template = back_ratio((dec_expiry(), "25", 2), (jan_expiry(), "30", 3));
    let built = template.build(&uvxy_chain().snapshot).unwrap();
    assert_eq!(built, f4());
    assert_eq!(built.ratio(), vec![-2, 3]);
}

#[test]
fn m0_13_other_shapes() {
    let test = test_chain().snapshot;
    let strangle = Template::Strangle {
        expiry: dec_expiry(),
        put: strike("95"),
        call: strike("105"),
        direction: Direction::Short,
    };
    let expected = Strategy::new([
        leg("TEST", dec_expiry(), "95", Put, -1),
        leg("TEST", dec_expiry(), "105", Call, -1),
    ])
    .unwrap();
    assert_eq!(strangle.build(&test), Ok(expected));

    let bear_put = Template::Vertical {
        expiry: dec_expiry(),
        right: Put,
        long: strike("100"),
        short: strike("90"),
    };
    let expected = Strategy::new([
        leg("TEST", dec_expiry(), "100", Put, 1),
        leg("TEST", dec_expiry(), "90", Put, -1),
    ])
    .unwrap();
    assert_eq!(bear_put.build(&test), Ok(expected));

    let calendar = Template::Calendar {
        right: Put,
        strike: strike("23"),
        short_expiry: dec_expiry(),
        long_expiry: jan_expiry(),
    };
    let expected = Strategy::new([
        leg("UVXY", dec_expiry(), "23", Put, -1),
        leg("UVXY", jan_expiry(), "23", Put, 1),
    ])
    .unwrap();
    assert_eq!(calendar.build(&uvxy_chain().snapshot), Ok(expected));

    // An iron butterfly: both short strikes at the money.
    let butterfly = condor("90", "100", "100", "110").build(&test).unwrap();
    assert_eq!(butterfly.legs().len(), 4);
}

// Check 4

#[test]
fn m0_13_missing_strike() {
    let built = condor("90", "95", "105", "125").build(&test_chain().snapshot);
    assert_eq!(
        built,
        Err(TemplateError::NoSuchContract {
            expiry: dec_expiry(),
            strike: strike("125"),
            right: Call,
        })
    );

    let missing_expiry = back_ratio((dec_expiry(), "25", 2), (feb_expiry(), "30", 3));
    assert_eq!(
        missing_expiry.build(&uvxy_chain().snapshot),
        Err(TemplateError::NoSuchContract {
            expiry: feb_expiry(),
            strike: strike("30"),
            right: Call,
        })
    );
}

// Check 5

#[test]
fn m0_13_invalid_wings() {
    let chain = test_chain().snapshot;
    for bad in [
        condor("95", "95", "105", "110"),
        condor("100", "95", "105", "110"),
        condor("90", "95", "110", "110"),
        condor("90", "106", "105", "110"),
    ] {
        assert_eq!(
            bad.build(&chain),
            Err(TemplateError::InvalidWings),
            "{bad:?}"
        );
    }
    // The shape is judged before the chain: 200 is not listed either.
    assert_eq!(
        condor("200", "95", "105", "110").build(&chain),
        Err(TemplateError::InvalidWings)
    );

    let crossed_strangle = Template::Strangle {
        expiry: dec_expiry(),
        put: strike("105"),
        call: strike("95"),
        direction: Direction::Long,
    };
    assert_eq!(
        crossed_strangle.build(&chain),
        Err(TemplateError::InvalidWings)
    );
    let flat_vertical = Template::Vertical {
        expiry: dec_expiry(),
        right: Call,
        long: strike("100"),
        short: strike("100"),
    };
    assert_eq!(
        flat_vertical.build(&chain),
        Err(TemplateError::InvalidWings)
    );
}

// Check 6

#[test]
fn m0_13_expiry_order() {
    let chain = uvxy_chain().snapshot;
    let reversed = back_ratio((jan_expiry(), "25", 2), (dec_expiry(), "30", 3));
    assert_eq!(reversed.build(&chain), Err(TemplateError::ExpiryOrder));
    let same = back_ratio((dec_expiry(), "25", 2), (dec_expiry(), "30", 3));
    assert_eq!(same.build(&chain), Err(TemplateError::ExpiryOrder));

    let calendar = Template::Calendar {
        right: Call,
        strike: strike("25"),
        short_expiry: jan_expiry(),
        long_expiry: dec_expiry(),
    };
    assert_eq!(calendar.build(&chain), Err(TemplateError::ExpiryOrder));
}

#[test]
fn m0_13_back_ratio_needs_more_long_than_short() {
    let chain = uvxy_chain().snapshot;
    for (short, long) in [(3, 3), (3, 2), (0, 3), (u32::MAX - 1, u32::MAX)] {
        let template = back_ratio((dec_expiry(), "25", short), (jan_expiry(), "30", long));
        assert_eq!(
            template.build(&chain),
            Err(TemplateError::InvalidRatio),
            "{short}:{long}"
        );
    }
}

// Check 7

/// Strikes from 5 to 55: some listed on F3 (10 to 50), some not.
fn any_strike() -> impl Generator<Value = Strike> {
    (1..=11u32).prop_map(|i| Strike::new((i * 5).into()).unwrap())
}

fn any_expiry() -> impl Generator<Value = Expiry> {
    prop_oneof![Just(dec_expiry()), Just(jan_expiry()), Just(feb_expiry())]
}

fn any_right() -> impl Generator<Value = Right> {
    prop_oneof![Just(Call), Just(Put)]
}

fn any_direction() -> impl Generator<Value = Direction> {
    prop_oneof![Just(Direction::Long), Just(Direction::Short)]
}

fn any_ratio_leg() -> impl Generator<Value = RatioLeg> {
    (any_expiry(), any_strike(), 0..5u32).prop_map(|(expiry, strike, contracts)| RatioLeg {
        expiry,
        strike,
        contracts,
    })
}

fn any_template() -> impl Generator<Value = Template> {
    prop_oneof![
        (
            any_expiry(),
            any_strike(),
            any_strike(),
            any_strike(),
            any_strike()
        )
            .prop_map(|(expiry, long_put, short_put, short_call, long_call)| {
                Template::IronCondor {
                    expiry,
                    long_put,
                    short_put,
                    short_call,
                    long_call,
                }
            }),
        (any_expiry(), any_strike(), any_direction()).prop_map(|(expiry, strike, direction)| {
            Template::Straddle {
                expiry,
                strike,
                direction,
            }
        }),
        (any_expiry(), any_strike(), any_strike(), any_direction()).prop_map(
            |(expiry, put, call, direction)| Template::Strangle {
                expiry,
                put,
                call,
                direction,
            }
        ),
        (any_expiry(), any_right(), any_strike(), any_strike()).prop_map(
            |(expiry, right, long, short)| Template::Vertical {
                expiry,
                right,
                long,
                short,
            }
        ),
        (any_right(), any_strike(), any_expiry(), any_expiry()).prop_map(
            |(right, strike, short_expiry, long_expiry)| Template::Calendar {
                right,
                strike,
                short_expiry,
                long_expiry,
            }
        ),
        (any_right(), any_ratio_leg(), any_ratio_leg())
            .prop_map(|(right, short, long)| Template::CalendarBackRatio { right, short, long }),
    ]
}

/// Whether the shape is valid, judged independently of the code under test,
/// and how many legs it should produce.
fn oracle(template: &Template) -> Result<usize, TemplateError> {
    let wings = |ok: bool, legs: usize| {
        if ok {
            Ok(legs)
        } else {
            Err(TemplateError::InvalidWings)
        }
    };
    match *template {
        Template::IronCondor {
            long_put,
            short_put,
            short_call,
            long_call,
            ..
        } => wings(
            long_put < short_put && short_put <= short_call && short_call < long_call,
            4,
        ),
        Template::Straddle { .. } => Ok(2),
        Template::Strangle { put, call, .. } => wings(put < call, 2),
        Template::Vertical { long, short, .. } => wings(long != short, 2),
        Template::Calendar {
            short_expiry,
            long_expiry,
            ..
        } if long_expiry > short_expiry => Ok(2),
        Template::Calendar { .. } => Err(TemplateError::ExpiryOrder),
        Template::CalendarBackRatio { short, long, .. } if long.expiry <= short.expiry => {
            Err(TemplateError::ExpiryOrder)
        }
        Template::CalendarBackRatio { short, long, .. } => {
            if short.contracts > 0 && long.contracts > short.contracts {
                Ok(2)
            } else {
                Err(TemplateError::InvalidRatio)
            }
        }
    }
}

#[test]
fn m0_13_property_templates_build_valid_strategies() {
    let chain: ChainSnapshot = uvxy_chain().snapshot;
    let built_ok = std::cell::Cell::new(0u32);
    let mut runner = TestRunner::deterministic();
    runner
        .run(&any_template(), |template| {
            let built = template.build(&chain);
            match (oracle(&template), built) {
                (Ok(leg_count), Ok(strategy)) => {
                    built_ok.set(built_ok.get() + 1);
                    prop_assert_eq!(strategy.underlying(), chain.underlying());
                    prop_assert_eq!(strategy.legs().len(), leg_count, "nothing netted away");
                    for leg in strategy.legs() {
                        let Instrument::Option(contract) = &leg.instrument else {
                            return Err(TestCaseError::fail("templates hold options only"));
                        };
                        let listed = chain.get(contract.expiry, contract.strike, contract.right);
                        prop_assert_eq!(listed.map(|row| row.contract), Some(contract));
                        prop_assert!(leg.entry.is_none(), "templates do not price legs");
                    }
                    // Rebuilding from its own legs changes nothing: the
                    // strategy invariants already hold.
                    let rebuilt = Strategy::new(strategy.legs().to_vec()).unwrap();
                    prop_assert_eq!(&rebuilt, &strategy);
                    prop_assert!(strategy.units() >= 1);
                }
                (
                    Ok(_),
                    Err(TemplateError::NoSuchContract {
                        expiry,
                        strike,
                        right,
                    }),
                ) => {
                    prop_assert!(chain.get(expiry, strike, right).is_none());
                }
                (Err(expected), Err(found)) => prop_assert_eq!(found, expected),
                (expected, found) => {
                    return Err(TestCaseError::fail(format!(
                        "{template:?}: expected {expected:?}, built {found:?}"
                    )));
                }
            }
            Ok(())
        })
        .unwrap();
    // The generator must reach the success path often enough to mean something.
    assert!(
        built_ok.get() >= 50,
        "only {} of 256 cases built",
        built_ok.get()
    );
}
