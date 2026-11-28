//! Plan unit M1-05, checks 4 and 5: `.env` in debug builds only, and the
//! keychain probe. Check numbers refer to docs/PLAN.md.
//!
//! Check 4 has two halves. The debug half runs with every `cargo test`. The
//! release half is ignored there and run by `verify --full`, which runs
//! ignored tests named `…_release_…` in release mode: the same call, with a
//! `.env` file present, must find nothing.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use vega_app::ports::{PortError, SecretStore};
#[cfg(debug_assertions)]
use vega_app::secrets::Credentials;
use vega_desktop::secrets::{KeyringStore, startup_credentials};
use vega_domain::Environment;

const KEY_ID: &str = "PKTESTDOTENV00000001";
const SECRET_KEY: &str = "dotenvsecret0000000000000000000000000002";

/// The secret store, in memory. (`vega-testkit` is not a dependency of the
/// shell, so this test keeps its own.)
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

/// A fresh directory holding `.env` with `contents`, removed on drop.
struct DotEnvDir(PathBuf);

impl DotEnvDir {
    fn new(name: &str, contents: Option<&str>) -> Self {
        let dir = std::env::temp_dir().join(format!("vega-m1-05-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        if let Some(contents) = contents {
            std::fs::write(dir.join(".env"), contents).unwrap();
        }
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

fn dotenv_text() -> String {
    format!(
        "# Alpaca paper keys\nFRED_API_KEY=unrelated\nAPCA_API_KEY_ID={KEY_ID}\nexport APCA_API_SECRET_KEY=\"{SECRET_KEY}\"\n"
    )
}

// Check 4, debug half

#[cfg(debug_assertions)]
#[test]
fn m1_05_debug_build_reads_paper_keys_from_dotenv() {
    let dir = DotEnvDir::new("debug", Some(&dotenv_text()));
    let empty = Memory::default();

    let found = startup_credentials(&empty, Environment::Paper, dir.path()).unwrap();
    assert_eq!(found, Some(Credentials::new(KEY_ID, SECRET_KEY)));

    // Live keys never come from a file.
    assert_eq!(
        startup_credentials(&empty, Environment::Live, dir.path()).unwrap(),
        None
    );
}

#[cfg(debug_assertions)]
#[test]
fn m1_05_saved_keys_win_over_dotenv_and_a_missing_file_is_no_keys() {
    let dir = DotEnvDir::new("precedence", Some(&dotenv_text()));
    let store = Memory::default();
    let saved = Credentials::new("PKSAVED", "savedsecret");
    saved.save(&store, Environment::Paper).unwrap();
    assert_eq!(
        startup_credentials(&store, Environment::Paper, dir.path()).unwrap(),
        Some(saved)
    );

    let nothing = DotEnvDir::new("absent", None);
    assert_eq!(
        startup_credentials(&Memory::default(), Environment::Paper, nothing.path()).unwrap(),
        None
    );
}

#[cfg(debug_assertions)]
#[test]
fn m1_05_dotenv_with_half_a_pair_is_an_error_that_names_no_value() {
    let dir = DotEnvDir::new("half", Some(&format!("APCA_API_KEY_ID='{KEY_ID}'\n")));
    let error =
        startup_credentials(&Memory::default(), Environment::Paper, dir.path()).unwrap_err();
    assert!(error.message.contains("APCA_API_SECRET_KEY"), "{error}");
    assert!(!error.message.contains(KEY_ID), "{error}");
}

// Check 4, release half

// Compiled only into release builds, and ignored there so that only the
// release step of `verify --full` runs it.
#[cfg(not(debug_assertions))]
#[test]
#[ignore = "release only: `verify --full` runs it with `--release`"]
fn m1_05_release_build_ignores_dotenv() {
    let dir = DotEnvDir::new("release", Some(&dotenv_text()));
    assert_eq!(
        startup_credentials(&Memory::default(), Environment::Paper, dir.path()).unwrap(),
        None
    );
}

// Check 5, probe

/// Run by the account owner on Windows:
/// `cargo test -p vega-desktop --test m1_05_secrets -- --ignored probe`.
/// It writes a dummy value under the service `vega-probe`, reads it back and
/// deletes it. Nothing else in the keychain is touched.
#[test]
#[ignore = "probe: uses the operating system's keychain"]
fn m1_05_probe_keyring_round_trip() {
    let store = KeyringStore::new("vega-probe");
    let key = "m1-05-dummy";
    store.delete(key).unwrap();
    assert_eq!(store.get(key).unwrap(), None);

    store.set(key, "dummy value").unwrap();
    assert_eq!(store.get(key).unwrap().as_deref(), Some("dummy value"));

    store.delete(key).unwrap();
    assert_eq!(store.get(key).unwrap(), None);
}
