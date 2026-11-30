//! Plan unit M1-10: real payloads recorded by the account owner with
//! `cargo run -p vega-alpaca --example record -- UVXY`. Check numbers refer
//! to docs/PLAN.md.
//!
//! Most checks read the files under `fixtures/alpaca/recorded/`; the rest
//! check the scanner and the redaction the recorder relies on.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use vega_alpaca::http::{HttpRequest, HttpResponse, Transport, TransportError};
use vega_alpaca::mapping::{self, MappingError, Problem};
use vega_alpaca::record::{self, RecordingTransport, Suspect};
use vega_app::chain::{Series, build_chain};
use vega_domain::Symbol;

fn alpaca_fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/alpaca")
}

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

fn parse(text: &str) -> Value {
    serde_json::from_str(text).unwrap()
}

/// One underlying's recording.
struct Recording {
    underlying: Symbol,
    snapshots: Vec<(String, String)>,
    contracts: Vec<(String, String)>,
    stock: String,
    summary: Value,
}

/// Every `.json` file under `recorded/`, by name.
fn recorded_files() -> Vec<(String, String)> {
    let dir = alpaca_fixtures().join("recorded");
    let entries = std::fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("{}: {e}; run the M1-10 probe first", dir.display()));
    let mut files: Vec<(String, String)> = entries
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .map(|p| {
            (
                p.file_name().unwrap().to_string_lossy().into_owned(),
                read(&p),
            )
        })
        .collect();
    files.sort();
    assert!(
        !files.is_empty(),
        "no recorded files; run the M1-10 probe first"
    );
    files
}

/// The numbered pages `{underlying}_{kind}_{n}.json`, in page order.
fn pages(files: &[(String, String)], underlying: &str, kind: &str) -> Vec<(String, String)> {
    let prefix = format!("{underlying}_{kind}_");
    let mut found: Vec<(u32, String, String)> = files
        .iter()
        .filter_map(|(name, text)| {
            let n = name
                .strip_prefix(&prefix)?
                .strip_suffix(".json")?
                .parse()
                .ok()?;
            Some((n, name.clone(), text.clone()))
        })
        .collect();
    found.sort();
    found
        .into_iter()
        .map(|(_, name, text)| (name, text))
        .collect()
}

fn recordings() -> Vec<Recording> {
    let files = recorded_files();
    let found: Vec<Recording> = files
        .iter()
        .filter_map(|(name, text)| {
            let underlying = name.strip_suffix("_summary.json")?;
            // Recordings are named by ticker, in capitals; the order probes'
            // files (`order_summary.json`, M1-11) share the folder.
            if !underlying
                .chars()
                .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '.')
            {
                return None;
            }
            let stock = files
                .iter()
                .find(|(n, _)| *n == format!("{underlying}_stock_snapshot.json"))
                .map(|(_, t)| t.clone())
                .unwrap_or_else(|| panic!("{underlying} has no stock snapshot"));
            Some(Recording {
                underlying: Symbol::parse(underlying).unwrap(),
                snapshots: pages(&files, underlying, "snapshots"),
                contracts: pages(&files, underlying, "contracts"),
                stock,
                summary: parse(text),
            })
        })
        .collect();
    assert!(!found.is_empty(), "no `<SYMBOL>_summary.json` recorded");
    found
}

fn recorded_account() -> String {
    read(&alpaca_fixtures().join("recorded/account.json"))
}

/// As in M1-01: an unknown member, holding every JSON kind, added to every
/// object except the snapshots map, whose keys are symbols.
fn add_unknown_fields(value: &mut Value, is_symbol_map: bool) {
    match value {
        Value::Object(map) => {
            for (key, member) in map.iter_mut() {
                add_unknown_fields(member, key == "snapshots");
            }
            if !is_symbol_map {
                map.insert(
                    "vegaUnknownField".to_string(),
                    json!({ "n": 1.5, "s": "x", "a": [null, true, {}], "o": { "deep": [] } }),
                );
            }
        }
        Value::Array(items) => items.iter_mut().for_each(|v| add_unknown_fields(v, false)),
        _ => {}
    }
}

