//! Plan unit M8-03, the shell's side: the day an option expires. Check
//! numbers refer to docs/PLAN.md. Checks 1 and 2 are
//! `crates/vega-domain/tests/m8_03_time_to_expiry.rs`; check 3, that no
//! fixture moved, is M0-15's comparison of the committed payloads with
//! freshly generated ones.
//!
//! The chain is UVXY on Friday 18 December 2026, read at 10:00 New York:
//! American values at σ = 1.00 for the options expiring that afternoon and
//! for 15 January, each quoted a cent either side.

use std::str::FromStr;
use std::sync::{Arc, Mutex};

use vega_app::chain::{ChainListing, ListedEntry};
use vega_app::ports::Clock;
use vega_desktop::codegen::{FixedBroker, f3_broker, f4_ticket_request, holding, live_request};
use vega_desktop::commands::{self, FRONT_EXPIRED, Shell};
use vega_desktop::dto::{ChainRequest, HedgeRequest, IpcError, TicketRequest, TradeRequest};
use vega_desktop::hedging::hedge;
use vega_desktop::payload;
use vega_desktop::trading::{refresh_holdings, review_order, ticket};
use vega_domain::Right::{Call, Put};
use vega_domain::{
    Contract, Decimal, Environment, Expiry, OccSymbol, Price, Quote, Strike, Symbol, TimeDelta,
    Timestamp,
};
use vega_quant::american;
use vega_quant::black::Market;

/// A clock the test sets.
#[derive(Clone)]
struct Hands(Arc<Mutex<Timestamp>>);

impl Clock for Hands {
    fn now(&self) -> Timestamp {
        *self.0.lock().unwrap()
    }
}

fn block<T>(future: impl Future<Output = T>) -> T {
    tauri::async_runtime::block_on(future)
}

fn utc(text: &str) -> Timestamp {
    Timestamp::from_str(text).unwrap()
}

/// 10:00 New York on the December expiry's own day.
fn ten() -> Timestamp {
    utc("2026-12-18T15:00:00Z")
}

fn dec18() -> Expiry {
    Expiry::from_ymd(2026, 12, 18).unwrap()
}

fn jan15() -> Expiry {
    Expiry::from_ymd(2027, 1, 15).unwrap()
}

fn uvxy() -> Symbol {
    Symbol::parse("UVXY").unwrap()
}

/// The chain read at `as_of`: strikes 20 to 27 by halves on both expiries,
/// a contract worth under two cents left out.
fn listing(as_of: Timestamp) -> ChainListing {
    let market = Market {
        spot: 23.41,
        rate: 0.04,
        carry_yield: 0.0,
    };
    let mut entries = Vec::new();
    for expiry in [dec18(), jan15()] {
        let years = expiry.years_from(as_of);
        for half in 40..=54 {
            let strike = f64::from(half) / 2.0;
            for right in [Call, Put] {
                let mid = american::value(right, &market, strike, 1.0, years, 201);
                if mid < 0.02 {
                    continue;
                }
                let cents = |x: f64| Decimal::from_str(&format!("{x:.6}")).unwrap();
                let text = Strike::parse(&format!("{strike}")).unwrap();
                entries.push(ListedEntry {
                    symbol: OccSymbol::new(uvxy(), expiry, right, text).unwrap(),
                    contract: Contract::standard(uvxy(), expiry, text, right),
                    quote: Quote::new(cents(mid - 0.01), cents(mid + 0.01), as_of).unwrap(),
                });
            }
        }
    }
    ChainListing {
        underlying: uvxy(),
        as_of,
        spot: Price::parse("23.41").unwrap(),
        entries,
    }
}

type DayShell = Shell<Hands, FixedBroker>;

/// A paper shell at `now` on a broker listing `chain` and holding
/// `positions`, the chain loaded and the holdings read.
fn shell_at(
    now: Timestamp,
    chain: ChainListing,
    positions: Vec<vega_app::ports::PositionLeg>,
) -> (DayShell, Hands) {
    let hands = Hands(Arc::new(Mutex::new(now)));
    let broker = FixedBroker {
        chain,
        positions,
        ..f3_broker(Vec::new())
    };
    let shell = Shell::with_account(hands.clone(), Environment::Paper, Some(broker));
    load(&shell);
    block(refresh_holdings(&shell, TimeDelta::zero()));
    (shell, hands)
}

