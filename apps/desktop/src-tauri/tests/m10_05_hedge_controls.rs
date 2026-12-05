//! Plan unit M10-05, the shell's side: the hedge controls. Check numbers
//! refer to docs/PLAN.md. The screen's side of each check is
//! `apps/desktop/ui/tests/hedge-controls.test.tsx`, and the pieces of the
//! engine are `crates/vega-analytics/tests/m10_05_pieces.rs`.

use std::cell::RefCell;
use std::sync::Arc;

use vega_analytics::adjusted_delta::shrinkage;
use vega_analytics::band::{BandInputs, half_width};
use vega_analytics::baseline::{Baseline, IV_METHOD_MODEL, Rates, baseline};
use vega_desktop::codegen::{
    FixedBroker, StoppedClock, f3_listing, f3_shell, f4_hedge, f4_hedge_request,
    f4_held_hedge_request, f4_holdings, f4_policy, fixture_as_of,
};
use vega_desktop::commands::{STALE_AFTER, Shell};
use vega_desktop::dto::{HedgeRequest, HedgeView, IpcError};
use vega_desktop::hedging::{hedge, policy, policy_watched};
use vega_desktop::store::Archive;
use vega_domain::{
    Bar, ChainEntry, ChainSnapshot, Environment, Quote, Stat, Symbol, TimeDelta, Timestamp,
    market_date,
};
use vega_testkit::bars::{FixedHistory, as_traded};
use vega_testkit::fixtures::{anchors, uvxy_chain};

type LiveShell = Shell<StoppedClock, FixedBroker>;

const F3_RATES: Rates = Rates {
    rate: 0.04,
    carry_yield: 0.0,
};
/// F3's spot, and the last close of the history made for it.
const SPOT: f64 = 23.41;
/// Days of bars in the history.
const BARS: usize = 300;
/// Days of them, the latest, that have a chain in the archive.
const ARCHIVED: usize = 40;
/// The archive's IV30 falls by this much of the log of the close over
/// [`SPOT`]: UVXY's vol comes off as it rises.
const SLOPE: f64 = -0.9;

fn block<T>(future: impl Future<Output = T>) -> T {
    tauri::async_runtime::block_on(future)
}

fn uvxy() -> Symbol {
    Symbol::parse("UVXY").unwrap()
}

/// The five stops of the tight-to-loose control, tightest first.
fn stops() -> [f64; 5] {
    [0, 1, 2, 3, 4].map(|stop| 10f64.powf(-2.0 - f64::from(stop) / 2.0))
}

/// F3 re-dated to `as_of`, every quote stamped then too.
fn f3_at(as_of: Timestamp) -> ChainSnapshot {
    let chain = uvxy_chain().snapshot;
    let entries: Vec<ChainEntry> = chain
        .slices()
        .iter()
        .flat_map(|s| [s.calls(), s.puts()])
        .flat_map(|side| side.rows())
        .map(|row| ChainEntry {
            contract: row.contract.clone(),
            quote: Quote::new(row.quote.bid().value(), row.quote.ask().value(), as_of).unwrap(),
        })
        .collect();
    ChainSnapshot::new(chain.underlying().clone(), as_of, chain.spot(), entries).unwrap()
}

/// UVXY's bars up to the day before F3's.
fn bars() -> Vec<Bar> {
    let today = market_date(f3_listing().as_of);
    as_traded(&uvxy(), today - TimeDelta::days(1), BARS, SPOT, &[])
}

/// A shell holding F4 on live F3 with the bars loaded and, for the latest
/// [`ARCHIVED`] of their days, a chain in the archive whose IV30 follows
/// the close. The directory holds the archive's file.
fn fitted_shell() -> (LiveShell, tempfile::TempDir) {
    let shell = f3_shell(Environment::Paper, f4_holdings());
    let now = f3_listing().as_of;
    let today = market_date(now);
    let bars = bars();

    let dir = tempfile::tempdir().unwrap();
    let mut archive = Archive::open(&dir.path().join("vega.sqlite")).unwrap();
    for bar in &bars[bars.len() - ARCHIVED..] {
        let as_of = now - TimeDelta::days((today - bar.date).num_days());
        assert_eq!(market_date(as_of), bar.date);
        let close: f64 = bar.close.value().try_into().unwrap();
        let chain = f3_at(as_of);
        let figures = Baseline {
            iv30: Stat::Value(1.0 + SLOPE * (close / SPOT).ln()),
            iv_method: IV_METHOD_MODEL,
            ..baseline(&chain, F3_RATES, STALE_AFTER)
        };
        archive.archive(&chain, &figures, F3_RATES).unwrap();
    }
    assert!(shell.attach_archive(archive).is_ok());
    assert!(shell.attach_history(Arc::new(FixedHistory::new(bars, Vec::new()))));
    block(shell.load_history(&uvxy(), today));
    (shell, dir)
}

