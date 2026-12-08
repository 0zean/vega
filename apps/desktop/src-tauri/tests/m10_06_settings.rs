//! Plan unit M10-06: Settings, keys and environment. Check numbers refer
//! to docs/PLAN.md. The drawer itself, and the badge of check 4, are
//! `apps/desktop/ui/tests/settings.test.tsx`.
//!
//! The keychain is one in memory, and the keys are made up for the test:
//! nothing here touches the real keychain or a real `.env`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use vega_app::ports::{PortError, SecretStore};
use vega_app::secrets::Credentials;
use vega_desktop::codegen::{FixedBroker, StoppedClock, f3_broker, f3_listing, f4_holdings};
use vega_desktop::commands::{Shell, load_account};
use vega_desktop::dto::{EnvironmentView, IpcError, SaveKeysRequest, SettingsView};
use vega_desktop::secrets::startup_credentials;
use vega_desktop::settings::{
    Connector, ENVIRONMENT_KEY, choose_environment, save_keys, settings, startup_environment,
};
use vega_desktop::trading::{LIVE_CONFIRMATION, enable_live_trading, refresh_holdings};
use vega_domain::{Environment, TimeDelta};

const KEY_ID: &str = "PKTESTSETTINGS000001";
const SECRET_KEY: &str = "settingssecret00000000000000000000000001";
const LIVE_KEY_ID: &str = "AKTESTSETTINGS000002";
const LIVE_SECRET_KEY: &str = "settingssecret00000000000000000000000002";

