//! Plan unit M4-10, a probe run by the account owner: one far-from-market
//! F4 order through the app's own order path, in the paper account,
//! recorded end to end.
//!
//! ```text
//! cargo run -p vega-desktop --example round_trip            # dry run
//! cargo run -p vega-desktop --example round_trip -- --submit
//! ```
//!
//! It drives the desktop shell exactly as the app does: the live UVXY chain
//! (`load_chain`), F4's ticket from it (`ticket`), review (`review_order`),
//! submission (`submit_order`) and cancel (`cancel_order`), with the
//! trading stream feeding the order tracker. The limit is far below the
//! market, as M1-11's was, so the order should not fill.
//!
//! The dry run prints the ticket, its buying-power estimate and the
//! account's options buying power; nothing is sent. With `--submit` it
//! sends the order, waits for `new`, reads options buying power again,
//! cancels, waits for `canceled`, and saves, with order ids redacted, to
//! `fixtures/alpaca/recorded/`:
//!
//! - `round_trip_request.json`: the order body as sent;
//! - `round_trip_replies.json`: every call to Alpaca's order endpoints,
//!   with its request and reply;
//! - `round_trip_events.json`: every message on the trading stream;
//! - `round_trip_summary.json`: the verdict, the states seen, the ticket,
//!   the buying-power estimate and the account's actual change.
//!
//! Keys come from the keychain, or in this debug build from `.env`, as the
//! app reads them, and are never printed or saved. It only talks to the
//! paper host, and refuses to submit outside 09:30 to 15:45 New York time
//! on a weekday unless given `--anytime`.

use std::path::PathBuf;
use std::process::ExitCode;
use std::str::FromStr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use chrono::{Datelike, NaiveTime, Timelike, Weekday};
use serde_json::{Value, json};
use vega_alpaca::http::{Method, ReqwestTransport};
use vega_alpaca::order_probe::{f4_legs, far_limit, redact_order};
use vega_alpaca::record::{self, RecordingTransport, Recordings};
use vega_alpaca::stream::{StreamConfig, WebSocketConnector};
use vega_alpaca::trade_stream::{TradeStream, trade_stream_url};
use vega_alpaca::{Credentials, OptionFeed, RestClient, RestConfig};
use vega_desktop::commands::{self, Shell, SystemClock};
use vega_desktop::dto::{AnalysisSource, ChainRequest, LegRequest, TicketRequest, TicketView};
use vega_desktop::{secrets, trading};
use vega_domain::{Decimal, Environment};

type Client = RestClient<RecordingTransport<ReqwestTransport>>;
type AppShell = Shell<SystemClock, Client>;

/// How long to wait for each state the stream should report.
const PATIENCE: Duration = Duration::from_secs(30);

struct Args {
    submit: bool,
    anytime: bool,
    feed: OptionFeed,
}

fn parse_args() -> Result<Args, String> {
    let usage = "usage: round_trip [--submit] [--anytime] [--feed opra|indicative]";
    let mut args = Args {
        submit: false,
        anytime: false,
        feed: OptionFeed::Opra,
    };
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--submit" => args.submit = true,
            "--anytime" => args.anytime = true,
            "--feed" => {
                args.feed = match it.next().as_deref() {
                    Some("opra") => OptionFeed::Opra,
                    Some("indicative") => OptionFeed::Indicative,
                    _ => return Err(usage.to_string()),
                }
            }
            _ => return Err(usage.to_string()),
        }
    }
    Ok(args)
}

/// Whether New York's regular session is open, leaving the last quarter of
/// an hour alone. Holidays and half days are not known here.
fn in_session(now: chrono::DateTime<chrono::Utc>) -> bool {
    let local = now.with_timezone(&chrono_tz::America::New_York);
    let weekday = !matches!(local.weekday(), Weekday::Sat | Weekday::Sun);
    let time = NaiveTime::from_hms_opt(local.hour(), local.minute(), 0).expect("a valid time");
    let open = NaiveTime::from_hms_opt(9, 30, 0).expect("a valid time");
    let last = NaiveTime::from_hms_opt(15, 45, 0).expect("a valid time");
    weekday && time >= open && time < last
}

