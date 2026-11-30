//! Plan unit M0-15: Tauri shell and typed IPC, Rust side. Check numbers
//! refer to docs/PLAN.md; check 3's decoding half is a Vitest test in
//! `apps/desktop/ui`, and check 4 is a `verify` step.

use vega_app::analysis::analyze;
use vega_desktop::codegen::{self, fixture_shell, request};
use vega_desktop::commands;
use vega_desktop::dto::{AnalysisView, ExtremeView, IpcError, ScoreboardView};
use vega_desktop::history;
use vega_desktop::payload::{self, PayloadError};

// Check 1

#[tokio::test]
async fn m0_15_handlers_return_the_use_case_results() {
    let shell = fixture_shell();
    for preset in ["iron_condor", "straddle", "strangle", "bull_call"] {
        let request = request(preset);
        let bytes = commands::analyze(&shell, &request).await.unwrap();
        let (view, curves): (AnalysisView, _) = payload::decode_message(&bytes).unwrap();

        // The same request straight through M0-14's pure function.
        let resolved = commands::resolve(&shell, &request).unwrap().request;
        let chain = &shell.fixtures().get("test").unwrap().chain;
        let expected = analyze(&resolved, chain, chain.as_of()).unwrap();
        // A fixture's analysis also carries its scoreboard (M3-13).
        let fixture = shell.fixtures().get("test").unwrap();
        let mut want = AnalysisView::of(&expected, &resolved.strategy, &request);
        want.scoreboard = Some(ScoreboardView::of(
            &history::scoreboard(fixture),
            history::SCORE_HORIZON,
            "synthetic history",
        ));
        assert_eq!(view, want);
        assert_eq!(curves[0], expected.grid, "{preset} grid");
        assert_eq!(
            curves[1], expected.evaluated.pnl,
            "{preset} evaluated curve"
        );
        assert_eq!(curves[2], expected.at_horizon.pnl, "{preset} horizon curve");
        assert_eq!(curves[3], expected.density, "{preset} density");
    }
}

#[tokio::test]
async fn m0_15_iron_condor_reaches_the_ui_with_f1_numbers() {
    let bytes = commands::analyze(&fixture_shell(), &request("iron_condor"))
        .await
        .unwrap();
    let (view, curves): (AnalysisView, Vec<Vec<f64>>) = payload::decode_message(&bytes).unwrap();
    assert_eq!(view.legs.len(), 4);
    assert_eq!(view.entry_cost, -150.0);
    assert_eq!(
        view.max_profit,
        ExtremeView::Bounded {
            amount: 150.0,
            at: 95.0
        }
    );
    assert_eq!(
        view.max_loss,
        ExtremeView::Bounded {
            amount: -350.0,
            at: 0.0
        }
    );
    assert_eq!(view.breakevens, [93.5, 106.5]);
    assert!((view.pop - 0.743703).abs() < 1e-6);
    assert_eq!(view.points, 305);
    assert_eq!(curves.len(), 4);
    assert!(curves.iter().all(|c| c.len() == 305));
    assert_eq!(view.assumptions.pricer, "Black-76");
}

#[tokio::test]
async fn m0_15_evaluation_date_moves_with_the_request() {
    let shell = fixture_shell();
    let mut later = request("straddle");
    later.evaluate_days = 15;
    let bytes = commands::analyze(&shell, &later).await.unwrap();
    let (view, _): (AnalysisView, Vec<Vec<f64>>) = payload::decode_message(&bytes).unwrap();
    assert_eq!(view.evaluated_on, "2026-12-03");
    assert_eq!(view.evaluate_days, 15);

    later.evaluate_days = 31;
    let past_expiry = commands::analyze(&shell, &later).await;
    assert!(
        matches!(past_expiry, Err(IpcError::Invalid { .. })),
        "{past_expiry:?}"
    );
}

#[test]
fn m0_15_load_fixture_lists_presets() {
    let shell = fixture_shell();
    let view = commands::load_fixture(&shell, "test").unwrap();
    assert_eq!(view.underlying, "TEST");
    assert_eq!(view.spot, 100.0);
    assert_eq!(view.as_of, "2026-11-18T21:00:00Z");
    assert_eq!(view.as_of_date, "2026-11-18");
    let ids: Vec<&str> = view.presets.iter().map(|p| p.id.as_str()).collect();
    assert_eq!(ids, ["iron_condor", "straddle", "strangle", "bull_call"]);

    assert_eq!(
        commands::load_fixture(&shell, "nope"),
        Err(IpcError::NotFound {
            name: "nope".into()
        })
    );
}