fn block<T>(future: impl Future<Output = T>) -> T {
    tauri::async_runtime::block_on(future)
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

/// A keychain that is locked: nothing can be read or written.
struct Locked;

impl SecretStore for Locked {
    fn get(&self, _: &str) -> Result<Option<String>, PortError> {
        Err(PortError::new("keychain: the keychain is locked"))
    }

    fn set(&self, _: &str, _: &str) -> Result<(), PortError> {
        Err(PortError::new("keychain: the keychain is locked"))
    }

    fn delete(&self, _: &str) -> Result<(), PortError> {
        Err(PortError::new("keychain: the keychain is locked"))
    }
}

/// Turns keys into F3's broker, and notes each trade stream it is asked
/// to start, with the keys it was to run on.
#[derive(Default)]
struct Desk {
    accounts: Mutex<Vec<Environment>>,
    streams: Mutex<Vec<(Environment, Credentials)>>,
    /// While set, no account can be connected.
    broken: bool,
}

impl Desk {
    fn streams(&self) -> Vec<(Environment, Credentials)> {
        self.streams.lock().unwrap().clone()
    }
}

impl Connector<FixedBroker> for Desk {
    fn account(&self, environment: Environment, _: &Credentials) -> Result<FixedBroker, String> {
        if self.broken {
            return Err("the HTTP client could not start".into());
        }
        self.accounts.lock().unwrap().push(environment);
        Ok(f3_broker(f4_holdings()))
    }

    fn start_stream(&self, environment: Environment, keys: Credentials) {
        self.streams.lock().unwrap().push((environment, keys));
    }
}

type TestShell = Shell<StoppedClock, FixedBroker>;

/// A shell on `environment` with no keys: no account is connected.
fn shell_without_keys(environment: Environment) -> TestShell {
    Shell::with_account(StoppedClock(f3_listing().as_of), environment, None)
}

fn pair(environment: EnvironmentView, key_id: &str, secret_key: &str) -> SaveKeysRequest {
    SaveKeysRequest {
        environment,
        key_id: key_id.into(),
        secret_key: secret_key.into(),
    }
}

fn paper_pair() -> SaveKeysRequest {
    pair(EnvironmentView::Paper, KEY_ID, SECRET_KEY)
}

fn live_pair() -> SaveKeysRequest {
    pair(EnvironmentView::Live, LIVE_KEY_ID, LIVE_SECRET_KEY)
}

// Check 1

#[test]
fn m10_06_saving_keys_saves_them_connects_the_account_and_starts_the_trade_stream() {
    let shell = shell_without_keys(Environment::Paper);
    let (store, desk) = (Memory::default(), Desk::default());

    // Before: no keys, no account, no balances.
    let before = settings(&shell, &store).unwrap();
    assert_eq!(
        before,
        SettingsView {
            environment: EnvironmentView::Paper,
            paper_keys: false,
            live_keys: false,
            connected: false,
            next_environment: EnvironmentView::Paper,
            needs_keys: true,
            fred_key: false,
            rates: before.rates.clone(),
        }
    );
    assert_eq!(block(load_account(&shell)).unwrap().balances, None);

    // Typed with a stray space and a newline, as a paste leaves them.
    let typed = pair(
        EnvironmentView::Paper,
        &format!(" {KEY_ID}"),
        &format!("{SECRET_KEY}\n"),
    );
    let after = save_keys(&shell, &store, &desk, &typed).unwrap();

    // `Credentials::save` put the pair in the store, as typed but for the
    // space around it.
    let saved = Credentials::new(KEY_ID, SECRET_KEY);
    assert_eq!(
        Credentials::load(&store, Environment::Paper).unwrap(),
        Some(saved.clone())
    );
    // The trade stream was started, once, on those keys.
    assert_eq!(desk.streams(), [(Environment::Paper, saved)]);
    // And the same shell, never restarted, now has the account.
    assert_eq!(
        after,
        SettingsView {
            paper_keys: true,
            connected: true,
            needs_keys: false,
            ..before
        }
    );
    assert!(shell.account().is_some());
    let account = block(load_account(&shell)).unwrap();
    assert!(account.balances.is_some());
    assert_eq!(account.environment, EnvironmentView::Paper);
    // Its holdings can be read: orders can be priced against them.
    block(refresh_holdings(&shell, TimeDelta::zero()));
    assert_eq!(shell.trading().holdings().legs().unwrap().len(), 2);
}

#[test]
fn m10_06_new_keys_replace_the_old_and_the_stream_is_started_again_on_them() {
    let shell = shell_without_keys(Environment::Paper);
    let (store, desk) = (Memory::default(), Desk::default());
    save_keys(&shell, &store, &desk, &paper_pair()).unwrap();
    block(refresh_holdings(&shell, TimeDelta::zero()));
    assert!(shell.trading().holdings().legs().is_ok());

    let second = pair(EnvironmentView::Paper, "PKTESTSETTINGS000009", "another");
    save_keys(&shell, &store, &desk, &second).unwrap();

    let replaced = Credentials::new("PKTESTSETTINGS000009", "another");
    assert_eq!(
        Credentials::load(&store, Environment::Paper).unwrap(),
        Some(replaced.clone())
    );
    let streams = desk.streams();
    assert_eq!(streams.len(), 2);
    assert_eq!(streams[1], (Environment::Paper, replaced));
    // What was read of the old account's holdings is forgotten.
    assert!(shell.trading().holdings().legs().is_err());
}

#[test]
fn m10_06_keys_for_the_other_environment_are_kept_and_nothing_is_connected() {
    let shell = shell_without_keys(Environment::Paper);
    let (store, desk) = (Memory::default(), Desk::default());

    let view = save_keys(&shell, &store, &desk, &live_pair()).unwrap();

    assert!(view.live_keys && !view.paper_keys);
    assert!(!view.connected && view.needs_keys);
    assert!(shell.account().is_none());
    assert!(desk.streams().is_empty() && desk.accounts.lock().unwrap().is_empty());
    assert_eq!(
        Credentials::load(&store, Environment::Live).unwrap(),
        Some(Credentials::new(LIVE_KEY_ID, LIVE_SECRET_KEY))
    );
}

#[test]
fn m10_06_half_a_pair_is_refused_and_nothing_is_saved() {
    let shell = shell_without_keys(Environment::Paper);
    let (store, desk) = (Memory::default(), Desk::default());
    for (key_id, secret_key) in [("", SECRET_KEY), (KEY_ID, ""), ("  ", " \n"), ("", "")] {
        let refused = save_keys(
            &shell,
            &store,
            &desk,
            &pair(EnvironmentView::Paper, key_id, secret_key),
        );
        assert!(
            matches!(refused, Err(IpcError::Invalid { .. })),
            "{refused:?}"
        );
    }
    assert!(store.0.lock().unwrap().is_empty());
    assert!(desk.streams().is_empty());
}

// Check 2

/// Whether `text` holds any part of the keys used here.
fn names_a_key(text: &str) -> bool {
    [KEY_ID, SECRET_KEY, LIVE_KEY_ID, LIVE_SECRET_KEY]
        .iter()
        .any(|key| text.contains(key))
}

#[test]
fn m10_06_no_reply_error_or_printed_request_contains_a_key() {
    let shell = shell_without_keys(Environment::Paper);
    let (store, desk) = (Memory::default(), Desk::default());
    let mut said: Vec<String> = Vec::new();
    let mut reply = |view: Result<SettingsView, IpcError>| match view {
        Ok(view) => said.push(serde_json::to_string(&view).unwrap()),
        Err(error) => {
            said.push(serde_json::to_string(&error).unwrap());
            said.push(error.to_string());
            said.push(format!("{error:?}"));
        }
    };

    // Every settings reply, with keys saved for both environments.
    reply(settings(&shell, &store));
    reply(save_keys(&shell, &store, &desk, &paper_pair()));
    reply(save_keys(&shell, &store, &desk, &live_pair()));
    reply(choose_environment(&shell, &store, EnvironmentView::Live));
    reply(settings(&shell, &store));
    // Every way saving goes wrong: half a pair, a keychain that refuses,
    // an account that cannot be connected.
    reply(save_keys(
        &shell,
        &store,
        &desk,
        &pair(EnvironmentView::Paper, KEY_ID, ""),
    ));
    reply(save_keys(&shell, &Locked, &desk, &paper_pair()));
    reply(settings(&shell, &Locked));
    reply(choose_environment(&shell, &Locked, EnvironmentView::Live));
    let broken = Desk {
        broken: true,
        ..Desk::default()
    };
    reply(save_keys(&shell, &store, &broken, &paper_pair()));
    assert_eq!(said.len(), 5 + 5 * 3);

    // The account's reply once connected, and the request and the keys
    // themselves as a log line would print them.
    said.push(serde_json::to_string(&block(load_account(&shell)).unwrap()).unwrap());
    said.push(format!("{:?}", paper_pair()));
    said.push(format!("{:?}", live_pair()));
    let keys = Credentials::new(KEY_ID, SECRET_KEY);
    said.push(format!("{keys:?} {keys}"));
    said.push(format!("{:?}", desk.streams()));

    for text in &said {
        assert!(!names_a_key(text), "{text}");
    }
    // The check can fail: the same search finds a key where there is one.
    assert!(names_a_key(&format!("id={KEY_ID}")));
    assert_eq!(format!("{:?}", paper_pair()), "SaveKeysRequest(Paper, ***)");
}

#[test]
fn m10_06_no_reply_type_has_a_field_for_a_key_and_no_generated_reply_holds_one() {
    // Over every DTO: the generated bindings declare each one. The only
    // type with a field for a key is the request that brings one in, and
    // that one cannot be serialised (a compile-fail doctest on it says so).
    let bindings = vega_desktop::bindings::render();
    let mut with_keys = Vec::new();
    for block in bindings.split("export type ").skip(1) {
        let name = block.split([' ', '<']).next().unwrap();
        let body = block.split("\nexport ").next().unwrap();
        let lower = body.to_lowercase();
        if lower.contains("keyid") || lower.contains("secret") {
            with_keys.push(name.to_string());
        }
    }
    assert_eq!(with_keys, ["SaveKeysRequest"]);

    // And every reply the shell generates for the UI's tests, searched for
    // the keys the adapter's tests use as well as these.
    for (path, bytes) in vega_desktop::codegen::outputs() {
        let text = String::from_utf8_lossy(&bytes);
        assert!(!names_a_key(&text), "{path}");
        assert!(!text.contains("PKTEST") && !text.contains("APCA"), "{path}");
    }
}

// Check 3

#[test]
fn m10_06_live_is_offered_only_when_live_keys_are_saved() {
    let shell = shell_without_keys(Environment::Paper);
    let (store, desk) = (Memory::default(), Desk::default());
    save_keys(&shell, &store, &desk, &paper_pair()).unwrap();

    // No live keys: live is not offered, and choosing it is refused.
    let view = settings(&shell, &store).unwrap();
    assert!(!view.live_keys);
    let refused = choose_environment(&shell, &store, EnvironmentView::Live).unwrap_err();
    assert!(matches!(&refused, IpcError::Invalid { message } if message.contains("live API keys")));
    assert_eq!(store.get(ENVIRONMENT_KEY).unwrap(), None);
    assert_eq!(startup_environment(&store), Environment::Paper);

    // With them it is offered, and choosing it is for the next start: this
    // session stays where it is.
    let view = save_keys(&shell, &store, &desk, &live_pair()).unwrap();
    assert!(view.live_keys);
    assert_eq!(view.next_environment, EnvironmentView::Paper);
    let view = choose_environment(&shell, &store, EnvironmentView::Live).unwrap();
    assert_eq!(
        (view.environment, view.next_environment),
        (EnvironmentView::Paper, EnvironmentView::Live)
    );
    assert_eq!(shell.environment(), Environment::Paper);
    assert_eq!(startup_environment(&store), Environment::Live);

    // Back to paper, and live again.
    let view = choose_environment(&shell, &store, EnvironmentView::Paper).unwrap();
    assert_eq!(view.next_environment, EnvironmentView::Paper);
    assert_eq!(startup_environment(&store), Environment::Paper);
    choose_environment(&shell, &store, EnvironmentView::Live).unwrap();

    // Live keys taken away after it was chosen: the next start is on
    // paper, and the drawer says so.
    Credentials::forget(&store, Environment::Live).unwrap();
    assert_eq!(startup_environment(&store), Environment::Paper);
    let view = settings(&shell, &store).unwrap();
    assert!(!view.live_keys);
    assert_eq!(view.next_environment, EnvironmentView::Paper);
}

#[test]
fn m10_06_a_session_started_on_live_still_needs_live_trading_enabled() {
    let (store, desk) = (Memory::default(), Desk::default());
    let paper = shell_without_keys(Environment::Paper);
    save_keys(&paper, &store, &desk, &live_pair()).unwrap();
    choose_environment(&paper, &store, EnvironmentView::Live).unwrap();

    // The next start: on live, with its keys.
    let environment = startup_environment(&store);
    assert_eq!(environment, Environment::Live);
    let keys = Credentials::load(&store, environment).unwrap().unwrap();
    let account = desk.account(environment, &keys).unwrap();
    let live: TestShell =
        Shell::with_account(StoppedClock(f3_listing().as_of), environment, Some(account));

    // Choosing live enabled nothing.
    let view = block(load_account(&live)).unwrap();
    assert_eq!(view.environment, EnvironmentView::Live);
    assert!(!view.live_trading);
    assert!(!live.trading().live_enabled());
    // M4-09's enable is still what turns it on, typed exactly.
    assert!(enable_live_trading(&live, "yes").is_err());
    assert!(!live.trading().live_enabled());
    enable_live_trading(&live, LIVE_CONFIRMATION).unwrap();
    assert!(block(load_account(&live)).unwrap().live_trading);
    // And it cannot be enabled on a paper session at all.
    assert!(enable_live_trading(&paper, LIVE_CONFIRMATION).is_err());
}

#[test]
fn m10_06_a_keychain_that_cannot_be_read_starts_on_paper() {
    assert_eq!(startup_environment(&Locked), Environment::Paper);
    assert_eq!(startup_environment(&Memory::default()), Environment::Paper);
    // Live chosen by something that wrote the store directly, with no
    // live keys: still paper.
    let store = Memory::default();
    store.set(ENVIRONMENT_KEY, "live").unwrap();
    assert_eq!(startup_environment(&store), Environment::Paper);
}

// Check 5

/// A fresh directory holding `.env` with paper keys, removed on drop.
struct DotEnvDir(PathBuf);

impl DotEnvDir {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("vega-m10-06-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join(".env"),
            format!("APCA_API_KEY_ID={KEY_ID}\nAPCA_API_SECRET_KEY={SECRET_KEY}\n"),
        )
        .unwrap();
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for DotEnvDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The app's own start, on `store` and a `.env` in `dir`: the keys it
/// finds, the shell it makes with them, and what the drawer is told.
fn started(store: &Memory, dir: &Path) -> SettingsView {
    let environment = startup_environment(store);
    let keys = startup_credentials(store, environment, dir).unwrap();
    let account = keys.map(|keys| Desk::default().account(environment, &keys).unwrap());
    let shell: TestShell =
        Shell::with_account(StoppedClock(f3_listing().as_of), environment, account);
    settings(&shell, store).unwrap()
}

// Compiled only into release builds, and ignored there so that only the
// release step of `verify --full` runs it. A `.env` with keys lies beside
// it, which a release build does not read.
#[cfg(not(debug_assertions))]
#[test]
#[ignore = "release only: `verify --full` runs it with `--release`"]
fn m10_06_release_build_with_no_keys_opens_on_the_settings_drawer() {
    let dir = DotEnvDir::new("release");
    let view = started(&Memory::default(), dir.path());
    assert!(view.needs_keys);
    assert!(!view.connected && !view.paper_keys);
    assert_eq!(view.environment, EnvironmentView::Paper);
}

#[cfg(debug_assertions)]
#[test]
fn m10_06_a_debug_build_with_keys_in_dotenv_does_not_open_on_settings() {
    let dir = DotEnvDir::new("debug");
    let view = started(&Memory::default(), dir.path());
    // Connected on the file's keys, though none are saved in the keychain.
    assert!(!view.needs_keys && view.connected);
    assert!(!view.paper_keys);
}

#[test]
fn m10_06_with_keys_saved_the_app_does_not_open_on_settings_and_with_none_it_does() {
    let empty = std::env::temp_dir().join(format!("vega-m10-06-{}-none", std::process::id()));
    let _ = std::fs::remove_dir_all(&empty);
    std::fs::create_dir_all(&empty).unwrap();

    assert!(started(&Memory::default(), &empty).needs_keys);

    let store = Memory::default();
    Credentials::new(KEY_ID, SECRET_KEY)
        .save(&store, Environment::Paper)
        .unwrap();
    let view = started(&store, &empty);
    assert!(!view.needs_keys && view.connected && view.paper_keys);
    let _ = std::fs::remove_dir_all(&empty);
}