fn strip(shell: &LiveShell) -> HedgeView {
    hedge(shell, &f4_held_hedge_request(shell)).unwrap()
}

// Check 1

#[test]
fn m10_05_a_fitted_response_moves_the_strips_adjusted_delta() {
    let (shell, _dir) = fitted_shell();
    let view = strip(&shell);
    let fitted = view.spot_vol.expect("a response is fitted");

    // The days fitted and the shrinkage they earn.
    let changes = ARCHIVED - 1;
    assert_eq!(fitted.days as usize, changes);
    assert!((fitted.shrinkage - shrinkage(changes)).abs() <= 1e-12);
    assert!((fitted.beta - fitted.raw * fitted.shrinkage).abs() <= 1e-12);
    // IV30 was made to fall as the close rises, by about SLOPE per unit
    // of relative move.
    assert!(
        (fitted.raw - SLOPE).abs() <= 0.05,
        "raw slope {}",
        fitted.raw
    );
    assert!((fitted.per_dollar - fitted.beta / SPOT).abs() <= 1e-9);

    // The adjusted delta is no longer the Black-Scholes one.
    assert!(
        (view.adjusted_delta - view.delta).abs() > 1e-3,
        "adjusted {} against delta {}",
        view.adjusted_delta,
        view.delta
    );

    // It is the adjusted delta of that response: a shell with nothing to
    // fit, asked with the same figure per dollar, gives the same strip.
    let bare = f3_shell(Environment::Paper, f4_holdings());
    let asked = HedgeRequest {
        spot_vol_per_dollar: fitted.per_dollar,
        ..f4_held_hedge_request(&bare)
    };
    let by_hand = hedge(&bare, &asked).unwrap();
    assert_eq!(by_hand.spot_vol, None);
    assert!((by_hand.delta - view.delta).abs() <= 1e-9);
    assert!(
        (by_hand.adjusted_delta - view.adjusted_delta).abs() <= 1e-9,
        "{} against {}",
        by_hand.adjusted_delta,
        view.adjusted_delta
    );
    // And the request's own figure is not what the fitted strip used.
    let ignored = HedgeRequest {
        spot_vol_per_dollar: 0.5,
        ..f4_held_hedge_request(&shell)
    };
    assert_eq!(
        hedge(&shell, &ignored).unwrap().adjusted_delta,
        view.adjusted_delta
    );
}

#[test]
fn m10_05_nothing_is_fitted_without_an_archive_or_a_history() {
    // The offline fixture, and a live chain with neither.
    assert_eq!(f4_hedge().spot_vol, None);
    let bare = f3_shell(Environment::Paper, f4_holdings());
    assert_eq!(strip(&bare).spot_vol, None);

    // Bars alone are not enough: there is no IV to set them against.
    let today = market_date(f3_listing().as_of);
    assert!(bare.attach_history(Arc::new(FixedHistory::new(bars(), Vec::new()))));
    block(bare.load_history(&uvxy(), today));
    assert_eq!(strip(&bare).spot_vol, None);
}

// Check 2

#[test]
fn m10_05_the_control_runs_from_1e_2_to_1e_4_on_a_log_scale() {
    let stops = stops();
    assert!((stops[0] - 1e-2).abs() <= 1e-15);
    assert!((stops[2] - 1e-3).abs() <= 1e-15);
    assert!((stops[4] - 1e-4).abs() <= 1e-15);
    for pair in stops.windows(2) {
        let ratio = pair[0] / pair[1];
        assert!((ratio - 10f64.sqrt()).abs() <= 1e-12, "{ratio}");
    }
}

#[test]
fn m10_05_the_band_is_m5_03s_formula_at_each_stop() {
    let request = f4_hedge_request();
    let shell = Shell::new(StoppedClock(fixture_as_of()));
    let gamma = anchors().number("f4.greeks_today.gamma_shares_per_dollar");
    let mut last = 0.0;
    for risk_aversion in stops() {
        let view = hedge(
            &shell,
            &HedgeRequest {
                risk_aversion,
                ..request.clone()
            },
        )
        .unwrap();
        let want = half_width(&BandInputs {
            cost: request.cost,
            risk_aversion,
            spot: SPOT,
            gamma,
            rate: 0.04,
            years: 21.0 / 365.0,
        });
        assert!(
            (view.half_width - want).abs() <= 1e-9,
            "γ {risk_aversion}: {} against {want}",
            view.half_width
        );
        // Looser at every stop.
        assert!(view.half_width > last);
        last = view.half_width;
    }
    // The middle stop is the strip as it was before the control.
    let middle = hedge(
        &shell,
        &HedgeRequest {
            risk_aversion: stops()[2],
            ..request
        },
    )
    .unwrap();
    assert!((middle.half_width - f4_hedge().half_width).abs() <= 1e-9);
    assert!((middle.half_width - 5.6902).abs() <= 1e-4);
}

// Check 3