fn recorded_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../fixtures/alpaca/recorded")
}

/// Writes `text` unless it holds a key or the scan flags it.
fn save(name: &str, text: &str, keys: &Credentials) -> Result<(), String> {
    if text.contains(keys.key_id()) || text.contains(keys.secret_key()) {
        return Err(format!("{name}: contains an API key, not saved"));
    }
    let findings = record::scan(text).map_err(|e| format!("{name}: not JSON: {e}"))?;
    if let Some(f) = findings.first() {
        return Err(format!(
            "{name}: {:?} at {}, not saved",
            f.suspect, f.pointer
        ));
    }
    let dir = recorded_dir();
    std::fs::create_dir_all(&dir)
        .and_then(|()| std::fs::write(dir.join(name), text))
        .map_err(|e| format!("{name}: could not be written: {e}"))
}

fn pretty(value: &Value) -> String {
    serde_json::to_string_pretty(value).expect("a JSON value") + "\n"
}

/// A JSON body with every order id replaced, parsed back.
fn redacted(body: &str) -> Value {
    serde_json::from_str(&redact_order(body)).expect("redact_order writes JSON")
}

fn say(message: impl AsRef<str>) {
    eprintln!("round_trip: {}", message.as_ref());
}

/// The source the app would analyse: F4's legs on the live UVXY chain.
fn f4_source() -> AnalysisSource {
    AnalysisSource::Live {
        underlying: "UVXY".into(),
        legs: f4_legs()
            .into_iter()
            .map(|leg| LegRequest {
                symbol: leg.symbol.to_string(),
                quantity: match leg.side {
                    vega_alpaca::order_probe::Side::Buy => leg.ratio as i32,
                    vega_alpaca::order_probe::Side::Sell => -(leg.ratio as i32),
                },
                entry: None,
            })
            .collect(),
    }
}

fn ticket_json(view: &TicketView) -> Value {
    json!({
        "natural": view.natural,
        "mid": view.mid,
        "opposite": view.opposite,
        "limit": view.limit,
        "buying_power_estimate": view.buying_power,
        "problem": view.problem,
        "warning": view.warning,
    })
}

/// The account's options buying power, and its buying power, in dollars.
async fn buying_power(shell: &AppShell) -> Result<(Option<String>, String), String> {
    let figures = shell
        .account()
        .expect("the shell has the account")
        .account()
        .await
        .map_err(|e| format!("account: {e}"))?;
    Ok((
        figures.options_buying_power.map(|m| m.amount().to_string()),
        figures.buying_power.amount().to_string(),
    ))
}

/// Every stream message so far, and the trade-update event names in order.
fn events(frames: &Mutex<Vec<Value>>) -> Vec<String> {
    frames
        .lock()
        .unwrap()
        .iter()
        .filter(|f| f["stream"] == "trade_updates")
        .filter_map(|f| f["data"]["event"].as_str().map(str::to_string))
        .collect()
}

