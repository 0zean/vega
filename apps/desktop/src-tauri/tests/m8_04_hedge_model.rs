//! Plan unit M8-04, the shell's side: the hedge strip and explorer on the
//! market model. Check numbers refer to docs/PLAN.md. Check 4 is
//! `crates/vega-analytics/tests/m8_04_explorer_drift.rs`, and the asset
//! payload's mapping `crates/vega-alpaca/tests/m8_04_asset.rs`.

use vega_app::ports::AssetRecord;
use vega_desktop::codegen::{
    FixedBroker, LIVE_F4_LEGS, StoppedClock, f3_broker, f3_shell, f3_shell_on, f4_hedge,
    f4_hedge_request, f4_held_hedge_request, f4_holdings, live_request,
};
use vega_desktop::commands::{self, Shell};
use vega_desktop::dto::{HedgeRequest, HedgeView};
use vega_desktop::hedging::{front_expected_move, hedge};
use vega_desktop::payload;
use vega_desktop::trading::refresh_asset;
use vega_domain::{Environment, Symbol};
use vega_testkit::fixtures::uvxy_chain;
use vega_testkit::strategies::dec_expiry;

type LiveShell = Shell<StoppedClock, FixedBroker>;

fn block<T>(future: impl Future<Output = T>) -> T {
    tauri::async_runtime::block_on(future)
}

fn uvxy() -> Symbol {
    Symbol::parse("UVXY").unwrap()
}

/// A shell holding F4 on live F3, on a broker whose record of UVXY is
/// `asset`, with that record read as the app reads it before a hedge.
fn held_shell(asset: Option<AssetRecord>) -> LiveShell {
    let shell = f3_shell_on(
        Environment::Paper,
        FixedBroker {
            asset,
            ..f3_broker(f4_holdings())
        },
    );
    block(refresh_asset(&shell, &uvxy()));
    shell
}

fn strip(shell: &LiveShell) -> HedgeView {
    hedge(shell, &f4_held_hedge_request(shell)).unwrap()
}

/// The candidates that sell the underlying's shares short.
fn short_share_candidates(view: &HedgeView) -> Vec<&str> {
    view.candidates
        .iter()
        .filter(|c| {
            c.trades
                .iter()
                .any(|t| t.symbol == "UVXY" && t.quantity < 0)
        })
        .map(|c| c.kind.as_str())
        .collect()
}

// Check 1

#[test]
fn m8_04_the_live_strips_delta_is_the_analysiss_net_delta() {
    let shell = f3_shell(Environment::Paper, Vec::new());
    let bytes = block(commands::analyze(&shell, &live_request(LIVE_F4_LEGS))).unwrap();
    let (analysis, _): (serde_json::Value, _) = payload::decode_message(&bytes).unwrap();
    let net = analysis["greeks"]["delta"].as_f64().unwrap();

    let view = strip(&shell);
    assert!(
        (view.delta - net).abs() <= 1e-9,
        "strip {} against analysis {net}",
        view.delta
    );
    // And it is the Leisen–Reimer figure, on the model: the analysis says
    // which pricer that was.
    assert_eq!(analysis["assumptions"]["pricer"], "Leisen–Reimer");
}

#[test]
fn m8_04_the_live_strip_no_longer_differs_from_the_analysis_as_it_did() {
    // Before this unit the live strip priced in closed form on one flat
    // vol and read +6.33 where the analysis read +6.26.
    let shell = f3_shell(Environment::Paper, Vec::new());
    let view = strip(&shell);
    assert!((view.delta - 6.2554).abs() < 5e-4, "{}", view.delta);
    assert!((view.delta - 6.3126).abs() > 0.05);
}

// Check 2

#[test]
fn m8_04_the_fixtures_strip_is_unchanged() {
    let view = f4_hedge();
    assert_eq!(format!("{:+.2}", view.delta), "+6.26");
    assert_eq!(format!("{:.2}", view.half_width), "5.69");
    assert!(!view.hard_to_borrow);
    // The offline strip still prices in closed form on the fixture's
    // stated vol, rate and carry: it is the committed file. Numbers are
    // compared within 1e-9, since the file is generated on Windows and
    // another platform's maths library may differ in the last bit;
    // `bindings --check` holds Windows to the exact text.
    let committed: serde_json::Value =
        serde_json::from_str(include_str!("../../../../fixtures/ipc/f4_hedge.json")).unwrap();
    assert_same(&serde_json::to_value(&view).unwrap(), &committed, "");
}

/// Fails unless `got` is `want`, with numbers within 1e-9 of each other.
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

// Check 3

