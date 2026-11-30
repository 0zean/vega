//! Plan unit M2-12: live analysis on the market's own forwards, surface and
//! American pricer, shell side. Check numbers refer to docs/PLAN.md; checks
//! 1, 2 and 4 are `vega-app` tests, check 7 a Vitest test.

use std::sync::Arc;
use std::time::{Duration, Instant};

use vega_desktop::codegen::{
    LIVE_F4_LEGS, chain_request, fixture_request, fixture_shell, live_request, live_shell,
    workspace_root,
};
use vega_desktop::dto::{AnalysisView, ExtremeView};
use vega_desktop::payload;
use vega_desktop::{codegen, commands};
use vega_domain::Symbol;

fn uvxy() -> Symbol {
    Symbol::parse("UVXY").unwrap()
}

fn decode(bytes: &[u8]) -> (AnalysisView, Vec<Vec<f64>>) {
    payload::decode_message(bytes).unwrap()
}

// Check 3

#[tokio::test]
async fn m2_12_f4_shaped_live_legs_analyse_with_a_band() {
    let shell = live_shell();
    commands::load_chain(&shell, &chain_request())
        .await
        .unwrap();
    let bytes = commands::analyze(&shell, &live_request(LIVE_F4_LEGS))
        .await
        .unwrap();
    let (view, curves) = decode(&bytes);
    assert_eq!(view.legs.len(), 2);
    assert_eq!(view.horizon, "2026-12-18");
    assert_eq!(view.assumptions.pricer, "Leisen–Reimer");
    assert_eq!(view.band_points, Some(15.0));
    assert_eq!(
        curves.len(),
        6,
        "grid, three curves and the band's two edges"
    );
    assert!(
        matches!(view.max_loss, ExtremeView::Bounded { .. }),
        "{:?}",
        view.max_loss
    );
    let Some(ExtremeView::ModelDependent { low, high }) = view.max_loss_range else {
        panic!("{:?}", view.max_loss_range);
    };
    assert!(low < high, "{low} to {high}");
    let market = view.assumptions.market.as_ref().unwrap();
    assert_eq!(market.len(), 2);
    eprintln!(
        "m2_12: live F4 max loss {:?}, range {low:.2} to {high:.2}; {market:?}",
        view.max_loss
    );
}

// Check 5

#[tokio::test]
async fn m2_12_offline_analyses_keep_their_stated_parameters() {
    let shell = fixture_shell();
    let f1 = commands::analyze(&shell, &fixture_request("test", "iron_condor"))
        .await
        .unwrap();
    let (view, curves) = decode(&f1);
    assert_eq!(view.assumptions.pricer, "Black-76");
    assert_eq!(view.assumptions.market, None);
    let refs: Vec<&[f64]> = curves.iter().map(Vec::as_slice).collect();
    // Byte for byte where the fixtures are generated (Windows); elsewhere
    // the maths library's last bits differ, so only the shape is checked.
    let committed = std::fs::read(workspace_root().join("fixtures/ipc/f1_curves.bin")).unwrap();
    let ours = payload::encode_curves(&refs).unwrap();
    if codegen::PAYLOADS_CHECKED {
        assert_eq!(ours, committed, "F1's curves, byte for byte");
    } else {
        assert_eq!(ours.len(), committed.len(), "F1's curves, same shape");
    }

    let shell = commands::Shell::new(vega_desktop::codegen::StoppedClock(
        vega_testkit::fixtures::uvxy_chain().snapshot.as_of(),
    ));
    let f4 = commands::analyze(&shell, &fixture_request("uvxy", "calendar_back_ratio"))
        .await
        .unwrap();
    let (view, _) = decode(&f4);
    assert_eq!(view.assumptions.pricer, "Black-76");
    let ExtremeView::Bounded { amount, .. } = view.max_loss else {
        panic!("{:?}", view.max_loss);
    };
    assert!((amount + 148.2773).abs() <= 1e-3, "{amount}");
    let Some(ExtremeView::ModelDependent { low, high }) = view.max_loss_range else {
        panic!("{:?}", view.max_loss_range);
    };
    assert!((low + 294.7306).abs() <= 1e-3 && (high + 113.8538).abs() <= 1e-3);
}

// Check 6

#[tokio::test]
async fn m2_12_the_market_model_is_built_once_per_loaded_chain() {
    let shell = live_shell();
    commands::load_chain(&shell, &chain_request())
        .await
        .unwrap();
    let chain = shell.live().latest(&uvxy()).unwrap();
    let first = shell.market_model(&uvxy(), &chain).unwrap();
    let again = shell.market_model(&uvxy(), &chain).unwrap();
    assert!(
        Arc::ptr_eq(&first, &again),
        "the same chain reuses its model"
    );
    let resolved = commands::resolve(&shell, &live_request(LIVE_F4_LEGS)).unwrap();
    assert!(Arc::ptr_eq(
        resolved.request.market_model.as_ref().unwrap(),
        &first
    ));

    // A refresh is a new chain, so a new model.
    commands::load_chain(&shell, &chain_request())
        .await
        .unwrap();
    let refreshed = shell.live().latest(&uvxy()).unwrap();
    assert!(!Arc::ptr_eq(&chain, &refreshed));
    let rebuilt = shell.market_model(&uvxy(), &refreshed).unwrap();
    assert!(!Arc::ptr_eq(&first, &rebuilt));
}

#[tokio::test]
#[ignore = "release-only speed budget; run by `cargo xtask verify --full`"]
async fn m2_12_budget_live_f4_analysis_under_100ms() {
    let shell = live_shell();
    commands::load_chain(&shell, &chain_request())
        .await
        .unwrap();
    let request = live_request(LIVE_F4_LEGS);
    let started = Instant::now();
    commands::analyze(&shell, &request).await.unwrap();
    eprintln!(
        "m2_12: first analysis, building the model, {:?}",
        started.elapsed()
    );
    let mut times: Vec<Duration> = Vec::with_capacity(21);
    for _ in 0..21 {
        let started = Instant::now();
        commands::analyze(&shell, &request).await.unwrap();
        times.push(started.elapsed());
    }
    times.sort();
    let median = times[times.len() / 2];
    eprintln!("m2_12: live F4 analysis on a built model, median {median:?}");
    assert!(median < Duration::from_millis(100), "{median:?}");
}
