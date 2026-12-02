//! Plan unit M7-07, a probe run by the account owner: what Alpaca sends
//! when an order fills.
//!
//! ```text
//! cargo run -p vega-alpaca --example paper_fill            # dry run
//! cargo run -p vega-alpaca --example paper_fill -- --submit
//! ```
//!
//! The dry run reads UVXY's chain, picks three calls and prints the orders
//! it would send; nothing is submitted. With `--submit` it trades them in
//! the paper account as `vega_alpaca::fill_probe` describes: it buys one
//! call, buys a one-wide call spread, tries a short call against the long
//! held and cancels it, then sells everything it bought in one order. It
//! saves every call, every trading-stream message and a summary, with
//! identifiers replaced, to `fixtures/alpaca/recorded/paper_fill_*.json`.
//!
//! It only ever talks to the paper host. It refuses to submit outside
//! 09:35 to 15:45 New York time on a weekday, since nothing fills then, and
//! will not pay more than $5.00 a share for the call. `--underlying` trades
//! another symbol's calls.

use std::process::ExitCode;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use chrono::{Datelike, NaiveTime, Timelike, Weekday};
use serde_json::{Value, json};
use vega_alpaca::fill_probe::{self, FillRun, Outcome, Patience, Plan, Pseudonyms};
use vega_alpaca::http::ReqwestTransport;
use vega_alpaca::record;
use vega_alpaca::stream::WebSocketConnector;
use vega_alpaca::trade_stream::{TradeStream, trade_stream_url};
use vega_alpaca::{Credentials, OptionFeed, RestClient, RestConfig, StreamConfig};
use vega_domain::{Environment, Symbol};

#[path = "support/keys.rs"]
mod keys;
use keys::{credentials, repo_root};

struct Args {
    submit: bool,
    feed: OptionFeed,
    underlying: Symbol,
}

fn parse_args() -> Result<Args, String> {
    let usage = "usage: paper_fill [--submit] [--feed opra|indicative] [--underlying SYMBOL]";
    let mut args = Args {
        submit: false,
        feed: OptionFeed::Opra,
        underlying: Symbol::parse("UVXY").expect("a valid symbol"),
    };
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--submit" => args.submit = true,
            "--feed" => {
                args.feed = match it.next().as_deref() {
                    Some("opra") => OptionFeed::Opra,
                    Some("indicative") => OptionFeed::Indicative,
                    _ => return Err(usage.to_string()),
                }
            }
            "--underlying" => {
                args.underlying = it
                    .next()
                    .and_then(|s| Symbol::parse(&s).ok())
                    .ok_or_else(|| usage.to_string())?;
            }
            _ => return Err(usage.to_string()),
        }
    }
    Ok(args)
}

/// Whether New York's regular session is open, leaving its first minutes
/// and last quarter of an hour alone. Holidays are not known here.
fn in_session(now: chrono::DateTime<chrono::Utc>) -> bool {
    let local = now.with_timezone(&chrono_tz::America::New_York);
    let weekday = !matches!(local.weekday(), Weekday::Sat | Weekday::Sun);
    let time = NaiveTime::from_hms_opt(local.hour(), local.minute(), 0).expect("a valid time");
    let open = NaiveTime::from_hms_opt(9, 35, 0).expect("a valid time");
    let last = NaiveTime::from_hms_opt(15, 45, 0).expect("a valid time");
    weekday && time >= open && time < last
}

fn say(message: impl AsRef<str>) {
    eprintln!("paper_fill: {}", message.as_ref());
}

fn pretty(value: &Value) -> String {
    serde_json::to_string_pretty(value).expect("a JSON value") + "\n"
}

/// Writes `value` unless it holds a key or the scan flags it.
fn save(name: &str, value: &Value, keys: &Credentials) -> Result<(), String> {
    let text = pretty(value);
    if text.contains(keys.key_id()) || text.contains(keys.secret_key()) {
        return Err(format!("{name}: contains an API key, not saved"));
    }
    let findings = record::scan(&text).map_err(|e| format!("{name}: not JSON: {e}"))?;
    if let Some(f) = findings.first() {
        return Err(format!(
            "{name}: {:?} at {}, not saved",
            f.suspect, f.pointer
        ));
    }
    let dir = repo_root().join("fixtures/alpaca/recorded");
    std::fs::create_dir_all(&dir)
        .and_then(|()| std::fs::write(dir.join(name), text))
        .map_err(|e| format!("{name}: could not be written: {e}"))
}

fn orders(plan: &Plan) -> Value {
    json!({
        "single": plan.open_single("vega-m7-07-single"),
        "spread": plan.open_spread("vega-m7-07-spread"),
        "cover": plan.cover_test("vega-m7-07-cover"),
        "close": plan.close(2, 1, "vega-m7-07-close"),
    })
}

