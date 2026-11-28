//! Plan unit M1-10, a probe run by the account owner: records Alpaca's real
//! payloads for one underlying into `fixtures/alpaca/recorded/`.
//!
//! ```text
//! cargo run -p vega-alpaca --example record -- UVXY
//! cargo run -p vega-alpaca --example record -- UVXY --feed indicative --stock-feed iex
//! ```
//!
//! It reads the paper keys from `APCA_API_KEY_ID` and `APCA_API_SECRET_KEY`,
//! or failing that from `.env` at the repository root, and only ever talks
//! to the paper trading host. It saves every page of the option snapshots
//! and contracts, the stock snapshot, and the account with its identifiers
//! redacted, then prints the counts the plan's change log records. Nothing
//! from `.env`, and no key, is ever printed or written.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use serde_json::{Value, json};
use vega_alpaca::http::ReqwestTransport;
use vega_alpaca::mapping::{self, ListedContract, OptionSnapshot, UnderlyingTrade};
use vega_alpaca::record::{self, Recorded, RecordingTransport};
use vega_alpaca::{Credentials, Listing, OptionFeed, RestClient, RestConfig, StockFeed};
use vega_domain::{Environment, NaiveDate, OccSymbol, Symbol};

const KEY_ID: &str = "APCA_API_KEY_ID";
const SECRET_KEY: &str = "APCA_API_SECRET_KEY";

struct Args {
    underlying: Symbol,
    feed: OptionFeed,
    stock_feed: StockFeed,
}

fn usage() -> String {
    "usage: record [SYMBOL] [--feed opra|indicative] [--stock-feed sip|iex]".to_string()
}

fn parse_args() -> Result<Args, String> {
    let mut underlying = None;
    let mut feed = OptionFeed::Opra;
    let mut stock_feed = StockFeed::Sip;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--feed" => {
                feed = match args.next().as_deref() {
                    Some("opra") => OptionFeed::Opra,
                    Some("indicative") => OptionFeed::Indicative,
                    _ => return Err(usage()),
                }
            }
            "--stock-feed" => {
                stock_feed = match args.next().as_deref() {
                    Some("sip") => StockFeed::Sip,
                    Some("iex") => StockFeed::Iex,
                    _ => return Err(usage()),
                }
            }
            "-h" | "--help" => return Err(usage()),
            symbol if underlying.is_none() => {
                underlying = Some(Symbol::parse(symbol).map_err(|e| format!("{symbol}: {e}"))?);
            }
            _ => return Err(usage()),
        }
    }
    Ok(Args {
        underlying: match underlying {
            Some(symbol) => symbol,
            None => Symbol::parse("UVXY").expect("a valid symbol"),
        },
        feed,
        stock_feed,
    })
}

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The paper keys: from the environment, or else from `.env`. Only the two
/// key lines of `.env` are looked at, and neither is ever printed.
fn credentials() -> Result<Credentials, String> {
    if let (Ok(key_id), Ok(secret)) = (std::env::var(KEY_ID), std::env::var(SECRET_KEY)) {
        return Ok(Credentials::new(key_id, secret));
    }
    let path = repo_root().join(".env");
    let text = std::fs::read_to_string(&path)
        .map_err(|_| format!("set {KEY_ID} and {SECRET_KEY}, or put them in .env"))?;
    let (mut key_id, mut secret) = (None, None);
    for line in text.lines() {
        let line = line.trim();
        let line = line.strip_prefix("export ").unwrap_or(line);
        let Some((name, value)) = line.split_once('=') else {
            continue;
        };
        let slot = match name.trim() {
            KEY_ID => &mut key_id,
            SECRET_KEY => &mut secret,
            _ => continue,
        };
        let value = value.trim();
        let value = ['"', '\'']
            .iter()
            .find_map(|q| value.strip_prefix(*q)?.strip_suffix(*q))
            .unwrap_or(value);
        *slot = Some(value.to_string());
    }
    match (key_id, secret) {
        (Some(key_id), Some(secret)) => Ok(Credentials::new(key_id, secret)),
        _ => Err(format!(".env does not set both {KEY_ID} and {SECRET_KEY}")),
    }
}

