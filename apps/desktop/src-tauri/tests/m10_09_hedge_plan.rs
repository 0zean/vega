//! Plan unit M10-09, the shell's side: the hedge plan as the screen asks
//! for it. Check numbers refer to docs/PLAN.md. The walk itself, with its
//! trades and costs, is `crates/vega-analytics/tests/m10_09_hedge_plan.rs`.

use std::cell::RefCell;

use vega_desktop::codegen::{
    FixedBroker, LIVE_F4_LEGS, StoppedClock, f3_shell, f4_hedge, f4_hedge_plan_request,
    f4_hedge_request, f4_holdings, f4_loose_hedge_plan_request, fixture_as_of, hedge_plan_of,
    live_request,
};
use vega_desktop::commands::{self, Shell};
use vega_desktop::dto::{
    AnalyzeRequest, DynamicsRequest, HedgePlanRequest, HedgePlanView, IpcError, PlanSideView,
};
use vega_desktop::hedging::{hedge, plan, plan_as};
use vega_desktop::payload;
use vega_domain::Environment;

type LiveShell = Shell<StoppedClock, FixedBroker>;

fn block<T>(future: impl Future<Output = T>) -> T {
    tauri::async_runtime::block_on(future)
}

fn offline() -> Shell<StoppedClock> {
    Shell::new(StoppedClock(fixture_as_of()))
}

fn sides(plan: &HedgePlanView) -> [&PlanSideView; 2] {
    [&plan.below, &plan.above]
}

/// The analysis's grid and its curve on the evaluation date, as the screen
/// has them.
fn today_curve<A>(shell: &Shell<StoppedClock, A>, request: &AnalyzeRequest) -> (Vec<f64>, Vec<f64>)
where
    Shell<StoppedClock, A>: Analyses,
{
    let message = shell.analysed(request);
    let (_, curves): (serde_json::Value, Vec<Vec<f64>>) =
        payload::decode_message(&message).expect("the analysis decodes");
    (curves[0].clone(), curves[EVALUATED].clone())
}

/// Where the curve on the evaluation date is among an analysis's curves.
const EVALUATED: usize = 1;

trait Analyses {
    fn analysed(&self, request: &AnalyzeRequest) -> Vec<u8>;
}

impl Analyses for Shell<StoppedClock> {
    fn analysed(&self, request: &AnalyzeRequest) -> Vec<u8> {
        block(commands::analyze(self, request)).expect("the strategy analyses")
    }
}

impl Analyses for LiveShell {
    fn analysed(&self, request: &AnalyzeRequest) -> Vec<u8> {
        block(commands::analyze(self, request)).expect("the strategy analyses")
    }
}

/// The curve at `price`: the cubic through the four grid points around it.
/// The grid is some ten cents apart, and a straight line between two of its
/// points is off by more than a cent where the curve bends.
fn read(grid: &[f64], curve: &[f64], price: f64) -> f64 {
    let after = grid
        .partition_point(|&g| g < price)
        .clamp(2, grid.len() - 2);
    let at = after - 2..after + 2;
    at.clone()
        .map(|i| {
            let weight: f64 = at
                .clone()
                .filter(|&j| j != i)
                .map(|j| (price - grid[j]) / (grid[i] - grid[j]))
                .product();
            weight * curve[i]
        })
        .sum()
}

/// Fails unless `got` is `want`, with numbers within 1e-9 of each other:
/// the file is generated on Windows, and another platform's maths library
/// may differ in the last bit. `bindings --check` holds Windows to the text.
fn assert_same(got: &serde_json::Value, want: &serde_json::Value, at: &str) {
    use serde_json::Value;
    match (got, want) {
        (Value::Number(a), Value::Number(b)) => {
            let (a, b) = (a.as_f64().unwrap(), b.as_f64().unwrap());
            assert!((a - b).abs() <= 1e-9, "{at}: {a} against {b}");
        }
        (Value::Array(a), Value::Array(b)) => {
            assert_eq!(a.len(), b.len(), "{at}: lengths differ");
            for (i, (a, b)) in a.iter().zip(b).enumerate() {
                assert_same(a, b, &format!("{at}/{i}"));
            }
        }
        (Value::Object(a), Value::Object(b)) => {
            let names = |m: &serde_json::Map<String, Value>| m.keys().cloned().collect::<Vec<_>>();
            assert_eq!(names(a), names(b), "{at}: members differ");
            for (name, a) in a {
                assert_same(a, &b[name], &format!("{at}/{name}"));
            }
        }
        _ => assert_eq!(got, want, "{at}"),
    }
}

