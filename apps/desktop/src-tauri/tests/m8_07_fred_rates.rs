//! Plan unit M8-07: rates from FRED, in the shell. Check numbers refer to
//! docs/PLAN.md. The adapter's side (checks 1, 5 and 7) is
//! `crates/vega-fred/tests/m8_07_fred.rs`, the conversion of check 2
//! `crates/vega-app/tests/m8_07_rates.rs`, and the drawer and tooltip
//! `apps/desktop/ui/tests/rates.test.tsx`.
//!
//! The rate source and the keychain are in memory, the config folder is a
//! temporary one, and the key is made up for the test.

use std::collections::BTreeMap;
use std::path::Path;
use std::str::FromStr;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use serde_json::Value;
use vega_app::ports::{PortError, SecretStore};
use vega_app::rates::{FredKey, RateSource, TreasuryYield, continuous_rate};
use vega_desktop::codegen::live_request;
use vega_desktop::codegen::{FixedBroker, LIVE_F4_LEGS, StoppedClock, f3_listing, f3_shell};
use vega_desktop::commands::{self, Shell};
use vega_desktop::dto::{IpcError, RateSourceView, SaveFredKeyRequest};
use vega_desktop::payload;
use vega_desktop::rates::{self, FILE, FRED_FILE, RateTable, Source, Startup};
use vega_desktop::settings::{save_fred_key, settings, update_rates};
use vega_domain::{Environment, NaiveDate, TimeDelta, Timestamp};

const KEY: &str = "abcdef0123456789abcdef0123456789";

fn block<T>(future: impl Future<Output = T>) -> T {
    tauri::async_runtime::block_on(future)
}

fn day(text: &str) -> NaiveDate {
    NaiveDate::from_str(text).unwrap()
}

/// The secret store, in memory.
#[derive(Default)]
struct Memory(Mutex<BTreeMap<String, String>>);

impl SecretStore for Memory {
    fn get(&self, key: &str) -> Result<Option<String>, PortError> {
        Ok(self.0.lock().unwrap().get(key).cloned())
    }

    fn set(&self, key: &str, value: &str) -> Result<(), PortError> {
        self.0.lock().unwrap().insert(key.into(), value.into());
        Ok(())
    }

    fn delete(&self, key: &str) -> Result<(), PortError> {
        self.0.lock().unwrap().remove(key);
        Ok(())
    }
}

/// A store with a FRED key saved.
fn keyed() -> Memory {
    let store = Memory::default();
    FredKey::new(KEY).save(&store).unwrap();
    store
}

/// A rate source in memory: what it answers, and how often it was asked.
struct Desk {
    answer: Result<Vec<TreasuryYield>, String>,
    asked: AtomicUsize,
    /// How often a key was turned into a source.
    connected: AtomicUsize,
}

impl Desk {
    /// The five tenors, observed on `date`: 4.33% at one month, falling to
    /// 3.52% at two years.
    fn quoting(date: &str) -> Self {
        let yields = [
            (30, 4.33),
            (91, 4.20),
            (182, 4.05),
            (365, 3.80),
            (730, 3.52),
        ]
        .map(|(tenor_days, percent)| TreasuryYield {
            tenor_days,
            date: day(date),
            percent,
        });
        Self::answering(Ok(yields.to_vec()))
    }

    fn failing(why: &str) -> Self {
        Self::answering(Err(why.to_string()))
    }

    fn answering(answer: Result<Vec<TreasuryYield>, String>) -> Self {
        Self {
            answer,
            asked: AtomicUsize::new(0),
            connected: AtomicUsize::new(0),
        }
    }

    fn asked(&self) -> usize {
        self.asked.load(Ordering::SeqCst)
    }

    /// What a saved key is turned into: this desk.
    fn connect<'a>(&'a self) -> impl FnOnce(&FredKey) -> Result<&'a Desk, String> + 'a {
        move |key| {
            assert_eq!(key.expose(), KEY, "the source is asked on the saved key");
            self.connected.fetch_add(1, Ordering::SeqCst);
            Ok(self)
        }
    }
}