/// The expiries the recorded snapshot pages quote, read from the raw
/// bodies, so the contracts can still be fetched when a page fails to map.
fn quoted_expiries(recorded: &[Recorded]) -> Option<(NaiveDate, NaiveDate)> {
    let dates: Vec<NaiveDate> = recorded
        .iter()
        .filter(|r| is_snapshots(r) && ok(r))
        .filter_map(|r| serde_json::from_str::<Value>(&r.body).ok())
        .flat_map(|v| {
            v.get("snapshots")
                .and_then(Value::as_object)
                .map(|m| m.keys().cloned().collect::<Vec<_>>())
                .unwrap_or_default()
        })
        .filter_map(|s| OccSymbol::parse(&s).ok())
        .map(|s| s.expiry().date())
        .collect();
    Some((*dates.iter().min()?, *dates.iter().max()?))
}

fn ok(r: &Recorded) -> bool {
    (200..300).contains(&r.status)
}

fn is_snapshots(r: &Recorded) -> bool {
    r.url.path().starts_with("/v1beta1/options/snapshots/")
}

/// The file a recorded response is saved as, or `None` for one not kept.
fn file_name(r: &Recorded, underlying: &Symbol, pages: &mut (u32, u32)) -> Option<String> {
    let path = r.url.path();
    if is_snapshots(r) {
        pages.0 += 1;
        Some(format!("{underlying}_snapshots_{}.json", pages.0))
    } else if path == "/v2/options/contracts" {
        pages.1 += 1;
        Some(format!("{underlying}_contracts_{}.json", pages.1))
    } else if path.starts_with("/v2/stocks/") {
        Some(format!("{underlying}_stock_snapshot.json"))
    } else if path == "/v2/account" {
        Some("account.json".to_string())
    } else {
        None
    }
}

/// Writes every successful response. A body that contains either key, or
/// that the scan flags, is not written. Returns the pages written and the
/// problems found.
fn save(
    dir: &Path,
    recorded: &[Recorded],
    underlying: &Symbol,
    keys: &Credentials,
) -> ((u32, u32), Vec<String>) {
    let mut pages = (0, 0);
    let mut problems = Vec::new();
    for r in recorded.iter().filter(|r| ok(r)) {
        let Some(name) = file_name(r, underlying, &mut pages) else {
            continue;
        };
        let body = if name == "account.json" {
            match record::redact_account(&r.body) {
                Ok(body) => body,
                Err(e) => {
                    problems.push(format!("{name}: not JSON, not saved: {e}"));
                    continue;
                }
            }
        } else {
            r.body.clone()
        };
        if body.contains(keys.key_id()) || body.contains(keys.secret_key()) {
            problems.push(format!("{name}: contains an API key, not saved"));
            continue;
        }
        match record::scan(&body) {
            Ok(findings) if findings.is_empty() => {}
            Ok(findings) => {
                for f in findings {
                    problems.push(format!(
                        "{name}: {:?} at {}, not saved",
                        f.suspect, f.pointer
                    ));
                }
                continue;
            }
            Err(e) => {
                problems.push(format!("{name}: not JSON, not saved: {e}"));
                continue;
            }
        }
        if let Err(e) = std::fs::write(dir.join(&name), body) {
            problems.push(format!("{name}: could not be written: {e}"));
        }
    }
    (pages, problems)
}