// Check 1

#[test]
fn m10_09_f4s_first_step_down_is_at_the_strips_lower_trigger() {
    let strip = f4_hedge();
    let plan = hedge_plan_of(&f4_hedge_plan_request());
    let trigger = strip.trigger_below.expect("F4's strip has a lower trigger");
    let first = &plan.below.steps[0];
    assert!((first.price - trigger).abs() <= 1e-6, "{}", first.price);
    assert_eq!(format!("{:.2}", first.price), "13.11");
    // The band and the delta at spot are the strip's own.
    assert_eq!(plan.half_width, strip.half_width);
    assert_eq!(plan.adjusted_delta, strip.adjusted_delta);
    assert_eq!(plan.spot, 23.41);
    assert_eq!(plan.evaluated_on, "2026-11-27");
    // 5.69 shares long there: the nearest whole number sold.
    assert!((first.delta - strip.half_width).abs() <= 1e-6);
    assert_eq!(first.kind, "shares");
    assert_eq!(first.trades.len(), 1);
    assert_eq!(first.trades[0].symbol, "UVXY");
    assert_eq!(
        i64::from(first.trades[0].quantity),
        -(first.delta.round() as i64)
    );
    assert_eq!(first.label, "Sell 6 UVXY");
    // The strip has no upper trigger, and the plan no step up.
    assert_eq!(strip.trigger_above, None);
    assert!(plan.above.steps.is_empty());
    assert_eq!(plan.above.ended, "noCrossing");
}

// Check 2, as the shell reports it

#[test]
fn m10_09_each_share_step_reports_a_delta_within_half_a_share_afterwards() {
    let plan = hedge_plan_of(&f4_loose_hedge_plan_request());
    let mut seen = 0;
    for side in sides(&plan) {
        for step in &side.steps {
            assert_eq!(step.kind, "shares");
            assert!((step.delta.abs() - plan.half_width).abs() <= 1e-6);
            assert!(step.delta_after.abs() <= 0.5, "{}", step.delta_after);
            let shares = f64::from(step.trades[0].quantity);
            assert!((step.delta + shares - step.delta_after).abs() <= 1e-9);
            // Check 6: shares × price × k.
            assert!((step.cost - shares.abs() * step.price * 0.002).abs() <= 1e-12);
            seen += 1;
        }
    }
    // One step down and three up, the band at 12.26 shares.
    assert_eq!((plan.below.steps.len(), plan.above.steps.len()), (1, 3));
    assert_eq!(seen, 4);
    assert_eq!(plan.above.ended, "complete");
    assert_eq!(plan.below.ended, "noCrossing");
}

// Check 4

#[test]
fn m10_09_hard_to_borrow_the_plan_sells_no_shares_short() {
    for request in [f4_hedge_plan_request(), f4_loose_hedge_plan_request()] {
        let shortable = hedge_plan_of(&request);
        let hard = hedge_plan_of(&HedgePlanRequest {
            hard_to_borrow: true,
            ..request
        });
        assert!(hard.hard_to_borrow && !shortable.hard_to_borrow);
        // The first step each way is at the same price, with another trade.
        let band = hard.half_width;
        for (hard, shortable) in sides(&hard).into_iter().zip(sides(&shortable)) {
            assert_eq!(hard.steps.is_empty(), shortable.steps.is_empty());
            let (Some(step), Some(other)) = (hard.steps.first(), shortable.steps.first()) else {
                continue;
            };
            assert_eq!(step.price, other.price);
            assert!(other.trades[0].quantity < 0 && other.kind == "shares");
            assert_ne!(step.kind, "shares");
            assert!(step.trades.iter().all(|t| t.symbol != "UVXY"));
            assert!(step.delta_after.abs() <= band);
            assert!(step.cost > 0.0);
        }
    }
}

// Check 7

