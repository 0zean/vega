//! Plan unit M9-01, the shell's side of checks 2 and 4: what `load_chain`
//! says when a symbol cannot be loaded, and that the chain already held is
//! still there. Check numbers refer to docs/PLAN.md; the symbol bar's side
//! is `apps/desktop/ui/tests/symbol.test.tsx`.

use vega_desktop::codegen::{
    FixedBroker, LIVE_F4_LEGS, StoppedClock, f3_listing, f3_shell, live_request,
};
use vega_desktop::commands::{self, Shell};
use vega_desktop::dto::{ChainRequest, IpcError};
use vega_domain::Environment;

fn block<T>(future: impl Future<Output = T>) -> T {
    tauri::async_runtime::block_on(future)
}

fn chain(underlying: &str) -> ChainRequest {
    ChainRequest {
        underlying: underlying.into(),
        include_nonstandard: false,
    }
}

fn reason(result: Result<impl std::fmt::Debug, IpcError>) -> String {
    match result {
        Err(IpcError::Data { message }) => message,
        Err(IpcError::Invalid { message }) => message,
        other => panic!("expected a reason, got {other:?}"),
    }
}

// Check 2

#[test]
fn m9_01_with_no_keys_load_chain_says_so_for_the_environment() {
    for (environment, name) in [(Environment::Paper, "paper"), (Environment::Live, "live")] {
        let shell: Shell<StoppedClock, FixedBroker> =
            Shell::with_account(StoppedClock(f3_listing().as_of), environment, None);
        let said = reason(block(commands::load_chain(&shell, &chain("SPY"))));
        assert_eq!(said, format!("no API keys are saved for {name}"));
    }
}

// Check 4

#[test]
fn m9_01_an_unknown_symbol_gives_the_brokers_reason_and_keeps_the_chain_held() {
    let shell = f3_shell(Environment::Paper, Vec::new());
    let held = block(commands::load_chain(&shell, &chain("UVXY"))).unwrap();
    let before = block(commands::analyze(&shell, &live_request(LIVE_F4_LEGS))).unwrap();

    // The broker lists nothing under this name, and says so.
    let said = reason(block(commands::load_chain(&shell, &chain("ZZZZ"))));
    assert_eq!(said, "no chain listed for ZZZZ");

    // The chain loaded before is as it was: the same view, the same analysis.
    let again = block(commands::load_chain(&shell, &chain("UVXY"))).unwrap();
    assert_eq!(again, held);
    let after = block(commands::analyze(&shell, &live_request(LIVE_F4_LEGS))).unwrap();
    assert_eq!(after, before);
}

#[test]
fn m9_01_a_name_that_is_no_symbol_is_refused_before_the_broker_is_asked() {
    let shell = f3_shell(Environment::Paper, Vec::new());
    for typed in ["", "   ", "SP Y", "$SPY"] {
        let said = reason(block(commands::load_chain(&shell, &chain(typed))));
        assert!(!said.contains("no chain listed"), "{typed:?}: {said}");
    }
    // Spaces around a good one are trimmed, as the symbol box may send them.
    assert!(block(commands::load_chain(&shell, &chain(" UVXY "))).is_ok());
}
