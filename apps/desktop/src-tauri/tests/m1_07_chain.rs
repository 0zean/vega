//! Plan unit M1-07: the shell's `load_chain` command. Check numbers refer to
//! docs/PLAN.md. The UI tests in `chain.test.tsx` read the
//! `fixtures/ipc/chain.json` that `chain_view` generates.

use vega_desktop::codegen::{StoppedClock, chain_view, fixture_broker};
use vega_desktop::commands::{Shell, load_chain};
use vega_desktop::dto::{ChainRequest, IpcError};
use vega_domain::{Environment, Timestamp};

fn clock() -> StoppedClock {
    StoppedClock(Timestamp::from_timestamp(1_795_000_000, 0).unwrap())
}

fn request(underlying: &str, include_nonstandard: bool) -> ChainRequest {
    ChainRequest {
        underlying: underlying.into(),
        include_nonstandard,
    }
}

#[test]
fn m1_07_1_load_chain_serves_expiries_and_strikes_ascending() {
    let view = chain_view();

    assert_eq!(view.underlying, "UVXY");
    assert_eq!(view.spot, 23.41);
    let expiries: Vec<&str> = view.expiries.iter().map(|e| e.expiry.as_str()).collect();
    assert_eq!(expiries, ["2026-12-18", "2027-01-15"]);
    for expiry in &view.expiries {
        let strikes: Vec<f64> = expiry.strikes.iter().map(|s| s.strike).collect();
        assert_eq!(strikes, [20.0, 25.0, 30.0], "{}", expiry.expiry);
        for row in &expiry.strikes {
            assert!(row.call.is_some() && row.put.is_some());
        }
    }
    let dec25 = &view.expiries[0].strikes[1];
    let call = dec25.call.as_ref().unwrap();
    assert_eq!(
        (call.symbol.as_str(), call.bid, call.ask),
        ("UVXY261218C00025000", 1.55, 1.65)
    );
}

#[tokio::test]
async fn m1_07_2_the_command_returns_adjusted_series_only_when_asked() {
    let shell = Shell::with_account(clock(), Environment::Paper, Some(fixture_broker()));

    let default = load_chain(&shell, &request("uvxy", false)).await.unwrap();
    assert!(default.nonstandard.is_empty());

    let all = load_chain(&shell, &request("UVXY", true)).await.unwrap();
    let flagged: Vec<&str> = all.nonstandard.iter().map(|n| n.symbol.as_str()).collect();
    assert_eq!(flagged, ["UVXY1261218C00025000"]);
    // The standard Dec 25 call is still the one in the chain.
    let call = all.expiries[0].strikes[1].call.as_ref().unwrap();
    assert_eq!(call.symbol, "UVXY261218C00025000");
}

#[tokio::test]
async fn m1_07_without_keys_or_with_a_bad_symbol_the_command_says_why() {
    let no_keys: Shell<StoppedClock> = Shell::new(clock());
    assert_eq!(
        load_chain(&no_keys, &request("UVXY", false)).await,
        Err(IpcError::Data {
            message: "no API keys are saved for paper".into()
        })
    );

    let shell = Shell::with_account(clock(), Environment::Paper, Some(fixture_broker()));
    assert!(matches!(
        load_chain(&shell, &request("UV XY", false)).await,
        Err(IpcError::Invalid { .. })
    ));
    assert_eq!(
        load_chain(&shell, &request("VXX", false)).await,
        Err(IpcError::Data {
            message: "no chain listed for VXX".into()
        })
    );
}