#[test]
fn m10_09_a_steps_profit_or_loss_is_the_analysiss_today_curve_less_the_steps_before() {
    let shell = offline();
    let moved = |days: u32, dynamics: DynamicsRequest| {
        let mut request = f4_loose_hedge_plan_request();
        request.analysis.evaluate_days = days;
        request.analysis.model.dynamics = dynamics;
        request
    };
    let mut seen = 0;
    for request in [
        f4_hedge_plan_request(),
        f4_loose_hedge_plan_request(),
        moved(7, DynamicsRequest::StickyStrike),
        moved(0, DynamicsRequest::StickyMoneyness),
        moved(10, DynamicsRequest::SpotVolBeta { beta: -0.4 }),
    ] {
        let (grid, curve) = today_curve(&shell, &request.analysis);
        let plan = plan(&shell, &request).unwrap();
        for side in sides(&plan) {
            let mut spent = 0.0;
            for step in &side.steps {
                let by_curve = read(&grid, &curve, step.price) - spent;
                assert!(
                    (step.pnl - by_curve).abs() <= 0.01,
                    "at {}: {} against {by_curve}",
                    step.price,
                    step.pnl
                );
                spent += step.cost;
                seen += 1;
            }
        }
    }
    assert!(seen >= 12, "{seen}");
}

#[test]
fn m10_09_the_plan_follows_the_analysiss_evaluation_date_and_vol_dynamics() {
    let shell = offline();
    let today = plan(&shell, &f4_loose_hedge_plan_request()).unwrap();
    let mut later = f4_loose_hedge_plan_request();
    later.analysis.evaluate_days = 7;
    let later = plan(&shell, &later).unwrap();
    assert_eq!(later.evaluated_on, "2026-12-04");
    // A week on there is less time to the front expiry and another gamma:
    // another band, and other prices.
    assert_ne!(later.half_width, today.half_width);
    assert_ne!(later.above.steps[0].price, today.above.steps[0].price);

    let mut travelling = f4_loose_hedge_plan_request();
    travelling.analysis.model.dynamics = DynamicsRequest::StickyMoneyness;
    let travelling = plan(&shell, &travelling).unwrap();
    // At spot nothing has moved, so the band is the same; away from it the
    // smile is flat here, so the steps are too.
    assert_eq!(travelling.half_width, today.half_width);

    // A date past the front expiry is refused, as the analysis refuses it.
    let mut past = f4_loose_hedge_plan_request();
    past.analysis.evaluate_days = 400;
    assert!(matches!(plan(&shell, &past), Err(IpcError::Invalid { .. })));
}

// Check 8, through the tightness control's risk aversion

#[test]
fn m10_09_a_looser_band_puts_every_step_no_nearer() {
    let shell = offline();
    let at = |risk_aversion: f64| {
        plan(
            &shell,
            &HedgePlanRequest {
                risk_aversion,
                ..f4_hedge_plan_request()
            },
        )
        .unwrap()
    };
    // F4's delta today, 9.99 shares, is inside each of these bands.
    let plans = [at(1e-4), at(10f64.powf(-4.5)), at(1e-5)];
    for pair in plans.windows(2) {
        let (near, far) = (&pair[0], &pair[1]);
        assert!(far.half_width > near.half_width);
        assert!(near.adjusted_delta.abs() < near.half_width);
        for (near, far) in sides(near).into_iter().zip(sides(far)) {
            assert!(far.steps.len() <= near.steps.len());
            for (a, b) in near.steps.iter().zip(&far.steps) {
                assert!((b.price - 23.41).abs() >= (a.price - 23.41).abs());
            }
        }
    }
}

// Check 9

#[test]
fn m10_09_f4s_plan_is_its_golden() {
    for (request, file) in [
        (
            f4_hedge_plan_request(),
            include_str!("../../../../fixtures/ipc/f4_hedge_plan.json"),
        ),
        (
            f4_loose_hedge_plan_request(),
            include_str!("../../../../fixtures/ipc/f4_loose_hedge_plan.json"),
        ),
    ] {
        let committed: serde_json::Value = serde_json::from_str(file).unwrap();
        let view = plan(&offline(), &request).unwrap();
        assert_same(&serde_json::to_value(&view).unwrap(), &committed, "");
        // It reads back as the view it was written from.
        let read: HedgePlanView = serde_json::from_value(committed).unwrap();
        assert_eq!(read.below.steps.len(), view.below.steps.len());
    }
}