/// Removes this underlying's files from an earlier run, so no stale page
/// is left behind.
fn clear(dir: &Path, underlying: &Symbol) -> std::io::Result<()> {
    let prefix = format!("{underlying}_");
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if (name.starts_with(&prefix) && name.ends_with(".json")) || name == "account.json" {
            std::fs::remove_file(entry.path())?;
        }
    }
    Ok(())
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    let args = match parse_args() {
        Ok(args) => args,
        Err(message) => {
            eprintln!("{message}");
            return ExitCode::FAILURE;
        }
    };
    let keys = match credentials() {
        Ok(keys) => keys,
        Err(message) => {
            eprintln!("record: {message}");
            return ExitCode::FAILURE;
        }
    };
    let (transport, recordings) =
        match ReqwestTransport::new(Duration::from_secs(60)).map(RecordingTransport::new) {
            Ok(pair) => pair,
            Err(e) => {
                eprintln!("record: the HTTP client could not start: {e}");
                return ExitCode::FAILURE;
            }
        };
    let mut config = RestConfig::alpaca(Environment::Paper);
    config.feed = args.feed;
    config.stock_feed = args.stock_feed;
    let client = RestClient::new(transport, keys.clone(), config);
    let underlying = &args.underlying;

    let mut errors = Vec::new();
    eprintln!("record: option snapshots for {underlying}");
    let snapshots: Option<Listing<OptionSnapshot>> = match client.option_chain(underlying).await {
        Ok(listing) => Some(listing),
        Err(e) => {
            errors.push(format!("option snapshots: {e}"));
            None
        }
    };
    eprintln!("record: stock snapshot for {underlying}");
    let spot: Option<UnderlyingTrade> = match client.stock_snapshot(underlying).await {
        Ok(trade) => Some(trade),
        Err(e) => {
            errors.push(format!("stock snapshot: {e}"));
            None
        }
    };
    let contracts: Option<Listing<ListedContract>> = match quoted_expiries(&recordings.all()) {
        Some((first, last)) => {
            eprintln!("record: contracts for {underlying}, {first} to {last}");
            match client.option_contracts(underlying, first, last).await {
                Ok(listing) => Some(listing),
                Err(e) => {
                    errors.push(format!("option contracts: {e}"));
                    None
                }
            }
        }
        None => {
            errors.push("option contracts: no quoted expiries to ask for".to_string());
            None
        }
    };
    eprintln!("record: account");
    if let Err(e) = client.account().await {
        errors.push(format!("account: {e}"));
    }

    let dir = repo_root().join("fixtures/alpaca/recorded");
    if let Err(e) = std::fs::create_dir_all(&dir).and_then(|()| clear(&dir, underlying)) {
        eprintln!("record: {} could not be prepared: {e}", dir.display());
        return ExitCode::FAILURE;
    }
    let recorded = recordings.all();
    let ((snapshot_pages, contract_pages), problems) = save(&dir, &recorded, underlying, &keys);
    for r in recorded.iter().filter(|r| !ok(r)) {
        eprintln!("record: {} answered {} (not saved)", r.url.path(), r.status);
    }

    let join = match (&snapshots, &contracts, spot) {
        (Some(s), Some(c), Some(spot)) => Some(
            mapping::chain_listing(underlying.clone(), spot, s.items.clone(), c.items.clone()).1,
        ),
        _ => None,
    };
    let summary = json!({
        "underlying": underlying.to_string(),
        "feed": format!("{:?}", args.feed).to_lowercase(),
        "stock_feed": format!("{:?}", args.stock_feed).to_lowercase(),
        "snapshot_pages": snapshot_pages,
        "contract_pages": contract_pages,
        "snapshots": snapshots.as_ref().map(|s| s.items.len()),
        "snapshots_skipped": snapshots.as_ref().map(|s| s.report.skipped),
        "snapshots_without_greeks": snapshots
            .as_ref()
            .map(|s| s.items.iter().filter(|i| i.greeks.is_none()).count()),
        "snapshots_without_iv": snapshots
            .as_ref()
            .map(|s| s.items.iter().filter(|i| i.implied_volatility.is_none()).count()),
        "contracts": contracts.as_ref().map(|c| c.items.len()),
        "contracts_skipped": contracts.as_ref().map(|c| c.report.skipped),
        "contracts_nonstandard": contracts
            .as_ref()
            .map(|c| c.items.iter().filter(|i| !i.contract.is_standard()).count()),
        "quoted_but_unlisted": join.map(|j| j.unlisted),
        "listed_but_unquoted": join.map(|j| j.unquoted),
        "errors": errors,
    });
    let text = serde_json::to_string_pretty(&summary).expect("a JSON value") + "\n";
    if let Err(e) = std::fs::write(dir.join(format!("{underlying}_summary.json")), &text) {
        eprintln!("record: the summary could not be written: {e}");
    }
    print!("{text}");

    for problem in &problems {
        eprintln!("record: {problem}");
    }
    if errors.iter().any(|e| e.contains("(403)")) {
        eprintln!(
            "record: a 403 from the data host usually means the data plan lacks the feed; \
             try --feed indicative --stock-feed iex"
        );
    }
    if errors.is_empty() && problems.is_empty() {
        eprintln!("record: saved to {}", dir.display());
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
