//! Plan unit M9-03, the shell's side: a fixture's legs once edited, what
//! the screen is told a leg can be edited onto, and the stale flag on a
//! quote. Check numbers refer to docs/PLAN.md; the chips themselves are
//! `apps/desktop/ui/tests/legs.test.tsx`.

use vega_app::analysis::Entry;
use vega_desktop::codegen::{f3_shell, fixture_request, fixture_shell};
use vega_desktop::commands;
use vega_desktop::dto::{
    AnalysisSource, AnalysisView, AnalyzeRequest, ChainRequest, IpcError, LegRequest,
};
use vega_desktop::payload;
use vega_domain::{Environment, Instrument};

fn block<T>(future: impl Future<Output = T>) -> T {
    tauri::async_runtime::block_on(future)
}

/// The UVXY fixture's preset with `legs` in place of its own.
fn edited(legs: &[(&str, i32)]) -> AnalyzeRequest {
    AnalyzeRequest {
        source: AnalysisSource::Fixture {
            fixture: "uvxy".into(),
            preset: "calendar_back_ratio".into(),
            legs: Some(
                legs.iter()
                    .map(|&(symbol, quantity)| LegRequest {
                        symbol: symbol.into(),
                        quantity,
                        entry: None,
                    })
                    .collect(),
            ),
        },
        ..fixture_request("uvxy", "calendar_back_ratio")
    }
}

fn analysed(request: &AnalyzeRequest) -> AnalysisView {
    let bytes = block(commands::analyze(&fixture_shell(), request)).unwrap();
    payload::decode_message::<AnalysisView>(&bytes).unwrap().0
}

fn invalid(result: Result<impl std::fmt::Debug, IpcError>) -> String {
    match result {
        Err(IpcError::Invalid { message }) => message,
        other => panic!("expected a refusal, got {other:?}"),
    }
}

const DEC_25: &str = "UVXY261218C00025000";
const DEC_26: &str = "UVXY261218C00026000";
const JAN_25: &str = "UVXY270115C00025000";
const JAN_30: &str = "UVXY270115C00030000";

// Check 1

#[test]
fn m9_03_f4_with_its_short_strike_moved_up_is_analysed_as_those_legs_at_mid() {
    let request = edited(&[(DEC_26, -2), (JAN_30, 3)]);
    let resolved = commands::resolve(&fixture_shell(), &request)
        .unwrap()
        .request;
    assert_eq!(resolved.entry, Entry::Mid);
    let legs: Vec<(i32, f64, String)> = resolved
        .strategy
        .legs()
        .iter()
        .map(|leg| match &leg.instrument {
            Instrument::Option(c) => (leg.quantity.get(), c.strike.as_f64(), c.expiry.to_string()),
            Instrument::Shares(_) => panic!("no shares"),
        })
        .collect();
    assert_eq!(
        legs,
        [
            (-2, 26.0, "2026-12-18".into()),
            (3, 30.0, "2027-01-15".into())
        ]
    );
    // It is still the fixture's market: its stated parameters and history.
    let own = commands::resolve(
        &fixture_shell(),
        &fixture_request("uvxy", "calendar_back_ratio"),
    )
    .unwrap()
    .request;
    assert_eq!(resolved.market, own.market);
    assert_eq!(resolved.history, own.history);
    // And the preset itself keeps its stated entry.
    assert!(matches!(own.entry, Entry::Cost(_)));

    let view = analysed(&request);
    assert_eq!(view.source, request.source);
    assert_eq!(view.legs.len(), 2);
    assert_eq!(view.legs[0].strike, Some(26.0));
    assert!(view.scoreboard.is_some(), "a fixture keeps its scoreboard");
}

// Check 2

#[test]
fn m9_03_with_both_legs_in_january_the_analysis_has_no_band() {
    // F4 itself has one: its long leg survives the December horizon.
    let f4 = analysed(&fixture_request("uvxy", "calendar_back_ratio"));
    assert!(f4.band_points.is_some());
    assert_eq!(f4.horizon, "2026-12-18");

    let both = analysed(&edited(&[(JAN_25, -2), (JAN_30, 3)]));
    assert_eq!(both.band_points, None);
    assert_eq!(both.horizon, "2027-01-15");
    let expiries: Vec<_> = both
        .legs
        .iter()
        .map(|l| l.expiry.clone().unwrap())
        .collect();
    assert_eq!(expiries, ["2027-01-15", "2027-01-15"]);
}

// Check 5