fn load(shell: &DayShell) {
    block(commands::load_chain(
        shell,
        &ChainRequest {
            underlying: "UVXY".into(),
            include_nonstandard: false,
        },
    ))
    .expect("the broker lists the chain");
}

/// F4's shape on this chain: short two of the calls expiring today, long
/// three January calls.
const SHAPE: &[(&str, i32)] = &[("UVXY261218C00023500", -2), ("UVXY270115C00024000", 3)];

fn analysis(
    shell: &DayShell,
    legs: &[(&str, i32)],
) -> Result<(serde_json::Value, Vec<Vec<f64>>), IpcError> {
    let bytes = block(commands::analyze(shell, &live_request(legs)))?;
    Ok(payload::decode_message(&bytes).unwrap())
}

// Check 4

#[test]
fn m8_03_at_ten_on_expiry_day_the_position_analyses_with_six_hours_left() {
    let (shell, _) = shell_at(ten(), listing(ten()), Vec::new());
    let (view, curves) = analysis(&shell, SHAPE).expect("it analyses on expiry day");

    // Both expiries are there, the front one with no whole days left.
    let by_expiry = view["greeksByExpiry"].as_array().unwrap();
    let days: Vec<(&str, i64)> = by_expiry
        .iter()
        .map(|b| (b["expiry"].as_str().unwrap(), b["days"].as_i64().unwrap()))
        .collect();
    assert_eq!(days, [("2026-12-18", 0), ("2027-01-15", 28)]);
    // The short calls expiring today still have time value: their theta
    // is the position's gain from the afternoon, and their gamma is live.
    let front = &by_expiry[0]["greeks"];
    assert!(front["theta"].as_f64().unwrap() > 0.0, "{front}");
    assert!(front["gamma"].as_f64().unwrap() < 0.0, "{front}");
    assert!(front["delta"].as_f64().unwrap() < 0.0, "{front}");

    // Today's curve is not the expiry curve: six hours of value separate
    // them near the short strike.
    let (grid, today, at_expiry) = (&curves[0], &curves[1], &curves[2]);
    assert!(today.iter().chain(at_expiry).all(|v| v.is_finite()));
    let near = grid
        .iter()
        .position(|&s| s >= 23.5)
        .expect("the grid covers the short strike");
    assert!(
        (today[near] - at_expiry[near]).abs() > 1.0,
        "today {} against expiry {} at {}",
        today[near],
        at_expiry[near],
        grid[near]
    );
    // The front vol is read on six hours, not refused for having no days.
    let vol = view["assumptions"]["vol"].as_f64().unwrap();
    assert!((vol - 1.0).abs() < 0.15, "{vol}");
}

#[test]
fn m8_03_at_ten_on_expiry_day_the_strip_and_the_ticket_work() {
    let held = vec![
        holding("UVXY261218C00023500", -2, "0.30"),
        holding("UVXY270115C00024000", 3, "2.40"),
    ];
    let (shell, _) = shell_at(ten(), listing(ten()), held);
    let (_, curves) = analysis(&shell, SHAPE).unwrap();
    let strip = hedge(
        &shell,
        &HedgeRequest {
            source: live_request(SHAPE).source,
            grid: curves[0].clone(),
            cost: 0.002,
            risk_aversion: 0.001,
            spot_vol_per_dollar: 0.02,
            hard_to_borrow: false,
            position: None,
        },
    )
    .expect("the strip works on expiry day");
    assert!(strip.delta.is_finite() && strip.adjusted_delta.is_finite());
    assert!(strip.half_width.is_finite() && strip.half_width > 0.0);

    let request = TicketRequest {
        source: live_request(SHAPE).source,
        limit: None,
        trades: None,
        position: None,
    };
    let view = ticket(&shell, &request).expect("the ticket prices on expiry day");
    assert_eq!(view.problem, None);
    assert_eq!(view.quotes_as_of.as_deref(), Some("10:00:00 ET"));
    assert!(review_order(&shell, &request).is_ok());
}

// Check 5