fn quotes(plan: &Plan) -> Value {
    let one = |q: &fill_probe::Quoted| {
        json!({
            "symbol": q.symbol.to_string(),
            "bid": q.bid.to_string(),
            "ask": q.ask.to_string(),
        })
    };
    json!({ "long": one(&plan.long), "short": one(&plan.short), "far": one(&plan.far) })
}

fn name(outcome: Option<Outcome>) -> Value {
    outcome.map_or(Value::Null, |o| json!(o.name()))
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    match probe().await {
        Ok(code) => code,
        Err(message) => {
            say(message);
            ExitCode::FAILURE
        }
    }
}

async fn probe() -> Result<ExitCode, String> {
    let args = parse_args()?;
    let keys = credentials()?;
    let transport = ReqwestTransport::new(Duration::from_secs(30))
        .map_err(|e| format!("the HTTP client could not start: {e}"))?;
    let mut config = RestConfig::alpaca(Environment::Paper);
    config.feed = args.feed;
    let client = RestClient::new(transport, keys.clone(), config);

    say(format!("reading {}'s chain", args.underlying));
    let spot = client
        .stock_snapshot(&args.underlying)
        .await
        .map_err(|e| format!("the underlying's price: {e}"))?;
    let chain = client
        .option_chain(&args.underlying)
        .await
        .map_err(|e| format!("quotes: {e}"))?;
    let now = chrono::Utc::now();
    let today = now
        .with_timezone(&chrono_tz::America::New_York)
        .date_naive();
    let plan = fill_probe::plan(&chain.items, spot.price.value(), today)?;
    println!(
        "{}",
        pretty(&json!({ "quotes": quotes(&plan), "orders": orders(&plan) }))
    );

    if !args.submit {
        say("dry run; nothing was submitted. Add --submit to trade it in the paper account.");
        return Ok(ExitCode::SUCCESS);
    }
    if !in_session(now) {
        return Err(
            "the regular session is closed (09:35 to 15:45 New York, weekdays), and nothing \
             would fill; run it then"
                .to_string(),
        );
    }

    // The trading stream, with every message kept as it came.
    let frames: Arc<Mutex<Vec<Value>>> = Arc::default();
    let (tap, mut tapped) = tokio::sync::mpsc::unbounded_channel();
    let kept = Arc::clone(&frames);
    tokio::spawn(async move {
        while let Some(frame) = tapped.recv().await {
            kept.lock().unwrap().push(frame);
        }
    });
    let (updates, mut received) = tokio::sync::mpsc::channel(64);
    let stream = TradeStream::new(
        WebSocketConnector::json(trade_stream_url(Environment::Paper)),
        keys.clone(),
        StreamConfig::default(),
    )
    .with_tap(tap);
    let stats = stream.stats();
    tokio::spawn(async move {
        if let Err(e) = stream.run(updates).await {
            say(format!("the trade stream stopped: {e}"));
        }
    });
    // The parsed updates are not used here: the raw messages are the point.
    tokio::spawn(async move { while received.recv().await.is_some() {} });
    for _ in 0..100 {
        if stats.listens() > 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    if stats.listens() == 0 {
        return Err("the trade stream did not start listening; nothing was submitted".to_string());
    }

    say("submitting to the paper account");
    let tag = format!("vega-m7-07-{}", now.timestamp_millis());
    let run: FillRun = fill_probe::run(&client, &plan, &tag, Patience::default()).await;
    // Fills reach the stream a moment after the order reads as filled.
    tokio::time::sleep(Duration::from_secs(3)).await;

    let mut names = Pseudonyms::default();
    let calls = names.redact(fill_probe::calls_json(&run.calls));
    let events: Vec<Value> = frames
        .lock()
        .unwrap()
        .iter()
        .map(|frame| names.redact(frame.clone()))
        .collect();
    let summary = json!({
        "submitted_at": now.to_rfc3339(),
        "underlying": args.underlying.to_string(),
        "feed": format!("{:?}", args.feed).to_lowercase(),
        "quotes": quotes(&plan),
        "single": run.single.name(),
        "spread": name(run.spread),
        // "cancelled": Alpaca took the short against the long already
        // held. "rejected": it did not.
        "cover": name(run.cover),
        "close": name(run.close),
        "left_open": run.left_open(),
        "stream_messages": events.len(),
        "fills_on_the_stream": fill_probe::fill_shapes(&events),
    });

    let mut problems = Vec::new();
    for (file, value) in [
        ("paper_fill_calls.json", &calls),
        ("paper_fill_events.json", &Value::Array(events)),
        ("paper_fill_summary.json", &summary),
    ] {
        if let Err(problem) = save(file, value, &keys) {
            problems.push(problem);
        }
    }
    println!("{}", pretty(&summary));
    for problem in &problems {
        say(problem);
    }
    if run.left_open() {
        say(
            "WARNING: the paper account may still hold a position or an open order from this \
             run. Check it in Alpaca's dashboard and close or cancel what is there.",
        );
    } else {
        say("done; the account is as it was, less the spreads paid");
    }
    Ok(if problems.is_empty() && !run.left_open() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}