fn without(text: &str, pointer: &str) -> String {
    let mut value = parse(text);
    let (parent, key) = pointer.rsplit_once('/').unwrap();
    let removed = match value.pointer_mut(parent) {
        Some(Value::Object(map)) => map.remove(key),
        Some(Value::Array(items)) => Some(items.remove(key.parse().unwrap())),
        _ => None,
    };
    assert!(removed.is_some(), "nothing at {pointer}");
    value.to_string()
}

fn missing(field: String) -> MappingError {
    MappingError {
        field,
        problem: Problem::Missing,
    }
}

#[test]
fn m1_10_every_recorded_page_maps() {
    for r in recordings() {
        assert!(
            !r.snapshots.is_empty(),
            "{}: no snapshot pages",
            r.underlying
        );
        assert!(
            !r.contracts.is_empty(),
            "{}: no contract pages",
            r.underlying
        );
        for (name, text) in &r.snapshots {
            mapping::snapshots_page(text).unwrap_or_else(|e| panic!("{name}: {e}"));
        }
        for (name, text) in &r.contracts {
            mapping::contracts_page(text).unwrap_or_else(|e| panic!("{name}: {e}"));
        }
        mapping::stock_snapshot(&r.stock).unwrap_or_else(|e| panic!("stock snapshot: {e}"));
    }
    mapping::account(&recorded_account()).unwrap();
}

#[test]
fn m1_10_m1_01_unknown_fields_are_ignored_on_recorded_pages() {
    for r in recordings() {
        for (name, text) in &r.snapshots {
            let mut value = parse(text);
            add_unknown_fields(&mut value, false);
            assert_eq!(
                mapping::snapshots_page(&value.to_string()).unwrap(),
                mapping::snapshots_page(text).unwrap(),
                "{name}"
            );
        }
        for (name, text) in &r.contracts {
            let mut value = parse(text);
            add_unknown_fields(&mut value, false);
            assert_eq!(
                mapping::contracts_page(&value.to_string()).unwrap(),
                mapping::contracts_page(text).unwrap(),
                "{name}"
            );
        }
    }
    let account = recorded_account();
    let mut value = parse(&account);
    add_unknown_fields(&mut value, false);
    assert_eq!(
        mapping::account(&value.to_string()).unwrap(),
        mapping::account(&account).unwrap()
    );
}

#[test]
fn m1_10_m1_01_missing_required_field_is_named_on_recorded_records() {
    for r in recordings() {
        let (_, page) = &r.snapshots[0];
        let value = parse(page);
        let snapshots = value["snapshots"].as_object().unwrap();
        let (symbol, first) = snapshots.iter().next().expect("a snapshot");
        let mut fields = vec![
            "latestQuote",
            "latestQuote/bp",
            "latestQuote/ap",
            "latestQuote/t",
        ];
        if first.get("greeks").is_some_and(|g| !g.is_null()) {
            fields.extend([
                "greeks/delta",
                "greeks/gamma",
                "greeks/theta",
                "greeks/vega",
                "greeks/rho",
            ]);
        }
        for field in fields {
            let pointer = format!("/snapshots/{symbol}/{field}");
            assert_eq!(
                mapping::snapshots_page(&without(page, &pointer)),
                Err(missing(format!(
                    "snapshots.{symbol}.{}",
                    field.replace('/', ".")
                ))),
                "removed {pointer}"
            );
        }

        let (_, page) = &r.contracts[0];
        for name in [
            "symbol",
            "underlying_symbol",
            "expiration_date",
            "type",
            "style",
            "strike_price",
            "multiplier",
            "deliverables",
        ] {
            let pointer = format!("/option_contracts/0/{name}");
            assert_eq!(
                mapping::contracts_page(&without(page, &pointer)),
                Err(missing(format!("option_contracts[0].{name}"))),
                "removed {pointer}"
            );
        }
    }
    let account = recorded_account();
    for name in ["cash", "equity", "last_equity", "buying_power"] {
        assert_eq!(
            mapping::account(&without(&account, &format!("/{name}"))),
            Err(missing(name.to_string()))
        );
    }
}

