//! Plan unit M7-03, the shell's side: fresh prices on every ticket. Check
//! numbers refer to docs/PLAN.md. Checks 3 and 5, and the ticket's side of
//! the rest, are in `apps/desktop/ui/tests/ticket.test.tsx`.
//!
//! The broker lists F3 with every quote stamped 10:00:00 New York time, and
//! the clock is the test's to move.

use std::sync::{Arc, Mutex};

use vega_app::chain::{ChainListing, LiveChains, Series, build_chain};
use vega_app::ports::Clock;
use vega_app::tickets::{self, CHAIN_MAX_AGE, QUOTE_MAX_AGE, Unfresh};
use vega_desktop::codegen::{FixedBroker, f3_broker, f4_ticket_request};
use vega_desktop::commands::{self, Shell};
use vega_desktop::dto::{ChainRequest, IpcError, TicketView};
use vega_desktop::trading::{refresh_holdings, review_order, ticket};
use vega_domain::{Environment, OrderDraft, Quote, QuoteQuality, Symbol, TimeDelta, Timestamp};
use vega_testkit::strategies::f4;

/// A clock the test sets.
#[derive(Clone)]
struct Hands(Arc<Mutex<Timestamp>>);

impl Clock for Hands {
    fn now(&self) -> Timestamp {
        *self.0.lock().unwrap()
    }
}

impl Hands {
    fn set(&self, to: Timestamp) {
        *self.0.lock().unwrap() = to;
    }
}

fn block<T>(future: impl Future<Output = T>) -> T {
    tauri::async_runtime::block_on(future)
}

/// 10:00:00 in New York on F3's day, a November one: 15:00:00 UTC.
fn ten() -> Timestamp {
    f3_broker(Vec::new())
        .chain
        .as_of
        .date_naive()
        .and_hms_opt(15, 0, 0)
        .unwrap()
        .and_utc()
}

fn after(seconds: i64) -> Timestamp {
    ten() + TimeDelta::seconds(seconds)
}

/// F3 with every quote stamped 10:00:00, and leg `crossed` (an OCC symbol)
/// quoted with its bid and ask swapped.
fn listing(crossed: Option<&str>) -> ChainListing {
    let mut listing = f3_broker(Vec::new()).chain;
    listing.as_of = ten();
    for entry in &mut listing.entries {
        let (mut bid, mut ask) = (entry.quote.bid().value(), entry.quote.ask().value());
        if crossed == Some(entry.symbol.to_string().as_str()) {
            std::mem::swap(&mut bid, &mut ask);
            assert!(bid > ask, "the fixture leg has a spread to cross");
        }
        entry.quote = Quote::new(bid, ask, ten()).unwrap();
    }
    listing
}

fn broker(crossed: Option<&str>) -> FixedBroker {
    FixedBroker {
        chain: listing(crossed),
        ..f3_broker(Vec::new())
    }
}

type MovingShell = Shell<Hands, FixedBroker>;

fn load(shell: &MovingShell) {
    block(commands::load_chain(
        shell,
        &ChainRequest {
            underlying: "UVXY".into(),
            include_nonstandard: false,
        },
    ))
    .expect("the broker lists F3");
}

/// A paper shell whose chain was fetched with the clock at `fetched`.
fn shell_fetched_at(fetched: Timestamp, crossed: Option<&str>) -> (MovingShell, Hands) {
    let hands = Hands(Arc::new(Mutex::new(fetched)));
    let shell = Shell::with_account(hands.clone(), Environment::Paper, Some(broker(crossed)));
    load(&shell);
    block(refresh_holdings(&shell, TimeDelta::zero()));
    (shell, hands)
}

fn f4_ticket(shell: &MovingShell) -> TicketView {
    ticket(shell, &f4_ticket_request(None)).unwrap()
}

// Check 1

