//! Files generated from the shell and committed: the TypeScript bindings and
//! the IPC payload fixtures the UI tests decode. `cargo xtask bindings`
//! writes them; `cargo xtask bindings --check` and the M0-15 tests fail if
//! any committed byte differs.

use std::path::PathBuf;

use vega_app::ports::{AccountSource, Balances, Clock, PortError};
use vega_domain::{Environment, Timestamp};

use crate::bindings;
use crate::commands::{self, Shell};
use crate::dto::{AccountView, AnalyzeRequest};
use crate::payload;

/// A clock stopped at one instant, so generated payloads are reproducible.
#[derive(Debug, Clone, Copy)]
pub struct StoppedClock(pub Timestamp);

impl Clock for StoppedClock {
    fn now(&self) -> Timestamp {
        self.0
    }
}

/// An account that always reports the same balances.
#[derive(Debug, Clone)]
pub struct FixedAccount(pub Balances);

impl AccountSource for FixedAccount {
    async fn balances(&self) -> Result<Balances, PortError> {
        Ok(self.0.clone())
    }
}

/// The Alpaca account payload under `fixtures/alpaca/`, mapped by the
/// adapter: the same path a live account takes, minus the network.
pub fn fixture_account() -> FixedAccount {
    let payload = include_str!("../../../../fixtures/alpaca/account.json");
    let figures = vega_alpaca::mapping::account(payload).expect("the account fixture maps");
    FixedAccount(vega_alpaca::mapping::balances_of(&figures))
}

/// What `load_account` answers for the fixture account on paper.
pub fn account_view() -> AccountView {
    let shell = Shell::with_account(
        StoppedClock(fixture_as_of()),
        Environment::Paper,
        Some(fixture_account()),
    );
    tauri::async_runtime::block_on(commands::load_account(&shell)).expect("a fixed account answers")
}

fn fixture_as_of() -> Timestamp {
    crate::fixtures::Fixtures::load()
        .get("test")
        .expect("the test fixture exists")
        .chain
        .as_of()
}

/// The workspace root.
pub fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

/// A shell whose clock reads the fixture chain's own as-of time.
pub fn fixture_shell() -> Shell<StoppedClock> {
    let as_of = crate::fixtures::Fixtures::load()
        .get("test")
        .expect("the test fixture exists")
        .chain
        .as_of();
    Shell::new(StoppedClock(as_of))
}

/// The analyze request for a preset on the `test` fixture, today.
pub fn request(preset: &str) -> AnalyzeRequest {
    AnalyzeRequest {
        fixture: "test".into(),
        preset: preset.into(),
        evaluate_days: 0,
    }
}

/// Every generated file: path relative to the workspace root, and contents.
pub fn outputs() -> Vec<(&'static str, Vec<u8>)> {
    let shell = fixture_shell();
    let message = |preset: &str| {
        tauri::async_runtime::block_on(commands::analyze(&shell, &request(preset)))
            .unwrap_or_else(|e| panic!("the {preset} preset analyses: {e}"))
    };
    let f1 = message("iron_condor");
    let f2 = message("straddle");

    let (_, curves): (serde_json::Value, _) =
        payload::decode_message(&f1).expect("a message just encoded decodes");
    let refs: Vec<&[f64]> = curves.iter().map(Vec::as_slice).collect();
    let curve_block = payload::encode_curves(&refs).expect("equal-length curves");
    let mut curve_json = serde_json::to_string(&serde_json::json!({
        "grid": curves[0],
        "evaluated": curves[1],
        "horizon": curves[2],
        "density": curves[3],
    }))
    .expect("finite numbers serialise");
    curve_json.push('\n');

    let mut account_json =
        serde_json::to_string_pretty(&account_view()).expect("an account view serialises");
    account_json.push('\n');

    vec![
        (bindings::PATH, bindings::render().into_bytes()),
        ("fixtures/ipc/f1_curves.bin", curve_block),
        ("fixtures/ipc/f1_curves.json", curve_json.into_bytes()),
        ("fixtures/ipc/f1_analysis.bin", f1),
        ("fixtures/ipc/f2_analysis.bin", f2),
        ("fixtures/ipc/account.json", account_json.into_bytes()),
    ]
}

/// Paths whose committed contents differ from what would be generated.
pub fn stale() -> Vec<&'static str> {
    let root = workspace_root();
    outputs()
        .into_iter()
        .filter(|(path, bytes)| std::fs::read(root.join(path)).ok().as_ref() != Some(bytes))
        .map(|(path, _)| path)
        .collect()
}

/// Writes every generated file.
pub fn write() -> std::io::Result<Vec<&'static str>> {
    let root = workspace_root();
    let mut written = Vec::new();
    for (path, bytes) in outputs() {
        let target = root.join(path);
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(target, bytes)?;
        written.push(path);
    }
    Ok(written)
}