#[test]
fn m1_10_recorded_chain_joins_into_a_live_chain() {
    for r in recordings() {
        let snapshots = r
            .snapshots
            .iter()
            .flat_map(|(_, t)| mapping::snapshots_page(t).unwrap().items)
            .collect();
        let contracts = r
            .contracts
            .iter()
            .flat_map(|(_, t)| mapping::contracts_page(t).unwrap().items)
            .collect();
        let spot = mapping::stock_snapshot(&r.stock).unwrap();
        let (listing, _) = mapping::chain_listing(r.underlying.clone(), spot, snapshots, contracts);
        assert!(
            !listing.entries.is_empty(),
            "{}: nothing joined",
            r.underlying
        );
        let chain =
            build_chain(listing, Series::All).unwrap_or_else(|e| panic!("{}: {e}", r.underlying));
        assert!(chain.snapshot.expiries().len() > 0, "{}", r.underlying);
    }
}

#[test]
fn m1_10_recorded_files_hold_no_keys_or_account_numbers() {
    for (name, text) in recorded_files() {
        let findings = record::scan(&text).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert!(findings.is_empty(), "{name}: {findings:?}");
    }
    let account = parse(&recorded_account());
    assert_eq!(account["id"], record::ZERO_ID);
    assert_eq!(account["account_number"], record::REDACTED);
}

#[test]
fn m1_10_recorded_summary_matches_the_pages() {
    for r in recordings() {
        let snapshots: Vec<_> = r
            .snapshots
            .iter()
            .map(|(_, t)| mapping::snapshots_page(t).unwrap())
            .collect();
        let contracts: Vec<_> = r
            .contracts
            .iter()
            .map(|(_, t)| mapping::contracts_page(t).unwrap())
            .collect();
        let items = snapshots.iter().flat_map(|p| &p.items);
        let listed = contracts.iter().flat_map(|p| &p.items);
        let s = &r.summary;
        assert_eq!(s["errors"], json!([]), "{}", r.underlying);
        assert_eq!(s["snapshot_pages"], json!(r.snapshots.len()));
        assert_eq!(s["contract_pages"], json!(r.contracts.len()));
        assert_eq!(s["snapshots"], json!(items.clone().count()));
        assert_eq!(
            s["snapshots_without_greeks"],
            json!(items.clone().filter(|i| i.greeks.is_none()).count())
        );
        assert_eq!(
            s["snapshots_without_iv"],
            json!(items.filter(|i| i.implied_volatility.is_none()).count())
        );
        assert_eq!(s["contracts"], json!(listed.clone().count()));
        assert_eq!(
            s["contracts_nonstandard"],
            json!(listed.filter(|i| !i.contract.is_standard()).count())
        );
    }
}

/// Finds what the scan flags in `value`.
fn suspects(value: Value) -> Vec<(String, Suspect)> {
    record::scan(&value.to_string())
        .unwrap()
        .into_iter()
        .map(|f| (f.pointer, f.suspect))
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect()
}

#[test]
fn m1_10_scan_flags_key_ids_secret_keys_and_account_numbers() {
    // Invented values in the shapes Alpaca uses; none is a real key.
    let key_id = format!("PK{}", "7Q2M9XW4T1ZB8C3N5RJA");
    let secret = "aB3dE5fG7hJ9kL2mN4pQ6rS8tU0vW1xY3zA5bC7d";
    let paper_account = "PA3J7K9L2M4N";
    assert_eq!(
        suspects(json!({
            "key": key_id,
            "nested": [{ "secret": secret }],
            "message": format!("key {key_id} was refused"),
            "number": paper_account,
            "digits": "312849017",
            "account_number": "anything",
        })),
        vec![
            ("/account_number".to_string(), Suspect::Unredacted),
            ("/digits".to_string(), Suspect::AccountNumber),
            ("/key".to_string(), Suspect::KeyId),
            ("/message".to_string(), Suspect::KeyId),
            ("/nested/0/secret".to_string(), Suspect::SecretKey),
            ("/number".to_string(), Suspect::AccountNumber),
        ]
    );
}