#[test]
fn m9_03_edited_legs_are_checked_against_the_fixtures_chain() {
    let shell = fixture_shell();
    // A strike the fixture does not list.
    let said = invalid(commands::resolve(
        &shell,
        &edited(&[("UVXY261218C00025500", -2), (JAN_30, 3)]),
    ));
    assert!(
        said.contains("UVXY261218C00025500 is not in the UVXY chain"),
        "{said}"
    );
    // Another underlying's contract.
    let said = invalid(commands::resolve(
        &shell,
        &edited(&[("SPY261218C00500000", 1)]),
    ));
    assert!(said.contains("not an option on UVXY"), "{said}");
    // A zero quantity, and no legs at all.
    assert!(commands::resolve(&shell, &edited(&[(DEC_25, 0)])).is_err());
    assert_eq!(
        invalid(commands::resolve(&shell, &edited(&[]))),
        "there are no legs to analyse"
    );
}

#[test]
fn m9_03_a_fixture_source_without_legs_crosses_as_it_always_did() {
    let plain = fixture_request("uvxy", "calendar_back_ratio").source;
    assert_eq!(
        serde_json::to_value(&plain).unwrap(),
        serde_json::json!({
            "kind": "fixture",
            "fixture": "uvxy",
            "preset": "calendar_back_ratio",
        })
    );
    let read: AnalysisSource = serde_json::from_value(serde_json::json!({
        "kind": "fixture",
        "fixture": "uvxy",
        "preset": "calendar_back_ratio",
    }))
    .unwrap();
    assert_eq!(read, plain);
    // With legs they travel under `legs`, as a live source's do.
    let with = edited(&[(DEC_26, -2)]).source;
    assert_eq!(
        serde_json::to_value(&with).unwrap()["legs"],
        serde_json::json!([{ "symbol": DEC_26, "quantity": -2 }])
    );
}

// Checks 5 and 6: what the screen is told a leg can be edited onto

#[test]
fn m9_03_a_fixture_lists_every_contract_of_its_chain_with_its_quote() {
    let shell = fixture_shell();
    let view = commands::load_fixture(&shell, "uvxy").unwrap();
    let chain = &shell.fixtures().get("uvxy").unwrap().chain;
    let listed: usize = view
        .expiries
        .iter()
        .flat_map(|e| &e.strikes)
        .map(|row| usize::from(row.call.is_some()) + usize::from(row.put.is_some()))
        .sum();
    assert_eq!(listed, chain.len());
    let expiries: Vec<&str> = view.expiries.iter().map(|e| e.expiry.as_str()).collect();
    assert_eq!(expiries, ["2026-12-18", "2027-01-15"]);
    for expiry in &view.expiries {
        let strikes: Vec<f64> = expiry.strikes.iter().map(|r| r.strike).collect();
        assert!(strikes.windows(2).all(|w| w[0] < w[1]), "ascending");
        // The highest strike: there is nothing above it to move a leg to.
        assert_eq!(strikes.last(), Some(&50.0));
    }
    let dec_25 = view.expiries[0]
        .strikes
        .iter()
        .find(|r| r.strike == 25.0)
        .unwrap()
        .call
        .clone()
        .unwrap();
    assert_eq!(dec_25.symbol, DEC_25);
    assert!(dec_25.bid > 0.0 && dec_25.ask > dec_25.bid);
    assert!(!dec_25.stale, "a fixture's quotes are as old as its chain");
}

// Check 8

#[test]
fn m9_03_quotes_as_old_as_their_chain_are_not_stale_and_a_zero_bid_is_sent_as_zero() {
    // The live F3 chain's quotes are all of its as-of: none is stale. No
    // test here builds a chain with an old quote; the chip's side of the
    // flag is tested in the UI from a cell marked stale.
    let shell = f3_shell(Environment::Paper, Vec::new());
    let view = block(commands::load_chain(
        &shell,
        &ChainRequest {
            underlying: "UVXY".into(),
            include_nonstandard: false,
        },
    ))
    .unwrap();
    let cells = || {
        view.expiries
            .iter()
            .flat_map(|e| &e.strikes)
            .flat_map(|row| [row.call.as_ref(), row.put.as_ref()])
            .flatten()
    };
    assert!(cells().count() > 0);
    assert!(cells().all(|c| !c.stale));
    // The fixture's zero-bid puts are there for the screen to flag.
    let offline = commands::load_fixture(&fixture_shell(), "uvxy").unwrap();
    let no_bid = offline.expiries[0].strikes[0].put.clone().unwrap();
    assert_eq!(no_bid.bid, 0.0);
    assert!(no_bid.ask > 0.0);
}
