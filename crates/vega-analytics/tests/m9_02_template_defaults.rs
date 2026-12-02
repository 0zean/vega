//! Plan unit M9-02, the rules: which expiry and strikes each template
//! takes by default on a chain. The plan's own numbers (checks 1 and 2) are
//! in `apps/desktop/src-tauri/tests/m9_02_templates.rs`, where the σ lines
//! come from each fixture's stated vol; here the lines are given.

use vega_analytics::templates::{
    DefaultError, DefaultExpiries, Direction, RatioLeg, Template, TemplateKind,
};
use vega_domain::Right::{Call, Put};
use vega_domain::{ChainEntry, ChainSnapshot, Expiry, Right, Strike, TimeDelta};
use vega_testkit::fixtures::{test_chain, uvxy_chain};
use vega_testkit::strategies::{dec_expiry, jan_expiry};

fn strike(text: &str) -> Strike {
    Strike::parse(text).unwrap()
}

/// `chain` with only the contracts `keep` passes, read `later` after it was.
fn cut(
    chain: &ChainSnapshot,
    later: TimeDelta,
    keep: impl Fn(Expiry, Right, f64) -> bool,
) -> ChainSnapshot {
    let entries: Vec<ChainEntry> = chain
        .slices()
        .iter()
        .flat_map(|s| [s.calls(), s.puts()])
        .flat_map(|side| side.rows())
        .filter(|row| {
            let c = row.contract;
            keep(c.expiry, c.right, c.strike.as_f64())
        })
        .map(|row| ChainEntry {
            contract: row.contract.clone(),
            quote: row.quote,
        })
        .collect();
    ChainSnapshot::new(
        chain.underlying().clone(),
        chain.as_of() + later,
        chain.spot(),
        entries,
    )
    .unwrap()
}

fn uvxy() -> ChainSnapshot {
    uvxy_chain().snapshot
}

fn default(
    chain: &ChainSnapshot,
    kind: TemplateKind,
    lines: Option<(f64, f64)>,
) -> Result<Template, DefaultError> {
    kind.default_on(chain, DefaultExpiries::of(chain)?, lines)
}

// Expiries

#[test]
fn m9_02_the_default_expiry_is_the_first_at_least_21_days_out() {
    // F3 is read on 27 November: 18 December is exactly 21 days out.
    let chain = uvxy();
    assert_eq!(
        DefaultExpiries::of(&chain),
        Ok(DefaultExpiries {
            front: dec_expiry(),
            back: Some(jan_expiry()),
        })
    );
    // A day later it is 20, so the front is January and nothing is behind it.
    let next_day = cut(&chain, TimeDelta::days(1), |_, _, _| true);
    assert_eq!(
        DefaultExpiries::of(&next_day),
        Ok(DefaultExpiries {
            front: jan_expiry(),
            back: None,
        })
    );
}

#[test]
fn m9_02_with_nothing_21_days_out_the_last_listed_expiry_is_used() {
    let only_dec = cut(&uvxy(), TimeDelta::days(7), |e, _, _| e == dec_expiry());
    assert_eq!(
        DefaultExpiries::of(&only_dec),
        Ok(DefaultExpiries {
            front: dec_expiry(),
            back: None,
        })
    );
}

// Check 3

#[test]
fn m9_02_one_expiry_leaves_both_calendars_without_a_default_and_says_why() {
    let only_dec = cut(&uvxy(), TimeDelta::zero(), |e, _, _| e == dec_expiry());
    for kind in [TemplateKind::Calendar, TemplateKind::CalendarBackRatio] {
        let refused = default(&only_dec, kind, Some((18.0, 29.0))).unwrap_err();
        assert_eq!(
            refused,
            DefaultError::OneExpiry {
                front: dec_expiry()
            }
        );
        assert_eq!(
            refused.to_string(),
            "a calendar needs a later expiry than 2026-12-18, and the chain lists none"
        );
    }
    // The single-expiry shapes are unaffected.
    for kind in [
        TemplateKind::Straddle,
        TemplateKind::Strangle,
        TemplateKind::Vertical,
        TemplateKind::IronCondor,
    ] {
        assert!(
            default(&only_dec, kind, Some((18.0, 29.0))).is_ok(),
            "{kind:?}"
        );
    }
}

// Strikes

#[test]
fn m9_02_of_two_strikes_equally_near_the_lower_is_taken() {
    let chain = test_chain().snapshot;
    // 94.5 and 105.5 sit midway between whole strikes.
    assert_eq!(
        default(&chain, TemplateKind::Strangle, Some((94.5, 105.5))),
        Ok(Template::Strangle {
            expiry: dec_expiry(),
            put: strike("94"),
            call: strike("105"),
            direction: Direction::Short,
        })
    );
}