#[test]
fn m7_03_a_quote_stamped_ten_is_stale_at_thirty_one_seconds_past_and_two_sided_at_thirty() {
    assert_eq!(QUOTE_MAX_AGE, TimeDelta::seconds(30));
    let chain = build_chain(listing(None), Series::Standard)
        .unwrap()
        .snapshot;
    let draft = OrderDraft::open(&f4());
    let row = chain
        .slices()
        .iter()
        .flat_map(|s| s.calls().rows())
        .next()
        .unwrap();
    assert_eq!(row.quote.at(), ten());

    // The chain is fetched as the clock reads, so only the quote can be old.
    assert_eq!(
        row.quote.quality(after(30), QUOTE_MAX_AGE),
        QuoteQuality::TwoSided
    );
    assert_eq!(
        tickets::freshness(&draft, &chain, Some(after(30)), after(30)),
        Ok(())
    );
    assert_eq!(
        row.quote.quality(after(31), QUOTE_MAX_AGE),
        QuoteQuality::Stale
    );
    assert_eq!(
        tickets::freshness(&draft, &chain, Some(after(31)), after(31)),
        Err(Unfresh::Quote {
            leg: 0,
            quality: QuoteQuality::Stale
        })
    );
}

#[test]
fn m7_03_a_quotes_age_is_its_age_on_the_clock_not_against_the_newest_quote() {
    // The chain's own as-of is its newest quote, 10:00:00: against that no
    // quote is ever old. Against the clock, half a minute on, all are.
    let (shell, _) = shell_fetched_at(after(30), None);
    let fresh = f4_ticket(&shell);
    assert_eq!((fresh.problem, fresh.problem_code), (None, None));

    let (shell, _) = shell_fetched_at(after(31), None);
    let stale = f4_ticket(&shell);
    assert_eq!(stale.problem_code.as_deref(), Some("quote_stale"));
    let problem = stale.problem.unwrap();
    assert!(problem.contains("Leg 1"), "{problem}");
    assert!(problem.contains("stale"), "{problem}");
    // The prices are still shown; it is review that is refused.
    assert_eq!(stale.mid, "1.138539");
    assert!(matches!(
        review_order(&shell, &f4_ticket_request(None)),
        Err(IpcError::Invalid { message }) if message == problem
    ));
}

// Check 2

#[test]
fn m7_03_a_chain_fetched_at_ten_with_the_clock_at_two_is_a_stale_chain() {
    let (shell, hands) = shell_fetched_at(ten(), None);
    assert_eq!(f4_ticket(&shell).problem_code, None);

    hands.set(ten() + TimeDelta::hours(4));
    let view = f4_ticket(&shell);
    assert_eq!(view.problem_code.as_deref(), Some("stale_chain"));
    let problem = view.problem.unwrap();
    assert!(problem.contains("4 hours ago"), "{problem}");
    assert!(problem.contains("Reload"), "{problem}");
    let refused = review_order(&shell, &f4_ticket_request(None));
    assert!(matches!(refused, Err(IpcError::Invalid { message }) if message == problem));

    // Loading the chain again is what clears it. (The quotes the broker
    // serves are still stamped 10:00, so now it is the quotes that are old.)
    load(&shell);
    assert_eq!(
        f4_ticket(&shell).problem_code.as_deref(),
        Some("quote_stale")
    );
}

#[test]
fn m7_03_sixty_seconds_is_the_limit_on_a_chains_age() {
    assert_eq!(CHAIN_MAX_AGE, TimeDelta::seconds(60));
    let chain = build_chain(listing(None), Series::Standard)
        .unwrap()
        .snapshot;
    let draft = OrderDraft::open(&f4());
    // Quotes restamped as the clock reads, so only the fetch can be old.
    let at = |seconds| tickets::freshness(&draft, &restamped(seconds), Some(ten()), after(seconds));
    assert_eq!(at(60), Ok(()));
    assert_eq!(
        at(61),
        Err(Unfresh::StaleChain {
            age: Some(TimeDelta::seconds(61))
        })
    );
    // A chain never fetched by the clock has no age to trust.
    assert_eq!(
        tickets::freshness(&draft, &chain, None, ten()),
        Err(Unfresh::StaleChain { age: None })
    );
}

