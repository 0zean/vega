//! The Settings drawer: API keys and the environment (plan unit M10-06;
//! docs/DESIGN.md section 10).
//!
//! **Keys** are typed into the drawer and go straight to the keychain
//! through [`Credentials::save`]. Saving the pair for the environment the
//! session is on connects the account with it there and then, and starts
//! the trade stream on it: nothing needs a restart. A pair for the other
//! environment is only kept.
//!
//! No reply says anything of a key but whether a pair is saved. The
//! request that carries one cannot be serialised and prints as `***`, and
//! no error here quotes what was typed.
//!
//! **The environment** is fixed for a session, as everything that trades
//! assumes. Choosing one in the drawer is for the next start: the choice is
//! kept beside the keys, and [`startup_environment`] reads it. Live can be
//! chosen only while a live pair is saved, and a session that starts on
//! live still sends nothing until live trading is enabled for it (M4-09).
//! Paper and live each keep their own journal file, so one's positions are
//! never shown or traded against in the other.

use std::path::Path;

use vega_app::ports::{Clock, SecretStore};
use vega_app::rates::{FredKey, RateSource};
use vega_app::secrets::Credentials;
use vega_domain::Environment;

use crate::commands::Shell;
use crate::dto::{
    EnvironmentView, IpcError, RatesStatusView, SaveFredKeyRequest, SaveKeysRequest, SettingsView,
};

/// Where the environment chosen for the next start is kept in the store.
pub const ENVIRONMENT_KEY: &str = "settings.environment";

/// What a saved pair of keys is turned into.
pub trait Connector<A> {
    /// A connection to the account for `environment` on `keys`. Nothing
    /// is asked of the broker yet.
    fn account(&self, environment: Environment, keys: &Credentials) -> Result<A, String>;

    /// Starts everything else that runs on the keys, in place of whatever
    /// ran on the ones before: the trade stream above all.
    fn start_stream(&self, environment: Environment, keys: Credentials);
}

fn environment_of(view: EnvironmentView) -> Environment {
    match view {
        EnvironmentView::Paper => Environment::Paper,
        EnvironmentView::Live => Environment::Live,
    }
}

/// A failure of the store, in its own words. They never carry a value.
fn store_failed(what: &str, error: &vega_app::ports::PortError) -> IpcError {
    IpcError::Data {
        message: format!("{what}: {}", error.message),
    }
}

fn saved(store: &impl SecretStore, environment: Environment) -> Result<bool, IpcError> {
    Credentials::load(store, environment)
        .map(|found| found.is_some())
        .map_err(|e| store_failed("The saved keys could not be read", &e))
}

/// The environment the drawer last chose, whatever keys there are.
fn chosen(store: &impl SecretStore) -> Result<Environment, IpcError> {
    let text = store
        .get(ENVIRONMENT_KEY)
        .map_err(|e| store_failed("The chosen environment could not be read", &e))?;
    Ok(match text.as_deref() {
        Some("live") => Environment::Live,
        _ => Environment::Paper,
    })
}

/// The environment to start on: live only when it was chosen and a live
/// pair is saved to trade it with; paper otherwise, and whenever the
/// store cannot be read.
pub fn startup_environment(store: &impl SecretStore) -> Environment {
    match (chosen(store), saved(store, Environment::Live)) {
        (Ok(Environment::Live), Ok(true)) => Environment::Live,
        _ => Environment::Paper,
    }
}

/// What the drawer shows.
pub fn settings<K, A>(
    shell: &Shell<K, A>,
    store: &impl SecretStore,
) -> Result<SettingsView, IpcError> {
    let live_keys = saved(store, Environment::Live)?;
    let next = match chosen(store)? {
        Environment::Live if live_keys => Environment::Live,
        _ => Environment::Paper,
    };
    Ok(SettingsView {
        environment: shell.environment().into(),
        paper_keys: saved(store, Environment::Paper)?,
        live_keys,
        connected: shell.account().is_some(),
        next_environment: next.into(),
        needs_keys: shell.account().is_none(),
        fred_key: FredKey::load(store)
            .map_err(|e| store_failed("The saved FRED key could not be read", &e))?
            .is_some(),
        rates: rates_status(shell),
    })
}