#[test]
fn m9_02_strikes_that_must_differ_do_even_when_the_lines_would_put_them_together() {
    let chain = test_chain().snapshot;
    // Lines so tight that both sit on the at-the-money strike.
    let tight = Some((100.1, 100.2));
    assert_eq!(
        default(&chain, TemplateKind::Vertical, tight),
        Ok(Template::Vertical {
            expiry: dec_expiry(),
            right: Call,
            long: strike("100"),
            short: strike("101"),
        })
    );
    assert_eq!(
        default(&chain, TemplateKind::Strangle, tight),
        Ok(Template::Strangle {
            expiry: dec_expiry(),
            put: strike("100"),
            call: strike("101"),
            direction: Direction::Short,
        })
    );
    // And each builds.
    for kind in [
        TemplateKind::Vertical,
        TemplateKind::Strangle,
        TemplateKind::IronCondor,
    ] {
        default(&chain, kind, tight).unwrap().build(&chain).unwrap();
    }
}

#[test]
fn m9_02_the_shapes_placed_by_the_sigma_lines_have_no_default_without_them() {
    let chain = uvxy();
    for kind in TemplateKind::ALL {
        let built = default(&chain, kind, None);
        if kind.needs_sigma_lines() {
            assert_eq!(
                built,
                Err(DefaultError::NoSigmaLines {
                    expiry: dec_expiry()
                }),
                "{kind:?}"
            );
        } else {
            assert!(built.is_ok(), "{kind:?}");
        }
    }
}

#[test]
fn m9_02_a_wing_with_no_strike_beyond_its_short_is_refused_not_invented() {
    // Puts only from 20 up: a short put at 20 has nothing below it.
    let chain = cut(&uvxy(), TimeDelta::zero(), |_, right, k| {
        right == Call || k >= 20.0
    });
    assert_eq!(
        default(&chain, TemplateKind::IronCondor, Some((18.0, 29.0))),
        Err(DefaultError::NoStrike {
            expiry: dec_expiry(),
            what: "put below the short put",
        })
    );
    // The strangle needs no wing and takes the nearest put there is.
    assert_eq!(
        default(&chain, TemplateKind::Strangle, Some((18.0, 29.0))),
        Ok(Template::Strangle {
            expiry: dec_expiry(),
            put: strike("20"),
            call: strike("29"),
            direction: Direction::Short,
        })
    );
}

#[test]
fn m9_02_the_back_ratio_takes_the_first_strikes_at_or_above_its_multiples() {
    // Spot 23.41: 1.05 × spot is 24.58 and 1.25 × spot is 29.26.
    assert_eq!(
        default(&uvxy(), TemplateKind::CalendarBackRatio, None),
        Ok(Template::CalendarBackRatio {
            right: Call,
            short: RatioLeg {
                expiry: dec_expiry(),
                strike: strike("25"),
                contracts: 2,
            },
            long: RatioLeg {
                expiry: jan_expiry(),
                strike: strike("30"),
                contracts: 3,
            },
        })
    );
    // With no January call that far up there is none.
    let capped = cut(&uvxy(), TimeDelta::zero(), |e, _, k| {
        e == dec_expiry() || k < 29.0
    });
    assert_eq!(
        default(&capped, TemplateKind::CalendarBackRatio, None),
        Err(DefaultError::NoStrike {
            expiry: jan_expiry(),
            what: "call 25% or more above spot",
        })
    );
}

#[test]
fn m9_02_a_calendar_sits_on_a_strike_both_expiries_list() {
    // January lists no 23 call: the calendar moves to the nearest shared one.
    let chain = cut(&uvxy(), TimeDelta::zero(), |e, right, k| {
        !(e == jan_expiry() && right == Call && k == 23.0)
    });
    let Ok(Template::Calendar { strike: k, .. }) = default(&chain, TemplateKind::Calendar, None)
    else {
        panic!("a calendar has a default here");
    };
    assert_ne!(k, strike("23"));
    assert!((k.as_f64() - 23.41).abs() <= 1.0, "{k}");
    assert!(chain.get(dec_expiry(), k, Call).is_some());
    assert!(chain.get(jan_expiry(), k, Call).is_some());
}

// Every default is a strategy

#[test]
fn m9_02_every_default_builds_wherever_the_lines_fall() {
    for chain in [test_chain().snapshot, uvxy()] {
        let spot = chain.spot().as_f64();
        for step in 0..=40 {
            // Lines from hugging spot to far outside the listed strikes.
            let width = spot * 0.02 * f64::from(step);
            let lines = Some((spot - width, spot + width));
            for kind in TemplateKind::ALL {
                match default(&chain, kind, lines) {
                    Ok(template) => {
                        template.build(&chain).unwrap_or_else(|e| {
                            panic!("{kind:?} at ±{width}: {template:?} does not build: {e}")
                        });
                    }
                    // Only for want of an expiry or a strike, never a shape
                    // the template itself refuses.
                    Err(DefaultError::OneExpiry { .. } | DefaultError::NoStrike { .. }) => {}
                    Err(other) => panic!("{kind:?} at ±{width}: {other}"),
                }
            }
        }
    }
}

#[test]
fn m9_02_ids_and_labels_are_distinct_and_round_trip() {
    for kind in TemplateKind::ALL {
        assert_eq!(TemplateKind::from_id(kind.id()), Some(kind));
        assert!(kind.id().starts_with("template_"));
    }
    assert_eq!(TemplateKind::from_id("iron_condor"), None);
    let mut labels: Vec<&str> = TemplateKind::ALL.iter().map(|k| k.label()).collect();
    labels.dedup();
    assert_eq!(labels.len(), 6);
    let _ = Put;
}