/// F3 with every quote stamped `seconds` after ten.
fn restamped(seconds: i64) -> vega_domain::ChainSnapshot {
    let mut listing = listing(None);
    for entry in &mut listing.entries {
        let quote = entry.quote;
        entry.quote = Quote::new(quote.bid().value(), quote.ask().value(), after(seconds)).unwrap();
    }
    listing.as_of = after(seconds);
    (*build_chain(listing, Series::Standard).unwrap().snapshot).clone()
}

#[test]
fn m7_03_a_chain_loaded_without_the_clock_has_no_fetch_time() {
    let chains = LiveChains::new();
    let uvxy = Symbol::parse("UVXY").unwrap();
    block(chains.load(&broker(None), &uvxy, Series::Standard)).unwrap();
    assert_eq!(chains.fetched(&uvxy), None);
    block(chains.load_at(&broker(None), &uvxy, Series::Standard, after(5))).unwrap();
    assert_eq!(chains.fetched(&uvxy), Some(after(5)));
}

// Check 4

#[test]
fn m7_03_a_crossed_leg_is_named_with_its_quality() {
    // F4's second leg, the Jan 30 call.
    let (shell, _) = shell_fetched_at(ten(), Some("UVXY270115C00030000"));
    let view = f4_ticket(&shell);
    assert_eq!(view.problem_code.as_deref(), Some("quote_crossed"));
    let problem = view.problem.unwrap();
    assert!(problem.contains("Leg 2"), "{problem}");
    assert!(problem.contains("crossed"), "{problem}");
    assert!(matches!(
        review_order(&shell, &f4_ticket_request(None)),
        Err(IpcError::Invalid { message }) if message == problem
    ));

    // The first leg crossed instead names the first.
    let (shell, _) = shell_fetched_at(ten(), Some("UVXY261218C00025000"));
    let view = f4_ticket(&shell);
    assert_eq!(view.problem_code.as_deref(), Some("quote_crossed"));
    assert!(view.problem.unwrap().contains("Leg 1"));

    // A crossed quote elsewhere in the chain is no concern of this order.
    let (shell, _) = shell_fetched_at(ten(), Some("UVXY261218C00030000"));
    assert_eq!(f4_ticket(&shell).problem_code, None);
}

// Check 5, the shell's side

#[test]
fn m7_03_the_ticket_says_when_its_quotes_were_fetched_in_new_york_time() {
    let (shell, hands) = shell_fetched_at(after(7), None);
    assert_eq!(
        f4_ticket(&shell).quotes_as_of.as_deref(),
        Some("10:00:07 ET")
    );
    // It is the fetch that is timed, not the asking.
    hands.set(after(20));
    assert_eq!(
        f4_ticket(&shell).quotes_as_of.as_deref(),
        Some("10:00:07 ET")
    );
    load(&shell);
    assert_eq!(
        f4_ticket(&shell).quotes_as_of.as_deref(),
        Some("10:00:20 ET")
    );
}

// Check 6

#[test]
fn m7_03_f4s_ticket_figures_are_unchanged_on_a_fresh_chain() {
    let (shell, _) = shell_fetched_at(ten(), None);
    let view = f4_ticket(&shell);
    assert_eq!(view.natural, "1.291024");
    assert_eq!(view.mid, "1.138539");
    assert_eq!(view.opposite, "0.986054");
    assert_eq!(view.limit, "1.14");
    assert_eq!(view.buying_power.as_deref(), Some("1114.00"));
    assert_eq!((&view.problem, &view.problem_code), (&None, &None));
    assert_eq!(view.session_note, None);
    // And the generated ticket the UI tests read differs from this one only
    // in when it was fetched.
    let generated = vega_desktop::codegen::f4_ticket();
    assert_eq!(
        TicketView {
            quotes_as_of: generated.quotes_as_of.clone(),
            // The generated one is priced at the close, this one at 10:00.
            session_note: generated.session_note.clone(),
            ..view
        },
        generated
    );
    assert!(review_order(&shell, &f4_ticket_request(None)).is_ok());
}

// Staging an order outside the session.

