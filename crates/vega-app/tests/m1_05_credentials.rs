//! Plan unit M1-05, checks 1 and 2: the secret store and credentials.
//! Check numbers refer to docs/PLAN.md. The compile-fail half of check 2 is
//! the doctest on `secrets::m1_05_credentials_cannot_be_serialised`.

use vega_app::ports::SecretStore;
use vega_app::secrets::Credentials;
use vega_domain::Environment;
use vega_testkit::fakes::MemorySecretStore;

const KEY_ID: &str = "PKTEST7Q2M4V9X1Z3B5N";
const SECRET_KEY: &str = "tEsTsEcReT9f8e7d6c5b4a3F2E1D0C9B8A7f6e5d";

// Check 1

#[test]
fn m1_05_secret_store_fake_round_trips_and_a_missing_key_is_none() {
    let store = MemorySecretStore::default();

    assert_eq!(store.get("absent").unwrap(), None);
    store.set("alpaca.paper.key_id", "first").unwrap();
    assert_eq!(
        store.get("alpaca.paper.key_id").unwrap().as_deref(),
        Some("first")
    );
    store.set("alpaca.paper.key_id", "second").unwrap();
    assert_eq!(
        store.get("alpaca.paper.key_id").unwrap().as_deref(),
        Some("second")
    );
    store.delete("alpaca.paper.key_id").unwrap();
    assert_eq!(store.get("alpaca.paper.key_id").unwrap(), None);
    // Deleting what is not there is not an error.
    store.delete("alpaca.paper.key_id").unwrap();
}

#[test]
fn m1_05_credentials_save_load_and_forget_per_environment() {
    let store = MemorySecretStore::default();
    let paper = Credentials::new(KEY_ID, SECRET_KEY);
    let live = Credentials::new("AKLIVE", "livesecret");

    assert_eq!(Credentials::load(&store, Environment::Paper).unwrap(), None);
    paper.save(&store, Environment::Paper).unwrap();
    live.save(&store, Environment::Live).unwrap();

    assert_eq!(
        Credentials::load(&store, Environment::Paper).unwrap(),
        Some(paper.clone())
    );
    assert_eq!(
        Credentials::load(&store, Environment::Live).unwrap(),
        Some(live)
    );
    assert_eq!(
        store.keys(),
        [
            "alpaca.live.key_id",
            "alpaca.live.secret_key",
            "alpaca.paper.key_id",
            "alpaca.paper.secret_key",
        ]
    );

    Credentials::forget(&store, Environment::Live).unwrap();
    assert_eq!(Credentials::load(&store, Environment::Live).unwrap(), None);
    assert_eq!(
        Credentials::load(&store, Environment::Paper).unwrap(),
        Some(paper)
    );
}

#[test]
fn m1_05_half_a_saved_pair_is_an_error() {
    let store = MemorySecretStore::default();
    store.set("alpaca.paper.key_id", KEY_ID).unwrap();

    let error = Credentials::load(&store, Environment::Paper).unwrap_err();
    assert!(error.message.contains("half"), "{error}");
    assert!(!error.message.contains(KEY_ID), "{error}");
}

// Check 2

#[test]
fn m1_05_credentials_print_as_stars_under_debug_and_display() {
    let credentials = Credentials::new(KEY_ID, SECRET_KEY);

    assert_eq!(format!("{credentials:?}"), "***");
    assert_eq!(format!("{credentials:#?}"), "***");
    assert_eq!(format!("{credentials}"), "***");
    assert_eq!(credentials.to_string(), "***");
    // Inside another value's Debug, too.
    let nested = format!("{:?}", Some(&credentials));
    assert!(
        !nested.contains(KEY_ID) && !nested.contains(SECRET_KEY),
        "{nested}"
    );
}

#[test]
fn m1_05_the_store_fake_never_prints_values() {
    let store = MemorySecretStore::default();
    Credentials::new(KEY_ID, SECRET_KEY)
        .save(&store, Environment::Paper)
        .unwrap();
    let printed = format!("{store:?}");
    assert!(
        !printed.contains(KEY_ID) && !printed.contains(SECRET_KEY),
        "{printed}"
    );
}
