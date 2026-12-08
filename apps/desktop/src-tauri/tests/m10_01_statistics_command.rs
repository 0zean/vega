//! Plan unit M10-01, the shell's side: the `statistics` command. Check
//! numbers refer to docs/PLAN.md. The figures themselves are tested in
//! `crates/vega-app/tests/m10_01_statistics.rs`; the stats column in
//! `apps/desktop/ui/tests/statistics.test.tsx`.

use std::time::Instant;

use vega_app::statistics::{LOW_EFFECTIVE_SAMPLE, PATHS};
use vega_desktop::codegen::{
    LIVE_F4_LEGS, chain_request, fixture_request, fixture_shell, live_request, live_shell, request,
    statistics_of,
};
use vega_desktop::commands;
use vega_desktop::dto::{
    AnalysisView, DistributionKey, IpcError, P50View, StatisticsRequest, StatisticsView,
    WeightedView,
};
use vega_desktop::payload;

fn block<T>(future: impl Future<Output = T>) -> T {
    tauri::async_runtime::block_on(future)
}

fn asked(analysis: vega_desktop::dto::AnalyzeRequest) -> StatisticsRequest {
    StatisticsRequest {
        analysis,
        target: None,
        limit: None,
    }
}

// Checks 1, 2 and 5, as they cross to the screen

#[test]
fn m10_01_f1s_statistics_cross_as_the_stats_column_reads_them() {
    let view = statistics_of("iron_condor", None);
    assert_eq!(view.distribution, DistributionKey::L0);
    assert_eq!((view.paths as usize, view.days), (PATHS, 30));
    assert_eq!(view.clamped, 0);
    let WeightedView::Value {
        pop,
        expected_value,
        cvar,
        touches,
        target,
        ..
    } = &view.weighted
    else {
        panic!("F1 under L0 has its figures: {view:?}");
    };
    assert!((expected_value.value - 47.94).abs() <= 4.0 * expected_value.error);
    assert!((cvar.value + 350.0).abs() < 1e-4);
    assert!((pop.value - 0.743703).abs() <= 4.0 * pop.error);
    let strikes: Vec<f64> = touches.iter().map(|t| t.strike).collect();
    assert_eq!(strikes, [95.0, 105.0]);
    assert_eq!(*target, None);
    assert!(matches!(view.p50, P50View::Value { .. }));

    // The headline POP is the analysis's closed form, not the paths'.
    let bytes = block(commands::analyze(&fixture_shell(), &request("iron_condor"))).unwrap();
    let analysis = payload::decode_message::<AnalysisView>(&bytes).unwrap().0;
    assert!((analysis.pop - 0.743703).abs() < 1e-6);
    assert_ne!(analysis.pop, pop.value);

    // Field names on the wire.
    let json = serde_json::to_value(&view).unwrap();
    assert_eq!(json["weighted"]["kind"], "value");
    assert!(json["weighted"]["expectedValue"]["error"].is_number());
    assert_eq!(json["weighted"]["touches"][0]["right"], "put");
    assert_eq!(json["p50"]["kind"], "value");
    assert!(json["p50"]["medianDays"].is_number());
    assert!(json["effectiveSample"].is_number());
    let back: StatisticsView = serde_json::from_value(json).unwrap();
    assert_eq!(back, view);
}

// Check 4

#[test]
fn m10_01_f2_has_no_p50_until_a_target_is_sent() {
    let view = statistics_of("straddle", None);
    assert_eq!(
        view.p50,
        P50View::Unavailable {
            reason: "unbounded_profit".into()
        }
    );
    let WeightedView::Value { target, .. } = &view.weighted else {
        panic!("F2's other figures stand: {view:?}");
    };
    assert_eq!(*target, None);

    let with = statistics_of("straddle", Some(200.0));
    let WeightedView::Value {
        target: Some(target),
        ..
    } = &with.weighted
    else {
        panic!("a target was sent: {with:?}");
    };
    assert_eq!(target.dollars, 200.0);
    assert!(target.probability.value > 0.0 && target.probability.value < 1.0);
    // Still no P50: a target is not a share of an unlimited profit.
    assert!(matches!(with.p50, P50View::Unavailable { .. }));

    // The request as the screen sends it.
    let read: StatisticsRequest = serde_json::from_value(serde_json::json!({
        "analysis": {
            "source": { "kind": "fixture", "fixture": "test", "preset": "straddle" },
            "evaluateDays": 0,
            "model": { "dynamics": { "kind": "stickyStrike" }, "bandPoints": 15, "distribution": "l0" },
        },
        "target": 200.0,
    }))
    .unwrap();
    assert_eq!(commands::statistics(&fixture_shell(), &read).unwrap(), with);
}

// Check 6