#[test]
fn m10_09_a_newer_request_supersedes_a_plan_being_drawn_up() {
    let shell = offline();
    let request = f4_loose_hedge_plan_request();

    // A second request arrives as the second step is about to be searched for.
    let seen = RefCell::new(Vec::new());
    let stopped = plan_as(&shell, &request, shell.begin_plan(), &|searched| {
        seen.borrow_mut().push(searched);
        if searched == 1 {
            shell.begin_plan();
        }
    });
    assert_eq!(stopped, Err(IpcError::Superseded));
    assert_eq!(*seen.borrow(), vec![0, 1]);

    // One whose number is already old does nothing at all.
    let old = shell.begin_plan();
    shell.begin_plan();
    let seen = RefCell::new(Vec::new());
    let stale = plan_as(&shell, &request, old, &|searched| {
        seen.borrow_mut().push(searched)
    });
    assert_eq!(stale, Err(IpcError::Superseded));
    assert_eq!(*seen.borrow(), vec![0]);

    // Left alone it searches for every step and answers: one down and none
    // after it, three up.
    let seen = RefCell::new(Vec::new());
    let done = plan_as(&shell, &request, shell.begin_plan(), &|searched| {
        seen.borrow_mut().push(searched)
    })
    .unwrap();
    assert_eq!(*seen.borrow(), vec![0, 1, 2, 3, 4]);
    assert_eq!(done, hedge_plan_of(&request));
}

#[test]
fn m10_09_the_plan_is_a_command_of_its_own_off_the_ui_thread() {
    assert!(vega_desktop::bindings::render().contains("hedgePlan: \"hedge_plan\""));
    let lib = include_str!("../src/lib.rs");
    let at = lib
        .find("async fn hedge_plan(")
        .expect("the plan's command");
    // An async command runs on Tauri's runtime, not on the window's thread.
    assert!(lib[..at].trim_end().ends_with("#[tauri::command]"));
    // It takes its number before it waits for anything, so a later request
    // supersedes it from the moment it arrives.
    let body = &lib[at..];
    let taken = body.find("shell.begin_plan()").expect("it takes a number");
    assert!(taken < body.find(".await").expect("it waits for the holdings"));
    assert!(
        lib.contains("            hedge_plan,\n") || lib.contains("            hedge_plan,\r\n")
    );
}

// A proposed position as well as a held one

#[test]
fn m10_09_a_proposed_position_gets_the_plan_a_held_one_does() {
    let request = HedgePlanRequest {
        analysis: live_request(LIVE_F4_LEGS),
        ..f4_loose_hedge_plan_request()
    };
    let proposed_shell = f3_shell(Environment::Paper, Vec::new());
    let held_shell = f3_shell(Environment::Paper, f4_holdings());
    let proposed = plan(&proposed_shell, &request).unwrap();
    let held = plan(&held_shell, &request).unwrap();
    // The explorer offers nothing for a position that is not held; the
    // plan is the same either way.
    assert_eq!(proposed, held);
    assert!(!proposed.below.steps.is_empty() || !proposed.above.steps.is_empty());

    // On the live chain the position is valued on the market model, as its
    // analysis is: the plan's profit and loss is that analysis's curve.
    let (grid, curve) = today_curve(&proposed_shell, &request.analysis);
    for side in sides(&proposed) {
        let mut spent = 0.0;
        for step in &side.steps {
            let by_curve = read(&grid, &curve, step.price) - spent;
            assert!(
                (step.pnl - by_curve).abs() <= 0.01,
                "{} against {by_curve}",
                step.pnl
            );
            spent += step.cost;
        }
    }

    // And the first step each way is at the live strip's trigger.
    let strip = hedge(
        &held_shell,
        &vega_desktop::dto::HedgeRequest {
            risk_aversion: request.risk_aversion,
            ..vega_desktop::codegen::f4_held_hedge_request(&held_shell)
        },
    )
    .unwrap();
    for (side, trigger) in [
        (&held.below, strip.trigger_below),
        (&held.above, strip.trigger_above),
    ] {
        match (side.steps.first(), trigger) {
            (Some(step), Some(trigger)) => assert!((step.price - trigger).abs() <= 1e-6),
            (None, None) => {}
            (step, trigger) => panic!("{step:?} against {trigger:?}"),
        }
    }
}

#[test]
fn m10_09_settings_that_are_not_ones_are_refused() {
    let shell = offline();
    for request in [
        HedgePlanRequest {
            cost: -0.1,
            ..f4_hedge_plan_request()
        },
        HedgePlanRequest {
            risk_aversion: 0.0,
            ..f4_hedge_plan_request()
        },
    ] {
        assert!(matches!(
            plan(&shell, &request),
            Err(IpcError::Invalid { .. })
        ));
    }
    let _ = f4_hedge_request();
}
