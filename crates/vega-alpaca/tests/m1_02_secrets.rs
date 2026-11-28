//! Plan unit M1-02, check 5: neither API key appears in `Debug` output or in
//! any log line. Check numbers refer to docs/PLAN.md.
//!
//! This is its own test binary on purpose. It captures logs with a
//! thread-local subscriber, and `tracing` caches whether a log site is
//! enabled the first time any thread reaches it: a test running beside it
//! with no subscriber could switch the client's log sites off for it, and
//! the check would then pass on empty logs.

mod support;

use std::io::Write;
use std::sync::{Arc, Mutex};

use support::*;
use vega_alpaca::Credentials;

#[derive(Clone, Default)]
struct Captured(Arc<Mutex<Vec<u8>>>);

impl Write for Captured {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[tokio::test(start_paused = true)]
async fn m1_02_debug_output_and_logs_contain_neither_key() {
    let logs = Captured::default();
    let writer = logs.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::TRACE)
        .with_ansi(false)
        .with_writer(move || writer.clone())
        .finish();
    let _guard = tracing::subscriber::set_default(subscriber);

    let server = MockServer::new();
    server.script(
        CHAIN_PATH,
        [
            ok(snapshots_page(&["UVXY261218C00025000"], Some("two"))),
            ok(snapshots_page(&["UVXY261218P00025000"], None)),
        ],
    );
    server.script(
        ACCOUNT_PATH,
        [status(429, "slow down"), Reply::Drop, ok(ACCOUNT)],
    );
    server.script(
        CONTRACTS_PATH,
        [status(401, r#"{"message":"unauthorized."}"#)],
    );
    let client = client(&server);

    let mut printed = vec![format!("{client:?}"), format!("{client:#?}")];
    printed.push(format!("{:?}", client.option_chain(&uvxy()).await));
    printed.push(format!("{:?}", client.account().await));
    let refused = client
        .option_contracts(&uvxy(), date(2026, 11, 27), date(2027, 1, 15))
        .await
        .unwrap_err();
    printed.push(format!("{refused:?}"));
    printed.push(refused.to_string());
    printed.extend(server.received().iter().map(|r| format!("{r:?}")));
    printed.push(format!("{:?}", Credentials::new(KEY_ID, SECRET_KEY)));

    let logs = String::from_utf8(logs.0.lock().unwrap().clone()).unwrap();
    assert!(
        logs.contains("alpaca request"),
        "logs were not captured:\n{logs}"
    );
    assert!(
        logs.contains("will be retried"),
        "retries were not logged:\n{logs}"
    );
    printed.push(logs);

    for text in &printed {
        assert!(!text.contains(KEY_ID), "key id leaked in:\n{text}");
        assert!(!text.contains(SECRET_KEY), "secret key leaked in:\n{text}");
    }
}