#[tokio::test]
async fn m0_15_errors_cross_as_tagged_json() {
    let unknown = request("butterfly");
    let error = commands::analyze(&fixture_shell(), &unknown)
        .await
        .unwrap_err();
    assert_eq!(
        serde_json::to_string(&error).unwrap(),
        r#"{"kind":"notFound","name":"butterfly"}"#
    );
    assert_eq!(
        serde_json::to_string(&IpcError::Superseded).unwrap(),
        r#"{"kind":"superseded"}"#
    );
}

// Check 2

#[test]
fn m0_15_bindings_are_current() {
    let stale = codegen::stale();
    assert!(
        !stale.contains(&vega_desktop::bindings::PATH),
        "bindings.ts is out of date; run `cargo xtask bindings`"
    );
}

// Check 3 (encoding half)

#[test]
fn m0_15_f1_curve_payload_is_current() {
    let stale = codegen::stale();
    assert!(
        stale.iter().all(|p| !p.starts_with("fixtures/ipc/")),
        "{:#?} out of date; run `cargo xtask bindings`",
        codegen::stale_details()
    );
}

#[test]
fn m0_15_payload_round_trips_and_rejects_damage() {
    let grid = [1.0, 2.0, 3.0];
    let pnl = [-1.5, 0.0, f64::MAX];
    let block = payload::encode_curves(&[&grid, &pnl]).unwrap();
    assert_eq!(block.len(), 16 + 2 * 3 * 8);
    assert_eq!(
        payload::decode_curves(&block).unwrap(),
        vec![grid.to_vec(), pnl.to_vec()]
    );
    assert_eq!(
        payload::encode_curves(&[&grid, &pnl[..2]]),
        Err(PayloadError::Ragged)
    );
    let empty: [f64; 0] = [];
    let two_empty = payload::encode_curves(&[&empty, &empty]).unwrap();
    assert_eq!(
        payload::decode_curves(&two_empty).unwrap(),
        vec![Vec::<f64>::new(), Vec::new()]
    );

    let mut bad_magic = block.clone();
    bad_magic[0] = b'X';
    assert_eq!(payload::decode_curves(&bad_magic), Err(PayloadError::Magic));
    assert_eq!(
        payload::decode_curves(&block[..block.len() - 1]),
        Err(PayloadError::Truncated)
    );

    // A header whose length is not a multiple of 8 is padded, so the curves
    // stay aligned for `Float64Array`.
    let message = payload::encode_message(&"abc", &[&grid]).unwrap();
    let (header, curves): (String, _) = payload::decode_message(&message).unwrap();
    assert_eq!(header, "abc");
    assert_eq!(curves, vec![grid.to_vec()]);
    let block_start = message.len() - (16 + 3 * 8);
    assert_eq!(block_start % 8, 0);
    assert_eq!(&message[block_start..block_start + 4], payload::CURVE_MAGIC);
}

#[test]
fn m0_15_off_windows_payloads_match_within_the_tolerance() {
    let workspace_root = codegen::workspace_root;
    let fresh = std::fs::read(workspace_root().join("fixtures/ipc/f1_curves.bin")).unwrap();
    let mut curves = payload::decode_curves(&fresh).unwrap();
    // One last-bit change, as another platform's maths library makes.
    curves[1][7] = f64::from_bits(curves[1][7].to_bits() + 1);
    let refs: Vec<&[f64]> = curves.iter().map(Vec::as_slice).collect();
    let nudged = payload::encode_curves(&refs).unwrap();
    let path = "fixtures/ipc/f1_curves.bin";
    assert!(codegen::same_payload(path, &nudged, &fresh, false));
    assert!(
        !codegen::same_payload(path, &nudged, &fresh, true),
        "exact on Windows"
    );
    // A real change is caught either way.
    curves[1][7] += 1e-3;
    let refs: Vec<&[f64]> = curves.iter().map(Vec::as_slice).collect();
    let moved = payload::encode_curves(&refs).unwrap();
    assert!(!codegen::same_payload(path, &moved, &fresh, false));
    // Analysis messages decode and compare too.
    let message = std::fs::read(workspace_root().join("fixtures/ipc/f1_analysis.bin")).unwrap();
    assert!(codegen::same_payload(
        "fixtures/ipc/f1_analysis.bin",
        &message,
        &message,
        false
    ));
    assert!(!codegen::same_payload(
        "fixtures/ipc/f1_analysis.bin",
        &message,
        &fresh,
        false
    ));
}
