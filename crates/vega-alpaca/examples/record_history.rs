//! Plan unit M10-07, a probe run by the account owner: records Alpaca's
//! real daily bars, corporate actions and asset record for one symbol into
//! `fixtures/alpaca/recorded/`.
//!
//! ```text
//! cargo run -p vega-alpaca --example record_history -- UVXY
//! cargo run -p vega-alpaca --example record_history -- UVXY --from 2024-01-01 --to 2024-12-31 --stock-feed iex
//! ```
//!
//! It reads the paper keys from `APCA_API_KEY_ID` and `APCA_API_SECRET_KEY`,
//! or failing that from `.env` at the repository root. Every call is a
//! read: bars with `adjustment=raw`, the same bars without the parameter,
//! the splits, and the asset from the paper trading host. It saves each
//! page as sent, then prints the summary the plan's change log records,
//! which says whether bars arrive split-adjusted when the request does not
//! say. Nothing from `.env`, and no key, is ever printed or written.
//!
//! The default days, the whole of 2024, hold UVXY's reverse split of April
//! 2024. The answer needs a split with bars before it; give other days for
//! another symbol.

use std::path::Path;
use std::process::ExitCode;
use std::str::FromStr;
use std::time::Duration;

use vega_alpaca::history_probe::{self, file_prefix};
use vega_alpaca::http::ReqwestTransport;
use vega_alpaca::record::RecordingTransport;
use vega_alpaca::{RestClient, RestConfig, StockFeed};
use vega_domain::{Environment, NaiveDate, Symbol};

#[path = "support/keys.rs"]
mod keys;
use keys::{credentials, repo_root};

struct Args {
    symbol: Symbol,
    from: NaiveDate,
    to: NaiveDate,
    stock_feed: StockFeed,
}

fn usage() -> String {
    "usage: record_history [SYMBOL] [--from YYYY-MM-DD] [--to YYYY-MM-DD] [--stock-feed sip|iex]"
        .to_string()
}

fn parse_args() -> Result<Args, String> {
    let day = |text: Option<String>| {
        text.and_then(|t| NaiveDate::from_str(&t).ok())
            .ok_or_else(usage)
    };
    let mut symbol = None;
    let mut from = NaiveDate::from_ymd_opt(2024, 1, 1).expect("a valid date");
    let mut to = NaiveDate::from_ymd_opt(2024, 12, 31).expect("a valid date");
    let mut stock_feed = StockFeed::Sip;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--from" => from = day(args.next())?,
            "--to" => to = day(args.next())?,
            "--stock-feed" => {
                stock_feed = match args.next().as_deref() {
                    Some("sip") => StockFeed::Sip,
                    Some("iex") => StockFeed::Iex,
                    _ => return Err(usage()),
                }
            }
            "-h" | "--help" => return Err(usage()),
            text if symbol.is_none() && !text.starts_with('-') => {
                symbol = Some(Symbol::parse(text).map_err(|e| format!("{text}: {e}"))?);
            }
            _ => return Err(usage()),
        }
    }
    if from > to {
        return Err(format!("--from {from} is after --to {to}"));
    }
    Ok(Args {
        symbol: match symbol {
            Some(symbol) => symbol,
            None => Symbol::parse("UVXY").expect("a valid symbol"),
        },
        from,
        to,
        stock_feed,
    })
}

/// Removes this symbol's history files from an earlier run, so no stale
/// page is left behind. Nothing else in the folder is touched.
fn clear(dir: &Path, symbol: &Symbol) -> std::io::Result<()> {
    let prefix = file_prefix(symbol);
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with(&prefix) && name.ends_with(".json") {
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
            eprintln!("record_history: {message}");
            return ExitCode::FAILURE;
        }
    };
    let (transport, recordings) =
        match ReqwestTransport::new(Duration::from_secs(60)).map(RecordingTransport::new) {
            Ok(pair) => pair,
            Err(e) => {
                eprintln!("record_history: the HTTP client could not start: {e}");
                return ExitCode::FAILURE;
            }
        };
    let mut config = RestConfig::alpaca(Environment::Paper);
    config.stock_feed = args.stock_feed;
    let client = RestClient::new(transport, keys.clone(), config);
    let (symbol, from, to) = (&args.symbol, args.from, args.to);

    eprintln!("record_history: bars, splits and asset for {symbol}, {from} to {to}");
    let fetched = history_probe::fetch(&client, symbol, from, to).await;

    let dir = repo_root().join("fixtures/alpaca/recorded");
    if let Err(e) = std::fs::create_dir_all(&dir).and_then(|()| clear(&dir, symbol)) {
        eprintln!(
            "record_history: {} could not be prepared: {e}",
            dir.display()
        );
        return ExitCode::FAILURE;
    }
    let recorded = recordings.all();
    let (files, pages, mut problems) = history_probe::files(&recorded, symbol, &keys);
    for (name, body) in &files {
        if let Err(e) = std::fs::write(dir.join(name), body) {
            problems.push(format!("{name}: could not be written: {e}"));
        }
    }
    for r in recorded.iter().filter(|r| !(200..300).contains(&r.status)) {
        eprintln!(
            "record_history: {} answered {} (not saved)",
            r.url.path(),
            r.status
        );
    }

    let stock_feed = format!("{:?}", args.stock_feed).to_lowercase();
    let summary = history_probe::summary(symbol, from, to, &stock_feed, &fetched, pages);
    let text = serde_json::to_string_pretty(&summary).expect("a JSON value") + "\n";
    let summary_file = format!("{}summary.json", file_prefix(symbol));
    if let Err(e) = std::fs::write(dir.join(summary_file), &text) {
        eprintln!("record_history: the summary could not be written: {e}");
    }
    print!("{text}");

    for problem in &problems {
        eprintln!("record_history: {problem}");
    }
    let errors = fetched.errors();
    if errors.iter().any(|e| e.contains("(403)")) {
        eprintln!(
            "record_history: a 403 from the data host usually means the data plan lacks the \
             feed; try --stock-feed iex"
        );
    }
    if errors.is_empty() && problems.is_empty() {
        eprintln!("record_history: saved to {}", dir.display());
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