#[test]
fn m10_05_the_scenario_grid_is_m5_01s_golden_for_f4() {
    let a = anchors();
    let grid = f4_hedge().scenarios;
    assert_eq!(grid.spot_moves, a.numbers("m5_01.spot_moves"));
    assert_eq!(grid.iv_shocks, a.numbers("m5_01.iv_shocks"));
    assert!((grid.current - a.number("m5_01.current")).abs() <= 1e-6);
    let spots = a.numbers("m5_01.spots");
    assert_eq!(grid.spots.len(), spots.len());
    for (got, want) in grid.spots.iter().zip(&spots) {
        assert!((got - want).abs() <= 1e-9, "spot {got} vs {want}");
    }
    assert_eq!(grid.values.len(), 3);
    for (row, name) in ["iv_minus_15", "iv_0", "iv_plus_15"].iter().enumerate() {
        let want = a.numbers(&format!("m5_01.values.{name}"));
        assert_eq!(grid.values[row].len(), want.len());
        for (j, (got, want)) in grid.values[row].iter().zip(&want).enumerate() {
            assert!(
                (got - want).abs() <= 1e-6,
                "{name}, spot {}: {got} vs {want}",
                grid.spots[j]
            );
        }
    }
}

// Check 4

#[test]
fn m10_05_the_policy_table_has_five_widths_and_the_widest_is_unhedged() {
    let view = f4_policy();
    let strip = f4_hedge();
    assert!((view.half_width - strip.half_width).abs() <= 1e-9);
    assert!(view.paths >= 1000 && view.steps >= 1);

    // No band, half the band, the band, twice the band, and never.
    let h = view.half_width;
    let widths: Vec<Option<f64>> = view.rows.iter().map(|r| r.half_width).collect();
    assert_eq!(widths.len(), 5);
    for (got, want) in widths.iter().zip([0.0, 0.5 * h, h, 2.0 * h]) {
        assert!((got.unwrap() - want).abs() <= 1e-9, "{got:?} vs {want}");
    }
    assert_eq!(widths[4], None);

    for row in &view.rows {
        assert!(row.mean_cost.is_finite() && row.mean_cost >= 0.0);
        assert!(row.hedged_variance.is_finite() && row.hedged_variance >= 0.0);
    }
    // The widest never trades, so it is the position left alone: exactly.
    let widest = &view.rows[4];
    assert_eq!(widest.hedged_variance, view.unhedged_variance);
    assert_eq!(widest.hedged_mean, view.unhedged_mean);
    assert_eq!(widest.mean_cost, 0.0);
    assert_eq!(widest.trades, 0.0);

    // A wider band trades less and costs less, and hedging at all takes
    // variance off.
    for pair in view.rows.windows(2) {
        assert!(pair[1].trades < pair[0].trades);
        assert!(pair[1].mean_cost < pair[0].mean_cost);
    }
    assert!((view.rows[0].trades - f64::from(view.steps)).abs() <= 1e-9);
    for row in &view.rows[..4] {
        assert!(row.hedged_variance < view.unhedged_variance);
    }

    // The same request gives the same table: the paths are seeded.
    let shell = Shell::new(StoppedClock(fixture_as_of()));
    assert_eq!(policy(&shell, &f4_hedge_request()).unwrap(), view);
}

// Check 5

#[test]
fn m10_05_a_newer_request_supersedes_a_running_simulation() {
    let shell = Shell::new(StoppedClock(fixture_as_of()));
    let request = f4_hedge_request();
    let steps = f4_policy().steps as usize;
    assert!(steps > 3);

    // A second request arrives while the first is on its third step.
    let seen = RefCell::new(Vec::new());
    let stopped = policy_watched(&shell, &request, &|step| {
        seen.borrow_mut().push(step);
        if step == 2 {
            shell.begin_policy();
        }
    });
    assert_eq!(stopped, Err(IpcError::Superseded));
    // It stopped there: no later step was valued.
    assert_eq!(*seen.borrow(), vec![0, 1, 2]);

    // One left alone runs every step, and answers.
    let seen = RefCell::new(Vec::new());
    let done = policy_watched(&shell, &request, &|step| seen.borrow_mut().push(step)).unwrap();
    assert_eq!(*seen.borrow(), (0..=steps).collect::<Vec<_>>());
    assert_eq!(done, f4_policy());
}

#[test]
fn m10_05_the_simulation_is_a_command_of_its_own_off_the_ui_thread() {
    // The strip does not wait for it: the strip's own command simulates
    // nothing, and the binding names the second command.
    assert!(vega_desktop::bindings::render().contains("policy: \"policy\""));
    let lib = include_str!("../src/lib.rs");
    let at = lib.find("async fn policy(").expect("the policy command");
    // An async command runs on Tauri's runtime, not on the window's thread.
    assert!(lib[..at].trim_end().ends_with("#[tauri::command]"));
}
