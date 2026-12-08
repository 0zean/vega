//! Plan unit M10-09: the hedge plan. Check numbers refer to docs/PLAN.md.
//! The shell's side, on the analysis's own curve and against the golden in
//! `fixtures/ipc`, is `apps/desktop/src-tauri/tests/m10_09_hedge_plan.rs`.

use std::str::FromStr;

use vega_analytics::adjusted_delta::{Scaling, SpotVol, adjusted_delta};
use vega_analytics::adjustments::{Kind, RiskModel, apply};
use vega_analytics::band::{BandInputs, TriggerGrid, half_width, triggers};
use vega_analytics::dynamics::{StickyStrike, VolFn};
use vega_analytics::forward::CarryCurve;
use vega_analytics::hedge_plan::{
    Ended, HedgePlan, PlanError, PlanInputs, STEPS, Side, plan, ranked_at,
};
use vega_analytics::multi_expiry::{MultiExpiryProfile, SurfaceMarket};
use vega_analytics::pricer::BlackScholes;
use vega_domain::{Decimal, Instrument, Money, NaiveDate, Permissions, Right, Strategy};
use vega_quant::rates::RateCurve;
use vega_testkit::fixtures::{anchors, uvxy_chain};
use vega_testkit::strategies::{dec_expiry, f4, jan_expiry, leg};

const SPOT: f64 = 23.41;
const RATE: f64 = 0.04;
const YEARS: f64 = 21.0 / 365.0;
/// M5-03's k: 20 basis points to trade shares.
const K: f64 = 0.002;

const RESPONSE: SpotVol = SpotVol {
    per_dollar: 0.02,
    scaling: Scaling::TenorScaled,
};

const LEVEL_3: Permissions = Permissions {
    options_level: 3,
    shares_held: 0,
};

fn today() -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 11, 27).unwrap()
}

/// What F4 is entered for in these tests: a $114 debit.
fn entry() -> Money {
    Money::parse("114").unwrap()
}

/// How the plan is asked for here.
#[derive(Clone, Copy)]
struct Ask {
    risk_aversion: f64,
    borrowable: bool,
}

const PLAIN: Ask = Ask {
    risk_aversion: 0.001,
    borrowable: true,
};

const HARD_TO_BORROW: Ask = Ask {
    borrowable: false,
    ..PLAIN
};

