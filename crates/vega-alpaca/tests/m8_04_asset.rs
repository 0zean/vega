//! Plan unit M8-04, the adapter's side of check 3: the broker's record of
//! whether a stock can be borrowed and sold short (`GET /v2/assets/{symbol}`).
//! The payload is hand-written from Alpaca's documented asset fields; no
//! probe has recorded a real one. The shell's side is
//! `apps/desktop/src-tauri/tests/m8_04_hedge_model.rs`.

use std::sync::{Arc, Mutex};

use serde_json::{Value, json};
use vega_alpaca::http::{HttpRequest, HttpResponse, Method, Transport, TransportError};
use vega_alpaca::mapping;
use vega_alpaca::{Credentials, RestClient, RestConfig};
use vega_app::ports::{AccountSource, AssetRecord};
use vega_domain::{Environment, Symbol};

const ASSET: &str = include_str!("../../../fixtures/alpaca/asset.json");

fn uvxy() -> Symbol {
    Symbol::parse("UVXY").unwrap()
}

fn with(changes: Value) -> String {
    let mut asset: Value = serde_json::from_str(ASSET).unwrap();
    for (key, value) in changes.as_object().unwrap() {
        asset[key] = value.clone();
    }
    asset.to_string()
}

#[test]
fn m8_04_an_asset_that_is_not_easy_to_borrow_maps_as_not_borrowable() {
    let record = mapping::asset(ASSET, &uvxy()).unwrap();
    assert_eq!(
        record,
        AssetRecord {
            shortable: true,
            easy_to_borrow: false,
        }
    );
    assert!(!record.borrowable());
}

#[test]
fn m8_04_borrowable_needs_both_flags() {
    let record = |shortable: bool, easy: bool| {
        mapping::asset(
            &with(json!({ "shortable": shortable, "easy_to_borrow": easy })),
            &uvxy(),
        )
        .unwrap()
    };
    assert!(record(true, true).borrowable());
    assert!(!record(true, false).borrowable());
    assert!(!record(false, true).borrowable());
    assert!(!record(false, false).borrowable());
}

#[test]
fn m8_04_a_missing_flag_or_another_symbols_record_is_refused_not_guessed() {
    for field in ["shortable", "easy_to_borrow", "symbol"] {
        let mut asset: Value = serde_json::from_str(ASSET).unwrap();
        asset.as_object_mut().unwrap().remove(field);
        let refused = mapping::asset(&asset.to_string(), &uvxy()).unwrap_err();
        assert!(refused.to_string().contains(field), "{field}: {refused}");
    }
    let other = mapping::asset(&with(json!({ "symbol": "VXX" })), &uvxy()).unwrap_err();
    assert!(other.to_string().contains("VXX"), "{other}");
    assert!(mapping::asset("not json", &uvxy()).is_err());
}

/// A broker that answers every request with the asset payload.
#[derive(Clone, Default)]
struct Assets(Arc<Mutex<Vec<HttpRequest>>>);

impl Transport for Assets {
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse, TransportError> {
        self.0.lock().unwrap().push(request);
        Ok(HttpResponse {
            status: 200,
            body: ASSET.to_string(),
        })
    }
}

#[tokio::test]
async fn m8_04_the_client_reads_the_asset_from_the_trading_host() {
    let net = Assets::default();
    let client = RestClient::new(
        net.clone(),
        Credentials::new("key", "secret"),
        RestConfig::alpaca(Environment::Paper),
    );
    let record = AccountSource::asset(&client, &uvxy()).await.unwrap();
    assert!(!record.easy_to_borrow);
    let asked = net.0.lock().unwrap();
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0].method, Method::Get);
    assert_eq!(asked[0].url.path(), "/v2/assets/UVXY");
    assert!(asked[0].url.host_str().unwrap().contains("paper-api"));
}