#[test]
fn m10_01_the_distribution_chosen_is_the_one_the_paths_are_weighted_to() {
    let shell = fixture_shell();
    let under = |distribution: DistributionKey| {
        let mut analysis = request("iron_condor");
        analysis.model.distribution = distribution;
        commands::statistics(&shell, &asked(analysis)).unwrap()
    };
    let (l0, l1, l2) = (
        under(DistributionKey::L0),
        under(DistributionKey::L1),
        under(DistributionKey::L2),
    );
    assert!((l0.effective_sample - f64::from(l0.paths)).abs() < 1e-6);
    assert_eq!(l1.distribution, DistributionKey::L1);
    // TEST's chain is flat, so its implied density is all but L0's and the
    // weights all but equal.
    assert!(l1.effective_sample > 0.99 * f64::from(l1.paths));
    assert_ne!(l1.weighted, l0.weighted);
    assert!(matches!(l1.weighted, WeightedView::Value { .. }));
    // Comparable-mode P50 does not move with the distribution.
    assert_eq!(l1.p50, l0.p50);
    assert_eq!(l2.p50, l0.p50);

    // The fixture's synthetic history, as L2: its figures where the
    // effective sample allows, the reason where it does not.
    assert_eq!(l2.distribution, DistributionKey::L2);
    eprintln!(
        "m10_01: TEST under L2, effective sample {:.0} of {}",
        l2.effective_sample, l2.paths
    );
    match &l2.weighted {
        WeightedView::Value { expected_value, .. } => {
            assert!(l2.effective_sample >= 0.1 * f64::from(l2.paths));
            let WeightedView::Value {
                expected_value: base,
                ..
            } = &l0.weighted
            else {
                unreachable!()
            };
            assert_ne!(expected_value.value, base.value);
        }
        WeightedView::Unavailable { reason } => {
            assert!(l2.effective_sample < 0.1 * f64::from(l2.paths));
            assert_eq!(reason, LOW_EFFECTIVE_SAMPLE);
        }
    }
}

#[test]
fn m10_01_uvxy_under_l2_says_whether_its_sample_is_enough() {
    // UVXY's history decays; L0's paths do not. Whichever way it falls,
    // the view says so and never shows figures from a thin sample.
    let mut analysis = fixture_request("uvxy", "calendar_back_ratio");
    analysis.model.distribution = DistributionKey::L2;
    let view = commands::statistics(&fixture_shell(), &asked(analysis)).unwrap();
    eprintln!(
        "m10_01: F4 under L2, effective sample {:.0} of {}: {:?}",
        view.effective_sample, view.paths, view.weighted
    );
    let enough = view.effective_sample >= 0.1 * f64::from(view.paths);
    assert_eq!(matches!(view.weighted, WeightedView::Value { .. }), enough);
    // F4's profit is unlimited above, so it has no P50 either way.
    assert_eq!(
        view.p50,
        P50View::Unavailable {
            reason: "unbounded_profit".into()
        }
    );
}

// What it is refused with

#[test]
fn m10_01_statistics_are_refused_as_the_analysis_would_be() {
    let shell = fixture_shell();
    assert!(matches!(
        commands::statistics(&shell, &asked(fixture_request("nope", "iron_condor"))),
        Err(IpcError::NotFound { .. })
    ));
    assert!(matches!(
        commands::statistics(&shell, &asked(fixture_request("test", "nope"))),
        Err(IpcError::NotFound { .. })
    ));
    // A live strategy before its chain is loaded.
    let Err(IpcError::Data { message }) =
        commands::statistics(&live_shell(), &asked(live_request(LIVE_F4_LEGS)))
    else {
        panic!("no chain is loaded");
    };
    assert!(
        message.contains("no live chain is loaded for UVXY"),
        "{message}"
    );
    let mut nan = asked(request("straddle"));
    nan.target = Some(f64::INFINITY);
    assert!(matches!(
        commands::statistics(&shell, &nan),
        Err(IpcError::Invalid { .. })
    ));
}

// A live chain: priced on its market model, with the American tree. Slow
// unoptimised, so it runs with the release checks.

#[test]
#[ignore = "release-only: run by `cargo xtask verify --full` in release mode"]
fn m10_01_release_a_live_calendar_has_statistics_on_its_market_model() {
    let shell = live_shell();
    block(commands::load_chain(&shell, &chain_request())).unwrap();
    let start = Instant::now();
    let view = commands::statistics(&shell, &asked(live_request(LIVE_F4_LEGS))).unwrap();
    eprintln!(
        "m10_01: live F4 statistics in {:?}, {} lookups clamped",
        start.elapsed(),
        view.clamped
    );
    assert_eq!(view.days, 21);
    let WeightedView::Value {
        expected_value,
        cvar,
        touches,
        ..
    } = &view.weighted
    else {
        panic!("L0 has its figures: {view:?}");
    };
    // Entered at mid on a chain priced near its own model: the expected
    // value is small beside the position's risk.
    assert!(cvar.value < 0.0);
    assert!(expected_value.value.abs() < cvar.value.abs(), "{view:?}");
    assert_eq!(touches.len(), 1);
    assert_eq!(touches[0].strike, 25.0);
    assert!(view.clamped < 100);
}
