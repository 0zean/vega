//! Where the desktop app keeps API keys: the operating system's keychain
//! (Credential Manager on Windows, Keychain on macOS).
//!
//! Debug builds can also read paper keys from a `.env` file, for working on
//! the app without saving keys first. Release builds contain no code that
//! reads `.env` at all.

use std::path::Path;

use vega_app::ports::{PortError, SecretStore};
use vega_app::secrets::Credentials;
use vega_domain::Environment;

/// [`SecretStore`] in the operating system's keychain, under one service
/// name.
#[derive(Debug, Clone)]
pub struct KeyringStore {
    service: String,
}

impl KeyringStore {
    /// The service name the app's own entries live under.
    pub const SERVICE: &'static str = "vega";

    pub fn new(service: impl Into<String>) -> Self {
        Self {
            service: service.into(),
        }
    }

    fn entry(&self, key: &str) -> Result<keyring::Entry, PortError> {
        keyring::Entry::new(&self.service, key).map_err(keychain_error)
    }
}

impl SecretStore for KeyringStore {
    fn get(&self, key: &str) -> Result<Option<String>, PortError> {
        match self.entry(key)?.get_password() {
            Ok(value) => Ok(Some(value)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(keychain_error(e)),
        }
    }

    fn set(&self, key: &str, value: &str) -> Result<(), PortError> {
        self.entry(key)?.set_password(value).map_err(keychain_error)
    }

    fn delete(&self, key: &str) -> Result<(), PortError> {
        match self.entry(key)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(keychain_error(e)),
        }
    }
}

/// The keychain's error in words, never carrying the stored bytes.
fn keychain_error(error: keyring::Error) -> PortError {
    match error {
        keyring::Error::BadEncoding(_) => PortError::new("keychain: the stored value is not text"),
        other => PortError::new(format!("keychain: {other}")),
    }
}

/// The credentials to start with for `environment`: whatever the keychain
/// holds, and failing that, in debug builds only, paper keys from `.env` in
/// `dotenv_dir`. Live keys never come from a file.
pub fn startup_credentials(
    store: &impl SecretStore,
    environment: Environment,
    dotenv_dir: &Path,
) -> Result<Option<Credentials>, PortError> {
    if let Some(saved) = Credentials::load(store, environment)? {
        return Ok(Some(saved));
    }
    #[cfg(debug_assertions)]
    if environment == Environment::Paper {
        return dotenv::credentials(&dotenv_dir.join(".env"));
    }
    #[cfg(not(debug_assertions))]
    let _ = dotenv_dir;
    Ok(None)
}

/// Where [`startup_credentials`] looks for `.env`: the workspace root in a
/// debug build. A release build never reads `.env`, and does not embed the
/// build machine's paths either, so there it is empty.
pub fn dotenv_dir() -> std::path::PathBuf {
    #[cfg(debug_assertions)]
    return Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    #[cfg(not(debug_assertions))]
    return std::path::PathBuf::new();
}

#[cfg(debug_assertions)]
mod dotenv {
    //! A `.env` reader for the two variables Alpaca's own tools use:
    //! `APCA_API_KEY_ID` and `APCA_API_SECRET_KEY`. Every other line is
    //! skipped unread, and nothing from the file is ever logged.

    use std::path::Path;

    use vega_app::ports::PortError;
    use vega_app::secrets::Credentials;

    const KEY_ID: &str = "APCA_API_KEY_ID";
    const SECRET_KEY: &str = "APCA_API_SECRET_KEY";

    pub fn credentials(path: &Path) -> Result<Option<Credentials>, PortError> {
        let text = match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(PortError::new(format!(".env could not be read: {e}"))),
        };
        let (mut key_id, mut secret_key) = (None, None);
        for line in text.lines() {
            let line = line.trim();
            let line = line.strip_prefix("export ").unwrap_or(line);
            let Some((name, value)) = line.split_once('=') else {
                continue;
            };
            let slot = match name.trim() {
                KEY_ID => &mut key_id,
                SECRET_KEY => &mut secret_key,
                _ => continue,
            };
            *slot = Some(unquote(value.trim()).to_string());
        }
        match (key_id, secret_key) {
            (Some(key_id), Some(secret_key)) => Ok(Some(Credentials::new(key_id, secret_key))),
            (None, None) => Ok(None),
            _ => Err(PortError::new(format!(
                ".env sets only one of {KEY_ID} and {SECRET_KEY}"
            ))),
        }
    }

    fn unquote(value: &str) -> &str {
        for quote in ['"', '\''] {
            if let Some(inner) = value
                .strip_prefix(quote)
                .and_then(|v| v.strip_suffix(quote))
            {
                return inner;
            }
        }
        value
    }
}