#[test]
fn m8_04_a_hard_to_borrow_underlying_gets_no_candidate_that_sells_shares_short() {
    // The position is long delta, so the share hedge is a short sale.
    let easy = held_shell(Some(AssetRecord {
        shortable: true,
        easy_to_borrow: true,
    }));
    let offered = strip(&easy);
    assert!(!offered.hard_to_borrow);
    assert_eq!(short_share_candidates(&offered), ["shares"]);

    let hard = held_shell(Some(AssetRecord {
        shortable: true,
        easy_to_borrow: false,
    }));
    let view = strip(&hard);
    assert!(view.hard_to_borrow);
    assert_eq!(short_share_candidates(&view), Vec::<&str>::new());
    // Everything else is still offered, in the same order.
    let kinds = |v: &HedgeView| -> Vec<String> {
        v.candidates
            .iter()
            .map(|c| c.kind.clone())
            .filter(|k| k != "shares")
            .collect()
    };
    assert_eq!(kinds(&view), kinds(&offered));
    assert_eq!(view.delta, offered.delta);

    // A stock that cannot be sold short at all is the same.
    let unshortable = held_shell(Some(AssetRecord {
        shortable: false,
        easy_to_borrow: true,
    }));
    assert!(strip(&unshortable).hard_to_borrow);
}

#[test]
fn m8_04_a_broker_with_no_asset_record_leaves_it_to_the_request() {
    let unknown = held_shell(None);
    assert_eq!(unknown.trading().asset(&uvxy()), None);
    let view = strip(&unknown);
    assert!(!view.hard_to_borrow);
    assert_eq!(short_share_candidates(&view), ["shares"]);
    // The request can still say so.
    let said = hedge(
        &unknown,
        &HedgeRequest {
            hard_to_borrow: true,
            ..f4_held_hedge_request(&unknown)
        },
    )
    .unwrap();
    assert!(said.hard_to_borrow);
    assert_eq!(short_share_candidates(&said), Vec::<&str>::new());
}

#[test]
fn m8_04_the_asset_record_is_read_once_a_session() {
    let shell = held_shell(Some(AssetRecord {
        shortable: true,
        easy_to_borrow: false,
    }));
    let read = shell.trading().asset(&uvxy()).unwrap();
    assert!(!read.borrowable());
    // Reading again keeps what was read; another symbol has none.
    block(refresh_asset(&shell, &uvxy()));
    assert_eq!(shell.trading().asset(&uvxy()), Some(read));
    let vxx = Symbol::parse("VXX").unwrap();
    block(refresh_asset(&shell, &vxx));
    assert_eq!(shell.trading().asset(&vxx), None);
}

#[test]
fn m8_04_assignment_into_short_stock_can_fire_when_the_stock_is_hard_to_borrow() {
    // The fixture strip with the flag set: F4's short calls are three
    // weeks from expiry, so the prompt is not due, but the same position
    // on a hard-to-borrow stock inside the warning window is. The prompt's
    // own rule is M5-06's; here the flag reaches it.
    use vega_app::prompts::{EXPIRY_WARNING_DAYS, Lifecycle, Prompt, ShortLeg, prompts};
    let state = |hard_to_borrow: bool| Lifecycle {
        adjusted_delta: 0.0,
        band_half_width: 5.0,
        pnl: 0.0,
        profit_target: None,
        loss_limit: None,
        spot: 23.41,
        expected_move: 3.99,
        front_expiry: Some((dec_expiry(), EXPIRY_WARNING_DAYS)),
        shorts: vec![ShortLeg {
            right: vega_domain::Right::Call,
            strike: 25.0,
            expiry: dec_expiry(),
        }],
        hard_to_borrow,
        vols: Vec::new(),
    };
    assert!(prompts(&state(true)).contains(&Prompt::AssignmentShortStock));
    assert!(!prompts(&state(false)).contains(&Prompt::AssignmentShortStock));
    // Both carry the expiry warning itself.
    assert!(prompts(&state(false)).contains(&Prompt::ExpiryRisk));

    // And the strip passes the broker's word on: the view says so.
    let hard = held_shell(Some(AssetRecord {
        shortable: true,
        easy_to_borrow: false,
    }));
    assert!(strip(&hard).hard_to_borrow);
}

// Check 5

#[test]
fn m8_04_on_f3_the_expiry_prompts_expected_move_is_the_markets_3_99_not_5_61() {
    let chain = uvxy_chain().snapshot;
    let front = dec_expiry();
    let years = front.years_from(chain.as_of());
    let vol = 1.00;
    let lognormal = chain.spot().as_f64() * vol * years.sqrt();
    assert!((lognormal - 5.61).abs() < 0.01, "{lognormal}");
    let used = front_expected_move(&chain, front, vol, years);
    assert!((used - 3.99).abs() < 0.005, "{used}");

    // With the straddle's quotes gone it falls back to the lognormal move.
    let thin = {
        use vega_domain::{ChainEntry, ChainSnapshot};
        let entries: Vec<ChainEntry> = chain
            .slices()
            .iter()
            .flat_map(|s| [s.calls(), s.puts()])
            .flat_map(|side| side.rows())
            .filter(|row| row.contract.expiry != front || row.contract.strike.as_f64() > 30.0)
            .map(|row| ChainEntry {
                contract: row.contract.clone(),
                quote: row.quote,
            })
            .collect();
        ChainSnapshot::new(
            chain.underlying().clone(),
            chain.as_of(),
            chain.spot(),
            entries,
        )
        .unwrap()
    };
    let fallback = front_expected_move(&thin, front, vol, years);
    assert_eq!(fallback, lognormal);
    // The fixture request still hedges, on the market's move.
    assert!(!f4_hedge_request().hard_to_borrow);
}
