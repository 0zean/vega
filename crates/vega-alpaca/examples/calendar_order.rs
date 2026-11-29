//! Plan unit M1-11, a probe run by the account owner: does Alpaca accept
//! F4's 2:3 calendar back ratio (sell 2 Dec-18 25 calls, buy 3 Jan-15 30
//! calls on UVXY) as one multi-leg order?
//!
//! ```text
//! cargo run -p vega-alpaca --example calendar_order            # dry run
//! cargo run -p vega-alpaca --example calendar_order -- --submit
//! ```
//!
//! The dry run reads the two legs' quotes and prints the order it would
//! send; nothing is submitted. With `--submit` it places that order in the
//! paper account as a day limit order priced far below the market, so it
//! should not fill, then watches it, cancels it, and saves every reply,
//! with order ids redacted, to `fixtures/alpaca/recorded/`. It only ever
//! talks to the paper host, and refuses to submit outside 09:30 to 15:45
//! New York time on a weekday unless given `--anytime`.

use std::process::ExitCode;
use std::time::Duration;

use chrono::{Datelike, NaiveTime, Timelike, Weekday};
use serde_json::{Value, json};
use vega_alpaca::http::ReqwestTransport;
use vega_alpaca::order_probe::{self, Patience, ProbeRun, Step, Verdict};
use vega_alpaca::record;
use vega_alpaca::{Credentials, OptionFeed, RestClient, RestConfig};
use vega_domain::{Decimal, Environment, Symbol, TimeDelta};

#[path = "support/keys.rs"]
mod keys;
use keys::{credentials, repo_root};

struct Args {
    submit: bool,
    anytime: bool,
    feed: OptionFeed,
}

fn parse_args() -> Result<Args, String> {
    let usage = "usage: calendar_order [--submit] [--anytime] [--feed opra|indicative]";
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

/// Every reply, in order, each with its step and HTTP status.
fn replies(run: &ProbeRun) -> Value {
    let all = run
        .replies
        .iter()
        .map(|reply| {
            let step = match reply.step {
                Step::Submit => "submit",
                Step::Look => "look",
                Step::Cancel => "cancel",
            };
            let body = serde_json::from_str(&reply.body).unwrap_or_else(|_| json!(reply.body));
            json!({ "step": step, "http_status": reply.status, "body": body })
        })
        .collect();
    Value::Array(all)
}

fn verdict_name(verdict: &Verdict) -> &'static str {
    match verdict {
        Verdict::Accepted => "accepted",
        Verdict::Rejected => "rejected",
        Verdict::Filled => "filled",
        Verdict::LeftOpen => "left_open",
    }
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
    let dir = repo_root().join("fixtures/alpaca/recorded");
    std::fs::create_dir_all(&dir)
        .and_then(|()| std::fs::write(dir.join(name), text))
        .map_err(|e| format!("{name}: could not be written: {e}"))
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    match probe().await {
        Ok(code) => code,
        Err(message) => {
            eprintln!("calendar_order: {message}");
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

    let legs = order_probe::f4_legs();
    let underlying = Symbol::parse("UVXY").expect("a valid symbol");
    eprintln!("calendar_order: reading quotes for {underlying}");
    let chain = client
        .option_chain(&underlying)
        .await
        .map_err(|e| format!("quotes: {e}"))?;
    let now = chrono::Utc::now();
    let mut net_mid = Decimal::ZERO;
    let mut quotes = Vec::new();
    for leg in &legs {
        let snapshot = chain
            .items
            .iter()
            .find(|s| s.symbol == leg.symbol)
            .ok_or_else(|| format!("{} has no quote", leg.symbol))?;
        let quote = snapshot.quote;
        if !matches!(
            quote.quality(now, TimeDelta::days(4)),
            vega_domain::QuoteQuality::TwoSided
        ) {
            return Err(format!(
                "{} is not quoted on both sides ({} × {})",
                leg.symbol,
                quote.bid().value(),
                quote.ask().value()
            ));
        }
        let signed = Decimal::from(leg.ratio)
            * match leg.side {
                order_probe::Side::Buy => Decimal::ONE,
                order_probe::Side::Sell => -Decimal::ONE,
            };
        net_mid += signed * quote.mid().value();
        quotes.push(json!({
            "symbol": leg.symbol.to_string(),
            "bid": quote.bid().value().to_string(),
            "ask": quote.ask().value().to_string(),
            "at": quote.at().to_rfc3339(),
        }));
    }
    let limit = order_probe::far_limit(net_mid);
    let client_order_id = format!("vega-m1-11-{}", now.timestamp_millis());
    let body = order_probe::order_body(&legs, limit, &client_order_id);

    eprintln!(
        "calendar_order: net mid {} per share ({}), limit {}",
        net_mid.normalize(),
        if net_mid.is_sign_negative() {
            "credit"
        } else {
            "debit"
        },
        limit
    );
    println!(
        "{}",
        serde_json::to_string_pretty(&body).expect("a JSON value")
    );
    if !args.submit {
        eprintln!("calendar_order: dry run; nothing was submitted. Add --submit to place it.");
        return Ok(ExitCode::SUCCESS);
    }
    if !args.anytime && !in_session(now) {
        return Err(
            "the regular session is closed (09:30 to 15:45 New York, weekdays); \
             run it then, or add --anytime"
                .to_string(),
        );
    }

    eprintln!("calendar_order: submitting to the paper account");
    let run = order_probe::run(&client, &body, Patience::default())
        .await
        .map_err(|e| {
            format!(
                "the submission got no response ({e}); it may still have been placed,                  so check the paper account's open orders in Alpaca's dashboard"
            )
        })?;

    let verdict = verdict_name(&run.verdict);
    let message = serde_json::from_str::<Value>(&run.submit().body)
        .ok()
        .and_then(|v| v.get("message")?.as_str().map(str::to_string));
    let summary = json!({
        "verdict": verdict,
        "submitted_at": now.to_rfc3339(),
        "submit_http_status": run.submit().status,
        "statuses": run.statuses,
        "message": message,
        "net_mid": net_mid.normalize().to_string(),
        "limit_price": limit.to_string(),
        "quotes": quotes,
        "feed": format!("{:?}", args.feed).to_lowercase(),
    });

    let mut problems = Vec::new();
    for (name, text) in [
        (
            "order_request.json",
            order_probe::redact_order(&body.to_string()),
        ),
        (
            "order_replies.json",
            order_probe::redact_order(&replies(&run).to_string()),
        ),
        (
            "order_summary.json",
            serde_json::to_string_pretty(&summary).expect("a JSON value") + "\n",
        ),
    ] {
        if let Err(problem) = save(name, &text, &keys) {
            problems.push(problem);
        }
    }
    println!(
        "{}",
        serde_json::to_string_pretty(&summary).expect("a JSON value")
    );
    for problem in &problems {
        eprintln!("calendar_order: {problem}");
    }
    match run.verdict {
        Verdict::Filled => eprintln!(
            "calendar_order: WARNING: the order filled. The paper account now holds the \
             position; close it in Alpaca's dashboard."
        ),
        Verdict::LeftOpen => eprintln!(
            "calendar_order: WARNING: the cancel was not confirmed. Check the paper account's \
             open orders in Alpaca's dashboard and cancel it there."
        ),
        Verdict::Accepted | Verdict::Rejected => {
            eprintln!("calendar_order: {verdict}; nothing is left open")
        }
    }
    Ok(if problems.is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}
