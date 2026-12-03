//! Plan unit M1-12: legs added in the chain drawer analysed on the live
//! chain, shell side. Check numbers refer to docs/PLAN.md; the drawer half
//! of check 1 is a Vitest test in `apps/desktop/ui`, and check 4 is M0-17's
//! own tests.

use vega_analytics::baseline::baseline;
use vega_app::analysis::{Entry, analyze};
use vega_desktop::codegen::{LIVE_LEGS, chain_request, live_request, live_shell};
use vega_desktop::commands::{self, STALE_AFTER};
use vega_desktop::dto::{AnalysisSource, AnalysisView, IpcError, LegRequest};
use vega_desktop::payload;
use vega_desktop::rates::RateTable;
use vega_domain::Symbol;

fn uvxy() -> Symbol {
    Symbol::parse("UVXY").unwrap()
}

fn invalid(error: IpcError) -> String {
    match error {
        IpcError::Invalid { message } => message,
        other => panic!("expected an invalid request, got {other:?}"),
    }
}

// Check 1

#[tokio::test]
async fn m1_12_live_legs_are_analysed_at_mid_on_the_chain_last_loaded() {
    let shell = live_shell();
    let chain_view = commands::load_chain(&shell, &chain_request())
        .await
        .unwrap();
    let request = live_request(LIVE_LEGS);
    let bytes = commands::analyze(&shell, &request).await.unwrap();
    let (view, curves): (AnalysisView, Vec<Vec<f64>>) = payload::decode_message(&bytes).unwrap();

    // The same request straight through M0-14's pure function, on the chain
    // the drawer loaded.
    let resolved = commands::resolve(&shell, &request).unwrap();
    let chain = resolved
        .live_chain
        .clone()
        .expect("a live analysis holds its chain");
    assert!(std::sync::Arc::ptr_eq(
        &chain,
        &shell.live().latest(&uvxy()).unwrap()
    ));
    assert_eq!(resolved.request.entry, Entry::Mid);
    let expected = analyze(&resolved.request, &chain, chain.as_of()).unwrap();
    // A live view also says which rate table it used (M8-01); the rest is
    // the analysis as the app layer computes it.
    let mut wanted = AnalysisView::of(&expected, &resolved.request.strategy, &request);
    assert!(view.assumptions.rates.is_some());
    wanted.assumptions.rates = view.assumptions.rates.clone();
    assert_eq!(view, wanted);
    assert_eq!(curves[0], expected.grid);
    assert_eq!(curves[1], expected.evaluated.pnl);

    // Signed quantities on the contracts the symbols name.
    let legs: Vec<(String, i32)> = resolved
        .request
        .strategy
        .legs()
        .iter()
        .map(|leg| match &leg.instrument {
            vega_domain::Instrument::Option(c) => (
                vega_domain::OccSymbol::new(c.underlying.clone(), c.expiry, c.right, c.strike)
                    .unwrap()
                    .to_string(),
                leg.quantity.get(),
            ),
            other => panic!("an option leg, not {other:?}"),
        })
        .collect();
    assert_eq!(
        legs,
        [
            ("UVXY261218C00025000".to_string(), 1),
            ("UVXY261218C00030000".to_string(), -1)
        ]
    );

    // Entered at mid: the 25 call's mid less the 30 call's, per contract.
    let mid = |strike: f64| {
        let row = chain_view.expiries[0]
            .strikes
            .iter()
            .find(|r| r.strike == strike)
            .unwrap();
        let call = row.call.as_ref().unwrap();
        (call.bid + call.ask) / 2.0
    };
    let entry = (mid(25.0) - mid(30.0)) * 100.0;
    assert!(
        (view.entry_cost - entry).abs() < 1e-9,
        "{} vs {entry}",
        view.entry_cost
    );
    assert_eq!(view.spot, chain_view.spot);
    assert_eq!(view.underlying, "UVXY");
    assert_eq!(view.source, request.source);
}

#[tokio::test]
async fn m1_12_a_refresh_moves_the_analysis_to_the_newer_chain() {
    let shell = live_shell();
    commands::load_chain(&shell, &chain_request())
        .await
        .unwrap();
    let first = commands::resolve(&shell, &live_request(LIVE_LEGS)).unwrap();
    commands::load_chain(&shell, &chain_request())
        .await
        .unwrap();
    let second = commands::resolve(&shell, &live_request(LIVE_LEGS)).unwrap();
    let held = shell.live().latest(&uvxy()).unwrap();
    assert!(std::sync::Arc::ptr_eq(
        second.live_chain.as_ref().unwrap(),
        &held
    ));
    assert!(!std::sync::Arc::ptr_eq(
        first.live_chain.as_ref().unwrap(),
        &held
    ));
}

// Check 2