/// The rate table in use, and how the last update from FRED went.
fn rates_status<K, A>(shell: &Shell<K, A>) -> RatesStatusView {
    let table = shell.rates();
    RatesStatusView {
        source: (&table.source).into(),
        as_of: table.as_of.to_string(),
        problem: shell
            .rates_problem()
            .map(|why| format!("The rates were not updated: {why}")),
    }
}

/// Saves the FRED key in `request` and fetches the rates with it there and
/// then. A fetch that fails leaves the key saved and the table in use as
/// it was: the reply says the rates were not updated, and why.
pub async fn save_fred_key<K: Clock, A, S: RateSource>(
    shell: &Shell<K, A>,
    store: &impl SecretStore,
    dir: &Path,
    connect: impl FnOnce(&FredKey) -> Result<S, String>,
    request: &SaveFredKeyRequest,
) -> Result<SettingsView, IpcError> {
    let key = request.key.trim();
    if key.is_empty() {
        return Err(IpcError::Invalid {
            message: "Enter the FRED API key.".into(),
        });
    }
    let key = FredKey::new(key);
    key.save(store)
        .map_err(|e| store_failed("The FRED key could not be saved", &e))?;
    fetch_rates(shell, dir, connect, &key).await;
    settings(shell, store)
}

/// Fetches the rates from FRED now, on the saved key.
pub async fn update_rates<K: Clock, A, S: RateSource>(
    shell: &Shell<K, A>,
    store: &impl SecretStore,
    dir: &Path,
    connect: impl FnOnce(&FredKey) -> Result<S, String>,
) -> Result<SettingsView, IpcError> {
    let key = FredKey::load(store)
        .map_err(|e| store_failed("The saved FRED key could not be read", &e))?
        .ok_or_else(|| IpcError::Invalid {
            message: "Save a FRED API key to update the rates.".into(),
        })?;
    fetch_rates(shell, dir, connect, &key).await;
    settings(shell, store)
}

/// One fetch. How it went is kept by the shell, for [`rates_status`].
async fn fetch_rates<K: Clock, A, S: RateSource>(
    shell: &Shell<K, A>,
    dir: &Path,
    connect: impl FnOnce(&FredKey) -> Result<S, String>,
    key: &FredKey,
) {
    match connect(key) {
        Ok(source) => {
            let _ = crate::rates::update(shell, dir, &source).await;
        }
        Err(why) => shell.note_rates_problem(Some(why)),
    }
}

/// Saves the pair in `request`, and connects the account with it when it
/// is for the environment the session is on.
pub fn save_keys<K, A>(
    shell: &Shell<K, A>,
    store: &impl SecretStore,
    connector: &impl Connector<A>,
    request: &SaveKeysRequest,
) -> Result<SettingsView, IpcError> {
    let (key_id, secret_key) = (request.key_id.trim(), request.secret_key.trim());
    if key_id.is_empty() || secret_key.is_empty() {
        return Err(IpcError::Invalid {
            message: "Enter both the key ID and the secret key.".into(),
        });
    }
    let environment = environment_of(request.environment);
    let keys = Credentials::new(key_id, secret_key);
    keys.save(store, environment)
        .map_err(|e| store_failed("The keys could not be saved", &e))?;
    if environment == shell.environment() {
        let account = connector
            .account(environment, &keys)
            .map_err(|message| IpcError::Data {
                message: format!(
                    "The keys are saved, but the account could not be connected: {message}"
                ),
            })?;
        shell.connect(account);
        connector.start_stream(environment, keys);
    }
    settings(shell, store)
}

/// Chooses the environment the next session starts on. Live is refused
/// unless a live pair is saved.
pub fn choose_environment<K, A>(
    shell: &Shell<K, A>,
    store: &impl SecretStore,
    environment: EnvironmentView,
) -> Result<SettingsView, IpcError> {
    let environment = environment_of(environment);
    if environment == Environment::Live && !saved(store, Environment::Live)? {
        return Err(IpcError::Invalid {
            message: "Save live API keys before choosing live.".into(),
        });
    }
    store
        .set(ENVIRONMENT_KEY, environment.as_str())
        .map_err(|e| store_failed("The choice could not be saved", &e))?;
    settings(shell, store)
}
