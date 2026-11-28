//! Broker credentials: held in memory as briefly and as quietly as possible.

use std::fmt;

use vega_domain::Environment;

use crate::ports::{PortError, SecretStore};

/// An API key pair for one environment.
///
/// It never prints: `Debug` and `Display` both show `***`. It deliberately
/// implements neither `Serialize` nor `Deserialize`, so it cannot end up in
/// a log line, an IPC message or a file by accident; the only way out is
/// [`Credentials::key_id`] and [`Credentials::secret_key`], read by the
/// adapter that signs requests.
#[derive(Clone, PartialEq, Eq)]
pub struct Credentials {
    key_id: String,
    secret_key: String,
}

impl Credentials {
    pub fn new(key_id: impl Into<String>, secret_key: impl Into<String>) -> Self {
        Self {
            key_id: key_id.into(),
            secret_key: secret_key.into(),
        }
    }

    /// The key id, for the adapter's auth header. Never log it.
    pub fn key_id(&self) -> &str {
        &self.key_id
    }

    /// The secret, for the adapter's auth header. Never log it.
    pub fn secret_key(&self) -> &str {
        &self.secret_key
    }

    /// The pair saved for `environment`, if any. Half a pair is an error:
    /// something wrote one and failed before the other.
    pub fn load(
        store: &impl SecretStore,
        environment: Environment,
    ) -> Result<Option<Self>, PortError> {
        let key_id = store.get(&store_key(environment, KEY_ID))?;
        let secret_key = store.get(&store_key(environment, SECRET_KEY))?;
        match (key_id, secret_key) {
            (Some(key_id), Some(secret_key)) => Ok(Some(Self::new(key_id, secret_key))),
            (None, None) => Ok(None),
            _ => Err(PortError::new(format!(
                "only half of the {} key pair is saved; enter both again",
                environment.as_str()
            ))),
        }
    }

    /// Saves the pair for `environment`, replacing any already there.
    pub fn save(
        &self,
        store: &impl SecretStore,
        environment: Environment,
    ) -> Result<(), PortError> {
        store.set(&store_key(environment, KEY_ID), &self.key_id)?;
        store.set(&store_key(environment, SECRET_KEY), &self.secret_key)
    }

    /// Removes the pair for `environment`.
    pub fn forget(store: &impl SecretStore, environment: Environment) -> Result<(), PortError> {
        store.delete(&store_key(environment, KEY_ID))?;
        store.delete(&store_key(environment, SECRET_KEY))
    }
}

const KEY_ID: &str = "key_id";
const SECRET_KEY: &str = "secret_key";

/// Where one half of a pair lives in the store: `alpaca.paper.key_id`.
fn store_key(environment: Environment, part: &str) -> String {
    format!("alpaca.{}.{part}", environment.as_str())
}

impl fmt::Debug for Credentials {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("***")
    }
}

impl fmt::Display for Credentials {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("***")
    }
}

/// Plan unit M1-05, check 2: `Credentials` cannot be serialised. This
/// doctest must fail to compile:
///
/// ```compile_fail
/// fn serialisable<T: serde::Serialize>() {}
/// serialisable::<vega_app::secrets::Credentials>();
/// ```
///
/// The same lines compile for a type that is serialisable, so the failure
/// above is about `Credentials` and nothing else:
///
/// ```
/// fn serialisable<T: serde::Serialize>() {}
/// serialisable::<vega_domain::Environment>();
/// ```
#[allow(dead_code)]
fn m1_05_credentials_cannot_be_serialised() {}