/// Waits until `done` holds, or `PATIENCE` runs out.
async fn wait_for(mut done: impl FnMut() -> bool) -> bool {
    let deadline = tokio::time::Instant::now() + PATIENCE;
    while tokio::time::Instant::now() < deadline {
        if done() {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    done()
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
    let store = secrets::KeyringStore::new(secrets::KeyringStore::SERVICE);
    let keys = secrets::startup_credentials(&store, Environment::Paper, &secrets::dotenv_dir())
        .map_err(|e| format!("keys: {e}"))?
        .ok_or("no paper keys: save them in the app, or put them in .env")?;
    let http = ReqwestTransport::new(Duration::from_secs(30))
        .map_err(|e| format!("the HTTP client could not start: {e}"))?;
    let (transport, recordings) = RecordingTransport::new(http);
    let mut config = RestConfig::alpaca(Environment::Paper);
    config.feed = args.feed;
    let client = RestClient::new(transport, keys.clone(), config);
    let shell: Arc<AppShell> = Arc::new(Shell::with_account(
        SystemClock,
        Environment::Paper,
        Some(client),
    ));

    say("loading the UVXY chain");
    commands::load_chain(
        &shell,
        &ChainRequest {
            underlying: "UVXY".into(),
            include_nonstandard: false,
        },
    )
    .await
    .map_err(|e| format!("chain: {e}"))?;
    let at_mid = trading::ticket(
        &shell,
        &TicketRequest {
            source: f4_source(),
            limit: None,
            trades: None,
            position: None,
        },
    )
    .map_err(|e| format!("ticket: {e}"))?;
    let mid = Decimal::from_str(&at_mid.mid).map_err(|e| format!("mid: {e}"))?;
    let limit = far_limit(mid);
    let request = TicketRequest {
        source: f4_source(),
        limit: Some(limit.to_string()),
        trades: None,
        position: None,
    };
    let view = trading::ticket(&shell, &request).map_err(|e| format!("ticket: {e}"))?;
    let (options_before, buying_before) = buying_power(&shell).await?;
    println!(
        "{}",
        pretty(&json!({
            "ticket": ticket_json(&view),
            "legs": view.legs.iter().map(|l| format!("{} {} {} {}", l.side, l.ratio * view.quantity, l.symbol, l.intent)).collect::<Vec<_>>(),
            "options_buying_power": options_before,
            "buying_power": buying_before,
        }))
    );
    if let Some(problem) = &view.problem {
        return Err(format!("review would refuse this ticket: {problem}"));
    }
    if !args.submit {
        say("dry run; nothing was submitted. Add --submit to place it.");
        return Ok(ExitCode::SUCCESS);
    }
    let now = chrono::Utc::now();
    if !args.anytime && !in_session(now) {
        return Err(
            "the regular session is closed (09:30 to 15:45 New York, weekdays); \
                    run it then, or add --anytime"
                .into(),
        );
    }

    // The trading stream, as the app runs it, with every message kept.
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
    tokio::spawn(async move {
        if let Err(e) = stream.run(updates).await {
            say(format!("the trade stream stopped: {e}"));
        }
    });
    let feeding = Arc::clone(&shell);
    tokio::spawn(async move {
        while let Some(update) = received.recv().await {
            trading::apply_update(&feeding, &update);
        }
    });
    let listening = wait_for(|| {
        frames
            .lock()
            .unwrap()
            .iter()
            .any(|f| f["stream"] == "listening")
    })
    .await;
    if !listening {
        return Err("the trading stream did not start listening; nothing was submitted".into());
    }

    say(format!(
        "submitting F4 to the paper account at a limit of {limit}"
    ));
    let reviewed = trading::review_order(&shell, &request).map_err(|e| format!("review: {e}"))?;
    let (verdict, broker_id, message, options_after, buying_after) =
        match trading::submit_order(&shell, &reviewed.review_id).await {
            Err(e) => ("rejected", None, Some(e.to_string()), None, None),
            Ok(sent) => {
                let id = sent.broker_id.clone();
                let state = |shell: &AppShell| {
                    trading::order_status(shell, &id)
                        .map(|s| s.state)
                        .unwrap_or_default()
                };
                let seen_new = wait_for(|| events(&frames).iter().any(|e| e == "new")).await;
                if !seen_new {
                    say("no `new` event within 30 seconds; cancelling anyway");
                }
                // Let the account settle before reading it again.
                tokio::time::sleep(Duration::from_secs(2)).await;
                let (options_after, buying_after) = buying_power(&shell).await?;
                say("cancelling");
                if let Err(e) = trading::cancel_order(&shell, &id).await {
                    say(format!("the cancel failed: {e}"));
                }
                wait_for(|| {
                    let s = state(&shell);
                    s != "working" && s != "partiallyFilled" && !s.is_empty()
                })
                .await;
                let verdict = match state(&shell).as_str() {
                    "canceled" => "accepted",
                    "filled" | "partiallyFilled" => "filled",
                    "rejected" => "rejected",
                    _ => "left_open",
                };
                (
                    verdict,
                    Some(id),
                    None,
                    Some(options_after),
                    Some(buying_after),
                )
            }
        };
    // A moment for the last stream messages to arrive.
    tokio::time::sleep(Duration::from_secs(1)).await;

    let calls = order_calls(&recordings);
    let request_body = calls
        .iter()
        .find(|c| c["method"] == "POST")
        .map(|c| c["request"].clone())
        .unwrap_or(Value::Null);
    let event_frames: Vec<Value> = frames
        .lock()
        .unwrap()
        .iter()
        .map(|f| redacted(&f.to_string()))
        .collect();
    let change = |after: &Option<String>, before: &Option<String>| -> Option<String> {
        let (a, b) = (after.as_deref()?, before.as_deref()?);
        Some((Decimal::from_str(a).ok()? - Decimal::from_str(b).ok()?).to_string())
    };
    let (options_after, buying_after) = (options_after.flatten(), buying_after);
    let summary = json!({
        "verdict": verdict,
        "submitted_at": now.to_rfc3339(),
        "message": message,
        "order_placed": broker_id.is_some(),
        "events": events(&frames),
        "ticket": ticket_json(&reviewed.ticket),
        "options_buying_power_before": options_before,
        "options_buying_power_after": options_after,
        "options_buying_power_change": change(&options_after, &options_before),
        "buying_power_before": buying_before,
        "buying_power_after": buying_after,
        "feed": format!("{:?}", args.feed).to_lowercase(),
    });

    let mut problems = Vec::new();
    for (name, value) in [
        ("round_trip_request.json", request_body),
        ("round_trip_replies.json", Value::Array(calls)),
        ("round_trip_events.json", Value::Array(event_frames)),
        ("round_trip_summary.json", summary.clone()),
    ] {
        if let Err(problem) = save(name, &pretty(&value), &keys) {
            problems.push(problem);
        }
    }
    println!("{}", pretty(&summary));
    for problem in &problems {
        say(problem);
    }
    match verdict {
        "filled" => say(
            "WARNING: the order filled. The paper account now holds the position; \
             close it in Alpaca's dashboard.",
        ),
        "left_open" => say(
            "WARNING: the cancel was not confirmed. Check the paper account's open orders \
             in Alpaca's dashboard and cancel it there.",
        ),
        other => say(format!("{other}; nothing is left open")),
    }
    Ok(if problems.is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

/// Every call to the order endpoints, in order: method, path, request and
/// reply, order ids redacted. Account and market-data calls are left out.
fn order_calls(recordings: &Recordings) -> Vec<Value> {
    recordings
        .all()
        .into_iter()
        .filter(|r| r.url.path().starts_with("/v2/orders"))
        .map(|r| {
            let method = match r.method {
                Method::Get => "GET",
                Method::Post => "POST",
                Method::Patch => "PATCH",
                Method::Delete => "DELETE",
            };
            let path = r
                .url
                .path()
                .split('/')
                .map(|part| {
                    if part.len() == 36 && part.matches('-').count() == 4 {
                        record::ZERO_ID
                    } else {
                        part
                    }
                })
                .collect::<Vec<_>>()
                .join("/");
            json!({
                "method": method,
                "path": path,
                "request": r.request_body.as_deref().map(redacted),
                "http_status": r.status,
                "reply": if r.body.trim().is_empty() { Value::Null } else { redacted(&r.body) },
            })
        })
        .collect()
}