#[tokio::test]
async fn m1_12_assumptions_carry_the_chain_time_and_its_atm_vol() {
    let shell = live_shell();
    let chain_view = commands::load_chain(&shell, &chain_request())
        .await
        .unwrap();
    let bytes = commands::analyze(&shell, &live_request(LIVE_LEGS))
        .await
        .unwrap();
    let (view, _): (AnalysisView, Vec<Vec<f64>>) = payload::decode_message(&bytes).unwrap();

    let chain = shell.live().latest(&uvxy()).unwrap();
    let rates = RateTable::built_in("a test").baseline();
    // Since M8-02 the vol is the market model's surface at the implied
    // forward, the same figure the drawer shows; the first method's vol,
    // from the quotes around an assumed forward, is no longer it.
    let figures = shell.live_baseline(&uvxy(), &chain);
    let dec18 = figures.expiries[0].atm_iv.value().unwrap().vol;
    let first_method = baseline(&chain, rates, STALE_AFTER);
    assert_ne!(dec18, first_method.expiries[0].atm_iv.value().unwrap().vol);
    assert_eq!(view.assumptions.vol, dec18, "Dec 18's ATM IV, exactly");
    assert_eq!(
        Some(dec18),
        chain_view.expiries[0].atm_iv,
        "the vol the drawer shows"
    );
    assert_eq!(view.assumptions.as_of, chain_view.as_of);
    assert_eq!(view.assumptions.rate, rates.rate);
    // Since M2-12 the carry is Dec 18's implied carry, not an assumed zero.
    let market = view
        .assumptions
        .market
        .as_ref()
        .expect("a live market model");
    assert_eq!(view.assumptions.carry_yield, market[0].carry_yield);

    // A put spread on the Jan expiry takes Jan's vol instead.
    let jan = [("UVXY270115P00025000", 1), ("UVXY270115P00020000", -1)];
    let resolved = commands::resolve(&shell, &live_request(&jan)).unwrap();
    assert_eq!(
        resolved.request.market.vol,
        figures.expiries[1].atm_iv.value().unwrap().vol
    );
}

// Check 3

#[tokio::test]
async fn m1_12_an_adjusted_or_missing_leg_is_refused_before_any_analysis() {
    let shell = live_shell();
    commands::load_chain(&shell, &chain_request())
        .await
        .unwrap();
    let cases: [(&[(&str, i32)], &str); 5] = [
        (
            &[("UVXY261218C00025000", 1), ("UVXY1261218C00025000", -1)],
            "UVXY1261218C00025000 is an adjusted series",
        ),
        (
            // Listed, but never quoted, so not in the chain.
            &[("UVXY261218P00035000", 1)],
            "UVXY261218P00035000 is not in the UVXY chain as of",
        ),
        (
            // Quoted, but not listed.
            &[("UVXY270115C00035000", 1)],
            "UVXY270115C00035000 is not in the UVXY chain as of",
        ),
        (&[("SPY261218C00500000", 1)], "is not an option on UVXY"),
        (&[("UVXY261218C00025000", 0)], "UVXY261218C00025000:"),
    ];
    for (legs, reason) in cases {
        let request = live_request(legs);
        let refused = invalid(commands::resolve(&shell, &request).unwrap_err());
        assert!(
            refused.contains(reason),
            "{refused:?} should say {reason:?}"
        );
        let analysed = commands::analyze(&shell, &request).await.unwrap_err();
        assert_eq!(
            invalid(analysed),
            refused,
            "analyze refuses with the same reason"
        );
    }
}

#[tokio::test]
async fn m1_12_live_legs_need_a_loaded_chain_and_an_atm_vol() {
    let shell = live_shell();
    let before = commands::resolve(&shell, &live_request(LIVE_LEGS)).unwrap_err();
    assert!(
        matches!(&before, IpcError::Data { message } if message.contains("no live chain is loaded for UVXY")),
        "{before:?}"
    );

    commands::load_chain(&shell, &chain_request())
        .await
        .unwrap();
    // Legs on more than one expiry were refused here until M2-12.
    let empty = invalid(commands::resolve(&shell, &live_request(&[])).unwrap_err());
    assert!(empty.contains("no legs"), "{empty}");
}

#[test]
fn m1_12_live_requests_cross_as_tagged_json() {
    let request = live_request(&[("UVXY261218C00025000", -2)]);
    assert_eq!(
        serde_json::to_value(&request).unwrap(),
        serde_json::json!({
            "source": {
                "kind": "live",
                "underlying": "UVXY",
                "legs": [{ "symbol": "UVXY261218C00025000", "quantity": -2 }],
            },
            "evaluateDays": 0,
            "model": { "dynamics": { "kind": "stickyStrike" }, "bandPoints": 15.0, "distribution": "l0" },
        })
    );
    assert_eq!(
        request.source,
        AnalysisSource::Live {
            underlying: "UVXY".into(),
            legs: vec![LegRequest {
                symbol: "UVXY261218C00025000".into(),
                quantity: -2,
                entry: None,
            }],
        }
    );
}