/// `hour:minute` New York time, `days` after F3's day (a Friday).
fn new_york(days: i64, hour: u32, minute: u32) -> Timestamp {
    // November: New York is five hours behind UTC.
    let midnight = ten().date_naive().and_hms_opt(5, 0, 0).unwrap().and_utc();
    midnight
        + TimeDelta::days(days)
        + TimeDelta::hours(i64::from(hour))
        + TimeDelta::minutes(i64::from(minute))
}

#[test]
fn m7_03_the_regular_session_is_weekdays_from_half_past_nine_to_four() {
    use vega_domain::in_regular_session as open;
    assert!(!open(new_york(0, 9, 29)));
    assert!(open(new_york(0, 9, 30)));
    assert!(open(new_york(0, 15, 59)));
    assert!(!open(new_york(0, 16, 0)));
    assert!(!open(new_york(0, 18, 30)));
    // Saturday and Sunday, at an hour the market would be open.
    assert!(!open(new_york(1, 11, 0)));
    assert!(!open(new_york(2, 11, 0)));
    assert!(open(new_york(3, 11, 0)));
}

#[test]
fn m7_03_an_order_can_be_staged_in_the_evening_from_the_days_last_quotes() {
    // Quotes last moved at 10:00; the chain is fetched at 20:00, hours
    // after the close. In the session that would be a stale quote.
    let evening = new_york(0, 20, 0);
    let (shell, _) = shell_fetched_at(evening, None);
    let view = f4_ticket(&shell);
    assert_eq!((&view.problem, &view.problem_code), (&None, &None));
    assert_eq!(view.mid, "1.138539");
    assert_eq!(view.quotes_as_of.as_deref(), Some("20:00:00 ET"));
    assert_eq!(view.session_note.as_deref(), Some(tickets::MARKET_CLOSED));
    assert!(review_order(&shell, &f4_ticket_request(None)).is_ok());

    // The weekend is the same.
    let (shell, _) = shell_fetched_at(new_york(1, 11, 0), None);
    let view = f4_ticket(&shell);
    assert_eq!(view.problem, None);
    assert!(view.session_note.is_some());
    // And in the session there is no note, and the clock rules again.
    let (shell, _) = shell_fetched_at(after(10), None);
    assert_eq!(f4_ticket(&shell).session_note, None);
}

#[test]
fn m7_03_a_staged_orders_chain_must_still_be_freshly_fetched() {
    let evening = new_york(0, 20, 0);
    let (shell, hands) = shell_fetched_at(evening, None);
    hands.set(evening + TimeDelta::seconds(61));
    assert_eq!(
        f4_ticket(&shell).problem_code.as_deref(),
        Some("stale_chain")
    );
}

#[test]
fn m7_03_outside_the_session_a_leg_last_quoted_long_before_the_rest_is_stale() {
    // Every quote at 10:00 but F4's Jan 30 call, last quoted 16 minutes
    // earlier: not a closing price, whatever the hour.
    let draft = OrderDraft::open(&f4());
    let behind = |minutes: i64| {
        let mut listing = listing(None);
        for entry in &mut listing.entries {
            if entry.symbol.to_string() == "UVXY270115C00030000" {
                let quote = entry.quote;
                entry.quote = Quote::new(
                    quote.bid().value(),
                    quote.ask().value(),
                    ten() - TimeDelta::minutes(minutes),
                )
                .unwrap();
            }
        }
        let chain = build_chain(listing, Series::Standard).unwrap().snapshot;
        let evening = new_york(0, 20, 0);
        tickets::freshness(&draft, &chain, Some(evening), evening)
    };
    assert_eq!(tickets::CLOSED_QUOTE_MAX_AGE, TimeDelta::minutes(15));
    assert_eq!(behind(15), Ok(()));
    assert_eq!(
        behind(16),
        Err(Unfresh::Quote {
            leg: 1,
            quality: QuoteQuality::Stale
        })
    );
}

#[test]
fn m7_03_a_crossed_leg_is_refused_outside_the_session_too() {
    let (shell, _) = shell_fetched_at(new_york(0, 20, 0), Some("UVXY270115C00030000"));
    assert_eq!(
        f4_ticket(&shell).problem_code.as_deref(),
        Some("quote_crossed")
    );
}