#[test]
fn m8_03_after_the_close_that_day_the_analysis_is_refused_and_the_surviving_legs_can_be_closed() {
    // The account's short calls expired; it still holds the January calls.
    let held = vec![holding("UVXY270115C00024000", 3, "2.40")];
    let (shell, hands) = shell_at(ten(), listing(ten()), held);
    assert!(analysis(&shell, SHAPE).is_ok());

    // One minute after the close, with the chain as it was read at 10:00.
    *hands.0.lock().unwrap() = utc("2026-12-18T21:01:00Z");
    let refused = analysis(&shell, SHAPE).unwrap_err();
    let IpcError::Refused { code, message } = refused else {
        panic!("expected a refusal, got {refused:?}");
    };
    assert_eq!(code, FRONT_EXPIRED);
    assert!(message.contains("2026-12-18"), "{message}");
    // At 16:00 itself, too; a minute before, not.
    *hands.0.lock().unwrap() = utc("2026-12-18T21:00:00Z");
    assert!(analysis(&shell, SHAPE).is_err());
    *hands.0.lock().unwrap() = utc("2026-12-18T20:59:00Z");
    assert!(analysis(&shell, SHAPE).is_ok());

    // After the close, on a chain read after it: the surviving legs
    // analyse on their own, and a ticket closing them prices.
    let evening = utc("2026-12-18T21:05:00Z");
    *hands.0.lock().unwrap() = evening;
    load(&shell);
    let surviving: &[(&str, i32)] = &[("UVXY270115C00024000", 3)];
    assert!(analysis(&shell, surviving).is_ok());
    let closing = TicketRequest {
        source: live_request(surviving).source,
        limit: None,
        trades: Some(vec![TradeRequest {
            symbol: "UVXY270115C00024000".into(),
            quantity: -3,
        }]),
        position: None,
    };
    let view = ticket(&shell, &closing).expect("the closing ticket prices");
    let legs: Vec<_> = view
        .legs
        .iter()
        .map(|l| (l.symbol.as_str(), l.side.as_str(), l.intent.as_str()))
        .collect();
    assert_eq!(legs, [("UVXY270115C00024000", "sell", "close")]);
    assert_eq!(view.quantity, 3);
    assert_eq!(view.problem, None);
    assert!(!view.mid.is_empty());
}

#[test]
fn m8_03_a_chain_read_after_the_close_refuses_the_expired_front_on_its_own_time() {
    // The clock is not needed to know: the chain itself was read at 16:30.
    let after = utc("2026-12-18T21:30:00Z");
    let mut chain = listing(ten());
    chain.as_of = after;
    for entry in &mut chain.entries {
        let q = entry.quote;
        entry.quote = Quote::new(q.bid().value(), q.ask().value(), after).unwrap();
    }
    let (shell, _) = shell_at(after, chain, Vec::new());
    let refused = analysis(&shell, SHAPE).unwrap_err();
    assert!(matches!(refused, IpcError::Refused { code, .. } if code == FRONT_EXPIRED));
}

// Check 6

#[test]
fn m8_03_a_ticket_prices_when_the_first_expiry_has_no_atm_iv() {
    // F3 with December cut down to F4's own short call: no put below the
    // forward, so no ATM vol, and too few quotes for a smile.
    let mut chain = f3_broker(Vec::new()).chain;
    chain
        .entries
        .retain(|e| e.symbol.expiry() != dec18() || e.symbol.to_string() == "UVXY261218C00025000");
    let now = chain.as_of;
    let (shell, _) = shell_at(now, chain, Vec::new());

    // It cannot be analysed, and says why.
    let refused = block(commands::analyze(
        &shell,
        &live_request(vega_desktop::codegen::LIVE_F4_LEGS),
    ))
    .unwrap_err();
    assert!(
        matches!(&refused, IpcError::Invalid { message } if message.contains("implied vol")),
        "{refused:?}"
    );
    // It can still be priced and reviewed: an order is its quotes.
    let view = ticket(&shell, &f4_ticket_request(None)).expect("the ticket prices");
    assert_eq!(view.natural, "1.291024");
    assert_eq!(view.mid, "1.138539");
    assert_eq!(view.opposite, "0.986054");
    assert_eq!(view.problem, None);
    assert!(review_order(&shell, &f4_ticket_request(None)).is_ok());
}