/// `body` with the plan's inputs for `position` today on F3's market: flat
/// 1.00 vols, r = 0.04, q = 0, the band M5-03 gives its gamma at spot.
fn with_inputs<R>(position: &Strategy, ask: Ask, body: impl FnOnce(&PlanInputs<'_>) -> R) -> R {
    let rates = RateCurve::flat(RATE).unwrap();
    let vols = VolFn {
        today: today(),
        spot: SPOT,
        vol: |_: f64, _: f64| 1.00,
    };
    let carry = CarryCurve::flat(0.0);
    let market = SurfaceMarket {
        rates: &rates,
        carry: &carry,
        vols: &vols,
        dynamics: &StickyStrike,
    };
    let profile = MultiExpiryProfile::new(position, Money::ZERO, market, BlackScholes).unwrap();
    let gamma = profile.now().greeks_at(SPOT).net.gamma_shares_per_dollar;
    let chain = uvxy_chain().snapshot;
    body(&PlanInputs {
        position,
        entry_cost: entry(),
        chain: &chain,
        evaluate_on: today(),
        response: RESPONSE,
        half_width: half_width(&BandInputs {
            cost: K,
            risk_aversion: ask.risk_aversion,
            spot: SPOT,
            gamma,
            rate: RATE,
            years: YEARS,
        }),
        cost: K,
        borrowable: ask.borrowable,
        permissions: LEVEL_3,
        fill: Decimal::from_str("0.5").unwrap(),
        share_half_spread: Decimal::from_str("0.01").unwrap(),
        risk: RiskModel {
            market,
            horizon: dec_expiry().date(),
            vol: 1.00,
            rate: RATE,
            carry_yield: 0.0,
            years: YEARS,
            seed: anchors().integer("m5_04.seed"),
            paths: anchors().integer("m5_04.paths") as usize,
            level: anchors().number("m5_04.level"),
        },
    })
}

fn drawn(position: &Strategy, ask: Ask) -> HedgePlan {
    with_inputs(position, ask, |inputs| {
        plan(inputs, BlackScholes, &|| true).unwrap()
    })
}

/// A band wide enough that F4's adjusted delta today, 9.99 shares, is
/// inside it: 12.26 shares.
const LOOSE: Ask = Ask {
    risk_aversion: 0.0001,
    ..PLAIN
};

/// Two long Dec 25 straddles: gamma on both sides of spot.
fn straddles(n: i32) -> Strategy {
    Strategy::new([
        leg("UVXY", dec_expiry(), "25", Right::Call, n),
        leg("UVXY", dec_expiry(), "25", Right::Put, n),
    ])
    .unwrap()
}

/// Adjusted delta of `position` today at `price`, from its own profile.
fn delta_at(position: &Strategy, price: f64) -> f64 {
    with_inputs(position, PLAIN, |inputs| {
        let profile =
            MultiExpiryProfile::new(position, Money::ZERO, inputs.risk.market, BlackScholes)
                .unwrap();
        adjusted_delta(&profile.now().greeks_at(price), &RESPONSE).adjusted
    })
}

fn sides(plan: &HedgePlan) -> [&Side; 2] {
    [&plan.below, &plan.above]
}

fn shares_of(trades: &[(Instrument, i64)]) -> Option<i64> {
    match trades {
        [(Instrument::Shares(_), n)] => Some(*n),
        _ => None,
    }
}

// Check 1

#[test]
fn m10_09_f4s_first_step_down_is_at_the_strips_lower_trigger() {
    let position = f4();
    let (h, found) = with_inputs(&position, PLAIN, |inputs| {
        let profile =
            MultiExpiryProfile::new(&position, Money::ZERO, inputs.risk.market, BlackScholes)
                .unwrap();
        let now = profile.now();
        let delta = |s: f64| adjusted_delta(&now.greeks_at(s), &RESPONSE).adjusted;
        (
            inputs.half_width,
            triggers(delta, SPOT, inputs.half_width, &TriggerGrid::around(SPOT)),
        )
    });
    assert!((h - 5.6902).abs() <= 1e-4, "{h}");
    let trigger = found.below.expect("F4 has a lower trigger");

    let plan = drawn(&position, PLAIN);
    let first = &plan.below.steps[0];
    assert!((first.price - trigger).abs() <= 1e-6, "{}", first.price);
    assert!((first.change - (trigger / SPOT - 1.0)).abs() <= 1e-9);
    // The delta there is the band's edge, and the trade the whole number
    // of shares nearest minus it: 5.69 shares long, so six sold.
    assert!((first.delta - h).abs() <= 1e-6, "{}", first.delta);
    assert!((first.delta - delta_at(&position, first.price)).abs() <= 1e-9);
    assert_eq!(first.trade.kind, Kind::Shares);
    assert_eq!(
        shares_of(&first.trade.trades),
        Some(-(first.delta.round() as i64))
    );
    assert_eq!(shares_of(&first.trade.trades), Some(-6));
    assert_eq!(first.trade.label, "Sell 6 UVXY");
}

// Check 2

#[test]
fn m10_09_a_share_step_leaves_delta_within_half_a_share_and_an_option_step_inside_the_band() {
    let mut share_steps = 0;
    let mut option_steps = 0;
    for position in [f4(), straddles(2), straddles(-2)] {
        for ask in [PLAIN, LOOSE, HARD_TO_BORROW] {
            let h = with_inputs(&position, ask, |inputs| inputs.half_width);
            let plan = drawn(&position, ask);
            for side in sides(&plan) {
                // The position as hedged so far.
                let mut held = Some(position.clone());
                for step in &side.steps {
                    let before = held.as_ref().expect("a step needs a position");
                    assert!((delta_at(before, step.price) - step.delta).abs() <= 1e-9);
                    // At the band's edge, on one side or the other.
                    assert!((step.delta.abs() - h).abs() <= 1e-6, "{}", step.delta);
                    held = apply(before, &step.trade.trades);
                    let after = held.as_ref().map_or(0.0, |p| delta_at(p, step.price));
                    assert!((after - step.delta_after).abs() <= 1e-9);
                    if step.trade.kind == Kind::Shares {
                        share_steps += 1;
                        assert!(after.abs() <= 0.5, "{after}");
                    } else {
                        option_steps += 1;
                        assert!(after.abs() <= h, "{after} against ±{h}");
                    }
                }
            }
        }
    }
    assert!(
        share_steps > 10 && option_steps > 3,
        "{share_steps}, {option_steps}"
    );
}

// Check 3

#[test]
fn m10_09_steps_move_strictly_away_from_spot_and_there_are_at_most_three() {
    for position in [f4(), straddles(2), straddles(-2)] {
        for ask in [PLAIN, LOOSE, HARD_TO_BORROW] {
            let plan = drawn(&position, ask);
            for (side, sign) in [(&plan.below, -1.0), (&plan.above, 1.0)] {
                assert!(side.steps.len() <= STEPS);
                let mut last = SPOT;
                for step in &side.steps {
                    assert!(
                        (step.price - last) * sign > 0.0,
                        "{} after {last}",
                        step.price
                    );
                    assert!((step.change - (step.price / SPOT - 1.0)).abs() <= 1e-12);
                    last = step.price;
                }
                assert_eq!(side.steps.len() == STEPS, side.ended == Ended::Complete);
            }
        }
    }
    // Two straddles cross the band three times each way.
    let both = drawn(&straddles(2), PLAIN);
    assert_eq!(both.below.steps.len(), 3);
    assert_eq!(both.above.steps.len(), 3);
}

#[test]
fn m10_09_a_side_on_which_delta_never_reaches_the_band_has_no_steps_and_says_so() {
    // F4's adjusted delta, 9.99 shares today, stays above the 5.69-share
    // band at every price above spot (M5-03): there is no upper trigger.
    let plan = drawn(&f4(), PLAIN);
    assert!(plan.above.steps.is_empty());
    assert_eq!(plan.above.ended, Ended::NoCrossing);
    for i in 0..=200 {
        let s = SPOT * (1.0 + 0.5 * f64::from(i) / 200.0);
        assert!(delta_at(&f4(), s) > 5.6903, "at {s}");
    }
    // Below spot it meets the band once and, six shares sold, not again.
    assert_eq!(plan.below.steps.len(), 1);
    assert_eq!(plan.below.ended, Ended::NoCrossing);
}

// Check 4

#[test]
fn m10_09_hard_to_borrow_no_step_sells_shares_short() {
    let mut option_steps = 0;
    for position in [f4(), straddles(2), straddles(-2)] {
        let plan = drawn(&position, HARD_TO_BORROW);
        let shortable = drawn(&position, PLAIN);
        for (side, other) in sides(&plan).into_iter().zip(sides(&shortable)) {
            let mut held = Some(position.clone());
            let mut shares = 0i64;
            for (i, step) in side.steps.iter().enumerate() {
                let before = held.clone().unwrap();
                if let Some(n) = shares_of(&step.trade.trades) {
                    shares += n;
                    assert!(shares >= 0, "{}: short {shares} shares", step.trade.label);
                } else {
                    option_steps += 1;
                    assert!(
                        step.trade
                            .trades
                            .iter()
                            .all(|(i, _)| matches!(i, Instrument::Option(_)))
                    );
                    // Where shares could be borrowed, this step sold them.
                    if i == 0 {
                        assert!(shares_of(&other.steps[0].trade.trades).unwrap() < 0);
                        assert!((other.steps[0].price - step.price).abs() <= 1e-9);
                    }
                    // It is the candidate M5-04 ranks first at that price
                    // among those that leave delta inside the band.
                    let (h, ranked) = with_inputs(&position, HARD_TO_BORROW, |inputs| {
                        let ranked =
                            ranked_at(inputs, BlackScholes, &before, step.price, step.delta)
                                .unwrap();
                        (inputs.half_width, ranked)
                    });
                    assert!(ranked.iter().all(|s| s.candidate.kind != Kind::Shares));
                    assert!(
                        ranked
                            .windows(2)
                            .all(|w| w[0].per_dollar >= w[1].per_dollar)
                    );
                    let first = ranked
                        .iter()
                        .find(|s| {
                            let after = s.candidate.result.as_ref();
                            after.map_or(0.0, |p| delta_at(p, step.price)).abs() <= h
                        })
                        .expect("a candidate inside the band");
                    assert_eq!(step.trade.label, first.candidate.label);
                    assert_eq!(step.trade.trades, first.candidate.trades);
                    assert_eq!(step.trade.kind, first.candidate.kind);
                }
                held = apply(&before, &step.trade.trades);
            }
        }
    }
    assert!(option_steps >= 3, "{option_steps}");
}

#[test]
fn m10_09_hard_to_borrow_a_step_that_buys_shares_is_still_offered() {
    // Short straddles get shorter delta as the price rises: shares bought.
    let position = straddles(-2);
    let plan = drawn(&position, HARD_TO_BORROW);
    assert_eq!(plan.above, drawn(&position, PLAIN).above);
    assert_eq!(plan.above.steps.len(), 3);
    for step in &plan.above.steps {
        assert_eq!(step.trade.kind, Kind::Shares);
        assert!(
            shares_of(&step.trade.trades).unwrap() > 0,
            "{}",
            step.trade.label
        );
        assert!(step.trade.label.starts_with("Buy "));
    }
    // Long straddles buy on the way down and may sell those back, never more.
    let long = drawn(&straddles(2), HARD_TO_BORROW);
    assert_eq!(long.below, drawn(&straddles(2), PLAIN).below);
    assert_eq!(long.below.steps[0].trade.label, "Buy 38 UVXY");
}

// Check 5

#[test]
fn m10_09_a_position_with_no_gamma_has_no_steps() {
    // A call bought and the same put sold: 100 deltas at every price.
    let synthetic = Strategy::new([
        leg("UVXY", dec_expiry(), "25", Right::Call, 1),
        leg("UVXY", dec_expiry(), "25", Right::Put, -1),
    ])
    .unwrap();
    let h = with_inputs(&synthetic, PLAIN, |inputs| inputs.half_width);
    assert!(h < 1e-6, "{h}");
    let plan = drawn(&synthetic, PLAIN);
    for side in sides(&plan) {
        assert!(side.steps.is_empty());
        assert_eq!(side.ended, Ended::NoGamma);
    }
}

// Check 6

#[test]
fn m10_09_a_share_step_costs_shares_times_price_times_k() {
    let plan = drawn(&straddles(2), PLAIN);
    let mut seen = 0;
    for side in sides(&plan) {
        for step in &side.steps {
            let shares = shares_of(&step.trade.trades).unwrap();
            let by_hand = shares.abs() as f64 * step.price * K;
            assert!((step.cost - by_hand).abs() <= 1e-12, "{}", step.cost);
            seen += 1;
        }
    }
    assert_eq!(seen, 6);
    // 38 shares at 22.1985 at 20 basis points.
    assert!((plan.below.steps[0].cost - 1.6871).abs() <= 1e-4);
}

#[test]
fn m10_09_an_option_step_costs_what_m5_04_gives_its_candidate() {
    let position = straddles(2);
    let plan = drawn(&position, HARD_TO_BORROW);
    let step = &plan.above.steps[0];
    assert_ne!(step.trade.kind, Kind::Shares);
    let ranked = with_inputs(&position, HARD_TO_BORROW, |inputs| {
        ranked_at(inputs, BlackScholes, &position, step.price, step.delta).unwrap()
    });
    let candidate = &ranked
        .iter()
        .find(|s| s.candidate.label == step.trade.label)
        .expect("the step's candidate")
        .candidate;
    let friction: f64 = candidate.friction.try_into().unwrap();
    assert_eq!(step.cost, friction);
    assert!(friction > 0.0);
    // Half of the half-spread of what it trades, by hand from the chain.
    let chain = uvxy_chain().snapshot;
    let by_hand: f64 = step
        .trade
        .trades
        .iter()
        .map(|(instrument, n)| {
            let Instrument::Option(c) = instrument else {
                panic!("an option step trades options");
            };
            let quote = &chain.get(c.expiry, c.strike, c.right).unwrap().quote;
            let half: f64 = ((quote.ask().value() - quote.bid().value()) / Decimal::TWO)
                .try_into()
                .unwrap();
            n.abs() as f64 * 100.0 * 0.5 * half
        })
        .sum();
    assert!(
        (step.cost - by_hand).abs() <= 1e-9,
        "{} against {by_hand}",
        step.cost
    );
}

// Check 7

#[test]
fn m10_09_a_steps_profit_or_loss_is_the_positions_own_less_the_steps_before() {
    let mut seen = 0;
    for position in [f4(), straddles(2)] {
        for ask in [PLAIN, LOOSE, HARD_TO_BORROW] {
            let plan = drawn(&position, ask);
            let today_curve = |price: f64| {
                with_inputs(&position, ask, |inputs| {
                    MultiExpiryProfile::new(&position, entry(), inputs.risk.market, BlackScholes)
                        .unwrap()
                        .now()
                        .pnl_at(price)
                })
            };
            for side in sides(&plan) {
                let mut spent = 0.0;
                for step in &side.steps {
                    let by_hand = today_curve(step.price) - spent;
                    assert!(
                        (step.pnl - by_hand).abs() <= 0.01,
                        "{} against {by_hand}",
                        step.pnl
                    );
                    spent += step.cost;
                    seen += 1;
                }
            }
        }
    }
    assert!(seen > 15, "{seen}");
}

// Check 8

#[test]
fn m10_09_a_wider_band_puts_every_step_no_nearer_to_spot() {
    // Each pair is a band and a wider one, the position's delta today
    // inside both.
    let wider = |ask: Ask, by: f64| Ask {
        risk_aversion: ask.risk_aversion / by,
        ..ask
    };
    let mut compared = 0;
    for (position, ask) in [(f4(), LOOSE), (straddles(2), PLAIN), (straddles(-2), PLAIN)] {
        for by in [1.5, 3.0, 10.0] {
            let (narrow_h, wide_h) = (
                with_inputs(&position, ask, |i| i.half_width),
                with_inputs(&position, wider(ask, by), |i| i.half_width),
            );
            assert!(wide_h > narrow_h);
            assert!(delta_at(&position, SPOT).abs() < narrow_h);
            let narrow = drawn(&position, ask);
            let wide = drawn(&position, wider(ask, by));
            for (near, far) in sides(&narrow).into_iter().zip(sides(&wide)) {
                // A step the wider band still has is at least as far out.
                assert!(far.steps.len() <= near.steps.len());
                for (a, b) in near.steps.iter().zip(&far.steps) {
                    assert!(
                        (b.price - SPOT).abs() >= (a.price - SPOT).abs(),
                        "{} against {}",
                        b.price,
                        a.price
                    );
                    compared += 1;
                }
            }
        }
    }
    assert!(compared > 10, "{compared}");
}

// Check 9, the engine's part

#[test]
fn m10_09_a_plan_told_to_stop_stops_before_its_next_step() {
    let position = straddles(2);
    let asked = std::cell::Cell::new(0);
    let stopped = with_inputs(&position, PLAIN, |inputs| {
        plan(inputs, BlackScholes, &|| {
            asked.set(asked.get() + 1);
            asked.get() <= 2
        })
    });
    assert_eq!(stopped, Err(PlanError::Stopped));
    // Two steps were searched for, and the third was not.
    assert_eq!(asked.get(), 3);
    // The same plan twice is the same plan.
    assert_eq!(drawn(&position, PLAIN), drawn(&position, PLAIN));
}

#[test]
fn m10_09_the_plan_is_drawn_up_on_the_evaluation_date() {
    // A week on, the same prices are a different delta: the steps move.
    let position = straddles(2);
    let later = with_inputs(&position, PLAIN, |inputs| {
        let on = today() + vega_domain::TimeDelta::days(7);
        let moved = PlanInputs {
            evaluate_on: on,
            ..inputs.clone()
        };
        let plan = plan(&moved, BlackScholes, &|| true).unwrap();
        let profile =
            MultiExpiryProfile::new(&position, Money::ZERO, inputs.risk.market, BlackScholes)
                .unwrap();
        let at = profile.at(on).unwrap();
        for side in sides(&plan) {
            let first = &side.steps[0];
            let delta = adjusted_delta(&at.greeks_at(first.price), &RESPONSE).adjusted;
            assert!((delta - first.delta).abs() <= 1e-9);
            assert!((delta.abs() - inputs.half_width).abs() <= 1e-6);
        }
        plan
    });
    let now = drawn(&position, PLAIN);
    assert!((later.below.steps[0].price - now.below.steps[0].price).abs() > 0.05);
    let _ = jan_expiry();
}