#[test]
fn m1_10_scan_passes_option_symbols_ids_and_page_tokens() {
    assert_eq!(
        suspects(json!({
            "snapshots": { "PKG261218C00100000": { "symbol": "PAAS261218P00010000" } },
            "id": "3f6c2a9e-41d8-4b7a-9c55-0e1f2a3b4c5d",
            "account_number": "REDACTED",
            "account_id": null,
            "t": "2026-11-27T21:14:03.123456789Z",
            "next_page_token": "aB3dE5fG7hJ9kL2mN4pQ6rS8tU0vW1xY3zA5bC7d",
            "strike_price": "25",
        })),
        vec![]
    );
}

#[test]
fn m1_10_scan_finds_nothing_in_the_hand_written_payloads() {
    let mut scanned = 0;
    for entry in std::fs::read_dir(alpaca_fixtures()).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_some_and(|x| x == "json") {
            let findings = record::scan(&read(&path)).unwrap();
            assert!(findings.is_empty(), "{}: {findings:?}", path.display());
            scanned += 1;
        }
    }
    assert!(scanned >= 7, "only {scanned} files scanned");
}

#[test]
fn m1_10_redaction_blanks_account_identifiers_and_keeps_every_figure() {
    let mut value = parse(&read(&alpaca_fixtures().join("account.json")));
    value["id"] = json!("3f6c2a9e-41d8-4b7a-9c55-0e1f2a3b4c5d");
    value["account_number"] = json!("PA3J7K9L2M4N");
    let unredacted = value.to_string();
    assert!(!record::scan(&unredacted).unwrap().is_empty());

    let redacted = record::redact_account(&unredacted).unwrap();
    assert_eq!(record::scan(&redacted).unwrap(), vec![]);
    let back = parse(&redacted);
    assert_eq!(back["id"], record::ZERO_ID);
    assert_eq!(back["account_number"], record::REDACTED);
    assert!(!redacted.contains("3f6c2a9e") && !redacted.contains("PA3J7K9L2M4N"));
    assert_eq!(
        mapping::account(&redacted).unwrap(),
        mapping::account(&unredacted).unwrap()
    );
    let (mut before, mut after) = (parse(&unredacted), back);
    for name in ["id", "account_number"] {
        before.as_object_mut().unwrap().remove(name);
        after.as_object_mut().unwrap().remove(name);
    }
    assert_eq!(before, after, "only the identifiers change");
}

/// Answers each request with the next status in turn.
struct Scripted(std::sync::Mutex<Vec<u16>>);

impl Transport for Scripted {
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse, TransportError> {
        let status = self.0.lock().unwrap().remove(0);
        Ok(HttpResponse {
            status,
            body: format!("{{\"path\":\"{}\"}}", request.url.path()),
        })
    }
}

#[tokio::test]
async fn m1_10_recording_transport_keeps_every_response_in_order() {
    let (transport, recordings) = RecordingTransport::new(Scripted(vec![429, 200].into()));
    for path in ["/a", "/b"] {
        let request = HttpRequest::get(
            format!("https://example.test{path}").parse().unwrap(),
            Vec::new(),
        );
        transport.send(request).await.unwrap();
    }
    let seen: Vec<_> = recordings
        .all()
        .into_iter()
        .map(|r| (r.url.path().to_string(), r.status, r.body))
        .collect();
    assert_eq!(
        seen,
        vec![
            ("/a".to_string(), 429, "{\"path\":\"/a\"}".to_string()),
            ("/b".to_string(), 200, "{\"path\":\"/b\"}".to_string()),
        ]
    );
}