impl RateSource for &Desk {
    async fn latest_yields(&self) -> Result<Vec<TreasuryYield>, PortError> {
        self.asked.fetch_add(1, Ordering::SeqCst);
        self.answer.clone().map_err(PortError::new)
    }
}

type TestShell = Shell<StoppedClock, FixedBroker>;

/// The moment the tests' clocks are stopped at.
fn now() -> Timestamp {
    f3_listing().as_of
}

/// A shell stopped at `at`, using whatever table `dir` holds, as a start-up
/// leaves it.
fn started(dir: &Path, at: Timestamp) -> TestShell {
    let shell = Shell::with_account(StoppedClock(at), Environment::Paper, None);
    shell
        .attach_rates(RateTable::load(dir))
        .expect("no table was attached yet");
    shell
}

fn own_table(dir: &Path) {
    std::fs::write(
        dir.join(FILE),
        r#"{ "as_of": "2026-11-20", "rates": [{ "days": 30, "rate": 0.0431 }] }"#,
    )
    .unwrap();
}

fn fred_file(dir: &Path) -> Option<Value> {
    let text = std::fs::read_to_string(dir.join(FRED_FILE)).ok()?;
    Some(serde_json::from_str(&text).unwrap())
}

// Check 3

#[test]
fn m8_07_a_fetch_writes_the_table_with_the_latest_observation_date() {
    let dir = tempfile::tempdir().unwrap();
    let shell = started(dir.path(), now());
    assert!(shell.rates().assumed());
    let desk = Desk::quoting("2026-11-25");

    block(rates::update(&shell, dir.path(), &&desk)).unwrap();

    let file = fred_file(dir.path()).expect("the table was written");
    assert_eq!(file["as_of"], "2026-11-25");
    let written: Vec<(u64, f64)> = file["rates"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| (p["days"].as_u64().unwrap(), p["rate"].as_f64().unwrap()))
        .collect();
    assert_eq!(
        written.iter().map(|p| p.0).collect::<Vec<_>>(),
        [30, 91, 182, 365, 730]
    );
    assert!((written[0].1 - continuous_rate(4.33)).abs() < 1e-15);
    assert!((written[4].1 - continuous_rate(3.52)).abs() < 1e-15);
    // No part-written file is left beside it.
    let left: Vec<String> = std::fs::read_dir(dir.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(left, [FRED_FILE]);

    // The shell is on it at once, and no longer assumes.
    let table = shell.rates();
    assert_eq!(table.source, Source::Fred);
    assert_eq!(table.as_of, day("2026-11-25"));
    assert!(!table.assumed());
    assert!((table.curve.rate(30.0) - continuous_rate(4.33)).abs() < 1e-15);
    // And a later start reads the same table back.
    assert_eq!(RateTable::load(dir.path()), *table);
}

#[test]
fn m8_07_a_live_analysis_says_its_rates_are_freds_and_of_what_date() {
    let dir = tempfile::tempdir().unwrap();
    let shell = f3_shell(Environment::Paper, Vec::new());
    block(rates::update(
        &shell,
        dir.path(),
        &&Desk::quoting("2026-11-25"),
    ))
    .unwrap();

    let bytes = block(commands::analyze(&shell, &live_request(LIVE_F4_LEGS))).unwrap();
    let (view, _): (Value, _) = payload::decode_message(&bytes).unwrap();
    let rates = &view["assumptions"]["rates"];
    assert_eq!(rates["source"], "fred");
    assert_eq!(rates["asOf"], "2026-11-25");
    assert_eq!(rates["whyAssumed"], Value::Null);
    assert_eq!(rates["flags"], serde_json::json!([]));
    // 21 days out is inside the first tenor: the one-month rate.
    let first = rates["tenors"][0]["rate"].as_f64().unwrap();
    assert!((first - continuous_rate(4.33)).abs() < 1e-12, "{first}");
}

// Check 4

#[test]
fn m8_07_your_own_table_comes_first_then_freds_then_the_built_in_one() {
    let dir = tempfile::tempdir().unwrap();
    assert!(matches!(
        RateTable::load(dir.path()).source,
        Source::BuiltIn { .. }
    ));

    let shell = started(dir.path(), now());
    block(rates::update(
        &shell,
        dir.path(),
        &&Desk::quoting("2026-11-25"),
    ))
    .unwrap();
    assert_eq!(RateTable::load(dir.path()).source, Source::Fred);

    // Your own file wins from the moment it is there, and a fetch after
    // that still does not displace it.
    own_table(dir.path());
    let loaded = RateTable::load(dir.path());
    assert_eq!(loaded.source, Source::File);
    assert_eq!(loaded.as_of, day("2026-11-20"));
    let shell = started(dir.path(), now());
    block(rates::update(
        &shell,
        dir.path(),
        &&Desk::quoting("2026-11-27"),
    ))
    .unwrap();
    assert_eq!(shell.rates().source, Source::File);
    assert_eq!(shell.rates().as_of, day("2026-11-20"));
    assert_eq!(fred_file(dir.path()).unwrap()["as_of"], "2026-11-27");

    // A file of yours that cannot be used gives way to FRED's.
    std::fs::write(dir.path().join(FILE), "{ not a table").unwrap();
    assert_eq!(RateTable::load(dir.path()).source, Source::Fred);

    // With FRED's gone too, the built-in table says what is wrong with
    // yours.
    std::fs::remove_file(dir.path().join(FRED_FILE)).unwrap();
    let Source::BuiltIn { why } = RateTable::load(dir.path()).source else {
        panic!("the built-in table should be in use");
    };
    assert!(
        why.contains(FILE) && why.contains("not a rate table"),
        "{why}"
    );
}

// Check 5

#[test]
fn m8_07_a_failed_fetch_keeps_the_table_writes_nothing_and_settings_says_why() {
    let dir = tempfile::tempdir().unwrap();
    let store = keyed();
    let shell = started(dir.path(), now());

    // A first fetch works: there is a table to keep.
    let good = Desk::quoting("2026-11-25");
    let view = block(update_rates(&shell, &store, dir.path(), good.connect())).unwrap();
    assert_eq!(view.rates.source, RateSourceView::Fred);
    assert_eq!(view.rates.as_of, "2026-11-25");
    assert_eq!(view.rates.problem, None);
    let kept = std::fs::read(dir.path().join(FRED_FILE)).unwrap();
    let in_use = shell.rates();

    let failures = [
        Desk::failing("FRED could not be reached for DGS1MO: connection refused"),
        Desk::failing(
            "FRED refused the request for DGS1MO (status 400): api_key is not registered",
        ),
        Desk::failing("FRED's DGS2: the reply is not a page of observations"),
        Desk::failing("FRED's DGS6MO has no value in its last 10 observations"),
        // Yields that make no table are a failure like any other.
        Desk::answering(Ok(Vec::new())),
        Desk::answering(Ok(vec![TreasuryYield {
            tenor_days: 30,
            date: day("2026-11-27"),
            percent: 80.0,
        }])),
    ];
    for bad in &failures {
        let later = TimeDelta::hours(1);
        let shell_later = started(dir.path(), now() + later);
        for shell in [&shell, &shell_later] {
            let view = block(update_rates(shell, &store, dir.path(), bad.connect())).unwrap();
            let problem = view.rates.problem.expect("the drawer says so");
            assert!(
                problem.starts_with("The rates were not updated: "),
                "{problem}"
            );
            if let Err(why) = &bad.answer {
                assert!(problem.ends_with(why.as_str()), "{problem}");
            }
            assert_eq!(view.rates.source, RateSourceView::Fred);
            assert_eq!(view.rates.as_of, "2026-11-25");
            assert_eq!(*shell.rates(), RateTable::load(dir.path()));
        }
        assert_eq!(std::fs::read(dir.path().join(FRED_FILE)).unwrap(), kept);
    }
    assert_eq!(*shell.rates(), *in_use);

    // The next fetch that works clears the complaint.
    let view = block(update_rates(&shell, &store, dir.path(), good.connect())).unwrap();
    assert_eq!(view.rates.problem, None);
}

#[test]
fn m8_07_a_failed_first_fetch_leaves_no_file_and_the_built_in_table() {
    let dir = tempfile::tempdir().unwrap();
    let shell = started(dir.path(), now());
    let bad = Desk::failing("FRED could not be reached for DGS1MO: no route to host");
    assert!(block(rates::update(&shell, dir.path(), &&bad)).is_err());
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    assert!(shell.rates().assumed());
    // A source that cannot even be made is reported the same way.
    let view = block(update_rates(&shell, &keyed(), dir.path(), |_| {
        Err::<&Desk, _>("the HTTP client could not start".to_string())
    }))
    .unwrap();
    assert_eq!(
        view.rates.problem.as_deref(),
        Some("The rates were not updated: the HTTP client could not start")
    );
    assert_eq!(view.rates.source, RateSourceView::BuiltIn);
}

// Check 6

#[test]
fn m8_07_start_up_fetches_only_a_table_more_than_a_day_old() {
    let dir = tempfile::tempdir().unwrap();
    let store = keyed();
    let desk = Desk::quoting("2026-11-25");
    let start = |at: Timestamp| {
        let shell = started(dir.path(), at);
        let outcome = block(rates::startup(&shell, &store, dir.path(), desk.connect()));
        (shell, outcome)
    };

    // No table from FRED yet: the first start fetches one.
    let (shell, outcome) = start(now());
    assert_eq!(outcome, Startup::Updated);
    assert_eq!(desk.asked(), 1);
    assert_eq!(shell.rates().source, Source::Fred);

    // Starts within the day ask nothing, to the second.
    for later in [TimeDelta::zero(), TimeDelta::hours(6), TimeDelta::days(1)] {
        let (shell, outcome) = start(now() + later);
        assert_eq!(outcome, Startup::Fresh, "{later}");
        assert_eq!(shell.rates().source, Source::Fred);
    }
    assert_eq!(desk.asked(), 1);
    assert_eq!(desk.connected.load(Ordering::SeqCst), 1);

    // More than a day on, the next start fetches; the one after does not.
    let next_day = now() + TimeDelta::days(1) + TimeDelta::seconds(1);
    assert_eq!(start(next_day).1, Startup::Updated);
    assert_eq!(desk.asked(), 2);
    assert_eq!(start(next_day + TimeDelta::hours(23)).1, Startup::Fresh);
    assert_eq!(desk.asked(), 2);

    // The age is the fetch's, not the observation's: yields dated a long
    // weekend back do not make every start fetch.
    assert_eq!(fred_file(dir.path()).unwrap()["as_of"], "2026-11-25");
}

#[test]
fn m8_07_settings_fetches_on_request_whatever_the_tables_age() {
    let dir = tempfile::tempdir().unwrap();
    let store = keyed();
    let desk = Desk::quoting("2026-11-25");
    let shell = started(dir.path(), now());
    for asked in 1..=3 {
        block(update_rates(&shell, &store, dir.path(), desk.connect())).unwrap();
        assert_eq!(desk.asked(), asked);
    }
    // Reading the settings, analysing and loading the table ask nothing.
    settings(&shell, &store).unwrap();
    let _ = RateTable::load(dir.path());
    let live = f3_shell(Environment::Paper, Vec::new());
    block(commands::analyze(&live, &live_request(LIVE_F4_LEGS))).unwrap();
    assert_eq!(desk.asked(), 3);
}

#[test]
fn m8_07_a_failed_start_up_fetch_is_tried_again_at_the_next_start() {
    let dir = tempfile::tempdir().unwrap();
    let store = keyed();
    let bad = Desk::failing("FRED could not be reached for DGS1MO: timed out");
    let shell = started(dir.path(), now());
    let outcome = block(rates::startup(&shell, &store, dir.path(), bad.connect()));
    assert_eq!(
        outcome,
        Startup::Failed("FRED could not be reached for DGS1MO: timed out".into())
    );
    assert!(settings(&shell, &store).unwrap().rates.problem.is_some());
    // Nothing was written, so the next start is due again.
    assert!(rates::fetch_due(dir.path(), now() + TimeDelta::minutes(1)));
}

// Check 7

#[test]
fn m8_07_no_reply_holds_the_key() {
    let dir = tempfile::tempdir().unwrap();
    let store = Memory::default();
    let shell = started(dir.path(), now());
    let desk = Desk::quoting("2026-11-25");
    // Typed with a stray space and a newline, as a paste leaves them.
    let request = SaveFredKeyRequest {
        key: format!(" {KEY}\n"),
    };
    assert_eq!(format!("{request:?}"), "SaveFredKeyRequest(***)");

    let view = block(save_fred_key(
        &shell,
        &store,
        dir.path(),
        desk.connect(),
        &request,
    ))
    .unwrap();
    // Saved trimmed, and used at once.
    assert_eq!(FredKey::load(&store).unwrap(), Some(FredKey::new(KEY)));
    assert!(view.fred_key);
    assert_eq!(desk.asked(), 1);
    assert_eq!(view.rates.source, RateSourceView::Fred);

    let said = format!("{} {view:?}", serde_json::to_string(&view).unwrap());
    assert!(!said.contains(KEY), "{said}");
    let file = std::fs::read_to_string(dir.path().join(FRED_FILE)).unwrap();
    assert!(!file.contains(KEY));

    // Nor does a refusal: an empty key, or a keychain that cannot be read.
    let blank = SaveFredKeyRequest { key: "  ".into() };
    let refused = block(save_fred_key(
        &shell,
        &store,
        dir.path(),
        desk.connect(),
        &blank,
    ))
    .unwrap_err();
    assert!(matches!(refused, IpcError::Invalid { .. }));
    assert_eq!(desk.asked(), 1);
}

// Check 8

#[test]
fn m8_07_without_a_key_nothing_is_fetched_and_the_tables_are_as_before() {
    let dir = tempfile::tempdir().unwrap();
    let store = Memory::default();
    let desk = Desk::quoting("2026-11-25");

    let shell = started(dir.path(), now());
    let outcome = block(rates::startup(&shell, &store, dir.path(), desk.connect()));
    assert_eq!(outcome, Startup::NoKey);
    let refused = block(update_rates(&shell, &store, dir.path(), desk.connect())).unwrap_err();
    assert_eq!(
        refused,
        IpcError::Invalid {
            message: "Save a FRED API key to update the rates.".into()
        }
    );
    assert_eq!(desk.asked(), 0);
    assert_eq!(desk.connected.load(Ordering::SeqCst), 0);
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);

    // M8-01 as it was: the built-in table, assumed, with why; and your own
    // file when there is one.
    let view = settings(&shell, &store).unwrap();
    assert!(!view.fred_key);
    assert_eq!(view.rates.source, RateSourceView::BuiltIn);
    assert_eq!(view.rates.problem, None);
    let table = shell.rates();
    assert!(table.assumed());
    assert_eq!(table.flags(now()), ["assumed"]);
    let Source::BuiltIn { why } = &table.source else {
        panic!("the built-in table should be in use");
    };
    assert!(
        why.starts_with("there is no ") && why.contains(FILE),
        "{why}"
    );

    own_table(dir.path());
    let shell = started(dir.path(), now());
    assert_eq!(shell.rates().source, Source::File);
    assert_eq!(
        settings(&shell, &store).unwrap().rates.source,
        RateSourceView::Yours
    );
}
