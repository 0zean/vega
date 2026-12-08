//! Plan unit M10-03: positions, P&L, close and roll. Check numbers refer to
//! docs/PLAN.md. What Alpaca's fills say of each leg's price is
//! `crates/vega-alpaca/tests/m10_03_leg_prices.rs`; the drawer itself is
//! `apps/desktop/ui/tests/positions.test.tsx`.
//!
//! Every test runs on a temporary SQLite file, against a broker in memory
//! whose quotes and holdings the test can move, as a market does.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use rusqlite::Connection;
use vega_app::analysis::Entry;
use vega_app::chain::ChainListing;
use vega_app::ports::{
    AccountSource, Balances, LiveChainSource, OrderGateway, OrderReport, PortError, PositionLeg,
};
use vega_desktop::codegen::{
    LIVE_F4_LEGS, StoppedClock, f3_listing, f4_holdings, fixture_account, holding, live_request,
};
use vega_desktop::commands::{Shell, analyze, load_chain, resolve};
use vega_desktop::dto::{
    AnalysisSource, AnalysisView, AnalyzeRequest, ChainRequest, IpcError, LegRequest,
    PositionTicket, PositionView, PositionsView, TicketRequest,
};
use vega_desktop::journal::{Journal, Origin};
use vega_desktop::payload::decode_message;
use vega_desktop::positions::{NO_CHAIN, NO_FILL_PRICE, group_lots, positions};
use vega_desktop::store::SCHEMA_VERSION;
use vega_desktop::trading::{
    apply_update, refresh_holdings, reread_orders, review_order, submit_order, ticket,
};
use vega_domain::{
    Decimal, Environment, Execution, LegPrice, Money, OrderState, OrderUpdate, Quote,
    ReviewedOrder, SubmittedOrder, Symbol, TimeDelta, Timestamp, TradeEvent,
};
use vega_testkit::strategies::f4;

const DEC_25: &str = "UVXY261218C00025000";
const JAN_30: &str = "UVXY270115C00030000";
const JAN_25: &str = "UVXY270115C00025000";

fn block<T>(future: impl Future<Output = T>) -> T {
    tauri::async_runtime::block_on(future)
}

fn dec(text: &str) -> Decimal {
    Decimal::from_str(text).unwrap()
}

// A broker whose quotes, holdings and order reports the test sets.

#[derive(Clone)]
struct Desk {
    balances: Balances,
    listing: Arc<Mutex<ChainListing>>,
    holdings: Arc<Mutex<Vec<PositionLeg>>>,
    reports: Arc<Mutex<BTreeMap<String, OrderReport>>>,
    sent: Arc<AtomicU64>,
}

impl Desk {
    fn new() -> Self {
        Self {
            balances: fixture_account().0,
            listing: Arc::new(Mutex::new(f3_listing())),
            holdings: Arc::default(),
            reports: Arc::default(),
            sent: Arc::default(),
        }
    }

    /// The contract is now quoted `bid` at `ask`, at the chain's own time.
    fn quote(&self, symbol: &str, bid: &str, ask: &str) {
        let mut listing = self.listing.lock().unwrap();
        let at = listing.as_of;
        let entry = listing
            .entries
            .iter_mut()
            .find(|e| e.symbol.to_string() == symbol)
            .unwrap_or_else(|| panic!("{symbol} is not listed"));
        entry.quote = Quote::new(dec(bid), dec(ask), at).unwrap();
    }

    fn holds(&self, legs: Vec<PositionLeg>) {
        *self.holdings.lock().unwrap() = legs;
    }
}

impl AccountSource for Desk {
    async fn balances(&self) -> Result<Balances, PortError> {
        Ok(self.balances.clone())
    }

    async fn positions(&self) -> Result<Vec<PositionLeg>, PortError> {
        Ok(self.holdings.lock().unwrap().clone())
    }
}

impl LiveChainSource for Desk {
    async fn listing(&self, _: &Symbol) -> Result<ChainListing, PortError> {
        Ok(self.listing.lock().unwrap().clone())
    }
}

impl OrderGateway for Desk {
    fn client_order_id(&self, order: &ReviewedOrder) -> String {
        vega_alpaca::orders::client_order_id(order.id())
    }

    async fn report(&self, client_order_id: &str) -> Result<Option<OrderReport>, PortError> {
        Ok(self.reports.lock().unwrap().get(client_order_id).cloned())
    }

    async fn submit(&self, order: &ReviewedOrder) -> Result<SubmittedOrder, PortError> {
        let n = self.sent.fetch_add(1, Ordering::SeqCst) + 1;
        Ok(SubmittedOrder {
            order: order.clone(),
            broker_id: format!("order-{n}"),
            client_order_id: self.client_order_id(order),
            replaces: None,
        })
    }

    async fn cancel(&self, _: &str) -> Result<(), PortError> {
        Ok(())
    }
}

// Shells with a journal.

struct TempDb {
    _dir: tempfile::TempDir,
    path: PathBuf,
}

fn temp_db() -> TempDb {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("vega.sqlite");
    TempDb { _dir: dir, path }
}

type TestShell = Shell<StoppedClock, Desk>;

fn uvxy() -> ChainRequest {
    ChainRequest {
        underlying: "UVXY".into(),
        include_nonstandard: false,
    }
}

/// Loads the chain again and reads the holdings again, as the drawer and
/// a ticket do.
fn refresh(shell: &TestShell) {
    block(async {
        load_chain(shell, &uvxy()).await.unwrap();
        refresh_holdings(shell, TimeDelta::zero()).await;
    });
}

/// A paper shell on `desk` with F3 loaded and the journal at `path`.
fn shell_on(desk: Desk, path: &Path) -> TestShell {
    let shell = Shell::with_account(
        StoppedClock(f3_listing().as_of),
        Environment::Paper,
        Some(desk),
    );
    shell
        .attach_journal(Journal::open(path).unwrap())
        .expect("the shell has no journal yet");
    refresh(&shell);
    shell
}

fn opening(legs: &[(&str, i32)]) -> TicketRequest {
    TicketRequest {
        source: live_request(legs).source,
        limit: None,
        trades: None,
        position: None,
    }
}

fn on_position(action: PositionTicket) -> TicketRequest {
    TicketRequest {
        position: Some(action),
        ..opening(LIVE_F4_LEGS)
    }
}

/// Reviews and sends `request`. Returns the broker's id and the id it
/// was sent under.
fn send(shell: &TestShell, request: &TicketRequest) -> (String, String) {
    let reviewed = review_order(shell, request).unwrap();
    let sent = block(submit_order(shell, &reviewed.review_id)).unwrap();
    assert_eq!(sent.journal_problem, None);
    (sent.broker_id, sent.client_order_id)
}

/// One unit filled at the net `price`, each leg at its own.
fn fill(order: &(String, String), id: &str, price: &str, legs: &[(&str, &str)]) -> OrderUpdate {
    OrderUpdate {
        broker_id: order.0.clone(),
        client_order_id: order.1.clone(),
        event: TradeEvent::Fill {
            execution: Execution {
                id: id.to_string(),
                qty: Decimal::ONE,
                price: dec(price),
                at: Timestamp::from_str("2026-11-30T15:00:01Z").unwrap(),
                legs: legs
                    .iter()
                    .map(|&(symbol, price)| LegPrice {
                        symbol: symbol.to_string(),
                        price: dec(price),
                    })
                    .collect(),
            },
        },
    }
}

/// F4 opened and filled at 1.62 and 1.46, and held by the account.
fn open_f4(shell: &TestShell, desk: &Desk) {
    let order = send(shell, &opening(LIVE_F4_LEGS));
    let filled = fill(
        &order,
        "exec-1",
        "1.14",
        &[(DEC_25, "1.62"), (JAN_30, "1.46")],
    );
    apply_update(shell, &filled);
    desk.holds(f4_holdings());
    refresh(shell);
}

/// The market moves: the Dec 25 call's mid to 1.20, the Jan 30 call's to
/// 1.60.
fn move_marks(shell: &TestShell, desk: &Desk) {
    desk.quote(DEC_25, "1.15", "1.25");
    desk.quote(JAN_30, "1.55", "1.65");
    refresh(shell);
}

fn only(view: &PositionsView) -> &PositionView {
    assert_eq!(view.positions.len(), 1, "{:?}", view.positions);
    &view.positions[0]
}

fn money(text: &Option<String>) -> Decimal {
    dec(text.as_deref().expect("an amount"))
}

fn legs_of(position: &PositionView) -> Vec<(&str, i32)> {
    position
        .legs
        .iter()
        .map(|l| (l.symbol.as_str(), l.leg.quantity))
        .collect()
}

fn ticket_legs(shell: &TestShell, request: &TicketRequest) -> Vec<(String, String, String, u32)> {
    ticket(shell, request)
        .unwrap()
        .legs
        .into_iter()
        .map(|l| (l.side, l.ratio, l.symbol, l.intent))
        .map(|(side, ratio, symbol, intent)| (side, symbol, intent, ratio))
        .collect()
}

fn leg(side: &str, symbol: &str, intent: &str, ratio: u32) -> (String, String, String, u32) {
    (side.into(), symbol.into(), intent.into(), ratio)
}

// Check 1

#[test]
fn m10_03_f4_filled_at_162_and_146_is_one_position_costing_114_and_up_126_at_the_new_marks() {
    let db = temp_db();
    let desk = Desk::new();
    let shell = shell_on(desk.clone(), &db.path);
    assert!(positions(&shell).unwrap().positions.is_empty());

    open_f4(&shell, &desk);

    let view = positions(&shell).unwrap();
    assert!(view.ungrouped.is_empty());
    assert_eq!(view.journal_problem, None);
    let held = only(&view);
    assert_eq!(
        (held.underlying.as_str(), held.origin.as_str()),
        ("UVXY", "order")
    );
    assert!(held.open);
    assert_eq!(legs_of(held), [(DEC_25, -2), (JAN_30, 3)]);
    // 3 × 1.46 × 100 paid, 2 × 1.62 × 100 received.
    assert_eq!(money(&held.cost), dec("114"));
    assert_eq!(money(&held.realised), Decimal::ZERO);
    // Each leg keeps the price it filled at, and its own cost.
    let entries: Vec<_> = held.legs.iter().map(|l| l.entry.as_deref()).collect();
    assert_eq!(entries, [Some("1.62"), Some("1.46")]);
    assert_eq!(money(&held.legs[0].cost), dec("-324"));
    assert_eq!(money(&held.legs[1].cost), dec("438"));
    // F3's mids are the prices it filled at, to the cent: nothing gained
    // yet but the fractions of a cent between them.
    assert!(money(&held.unrealised).abs() < dec("1"));
    assert!(held.missing.is_empty());
    assert!(held.marks_as_of.as_deref().unwrap().ends_with(" ET"));

    move_marks(&shell, &desk);

    let view = positions(&shell).unwrap();
    let held = only(&view);
    let marks: Vec<_> = held.legs.iter().map(|l| l.mark.as_deref()).collect();
    assert_eq!(marks, [Some("1.2"), Some("1.6")]);
    // The short calls: sold at 1.62, now 1.20, two of them: +84. The long:
    // bought at 1.46, now 1.60, three of them: +42.
    assert_eq!(money(&held.legs[0].unrealised), dec("84"));
    assert_eq!(money(&held.legs[1].unrealised), dec("42"));
    assert_eq!(money(&held.unrealised), dec("126"));
    assert_eq!(money(&held.cost), dec("114"));
    assert!(held.missing.is_empty() && held.problem.is_none());
}

#[test]
fn m10_03_a_position_survives_the_session_with_its_leg_prices() {
    let db = temp_db();
    let desk = Desk::new();
    {
        let shell = shell_on(desk.clone(), &db.path);
        open_f4(&shell, &desk);
    }
    let shell = shell_on(desk, &db.path);
    let view = positions(&shell).unwrap();
    assert_eq!(money(&only(&view).cost), dec("114"));
    let journal = shell.journal().unwrap().lock().unwrap();
    let prices: Vec<_> = journal.strategies().unwrap()[0]
        .lots
        .iter()
        .map(|lot| lot.price)
        .collect();
    assert_eq!(prices, [Some(dec("1.62")), Some(dec("1.46"))]);
}

// Check 2

#[test]
fn m10_03_close_buys_2_dec_25_and_sells_3_jan_30_and_its_fill_closes_the_same_strategy() {
    let db = temp_db();
    let desk = Desk::new();
    let shell = shell_on(desk.clone(), &db.path);
    open_f4(&shell, &desk);
    move_marks(&shell, &desk);
    let id = only(&positions(&shell).unwrap()).id;

    let close = on_position(PositionTicket::Close { strategy: id });
    assert_eq!(
        ticket_legs(&shell, &close),
        [
            leg("buy", DEC_25, "close", 2),
            leg("sell", JAN_30, "close", 3)
        ]
    );
    let priced = ticket(&shell, &close).unwrap();
    assert_eq!(priced.quantity, 1);
    // 2 × 1.20 paid, 3 × 1.60 received: a credit of 2.40 a unit.
    assert_eq!(
        (priced.mid.as_str(), priced.limit.as_str()),
        ("-2.4", "-2.40")
    );
    assert_eq!(priced.problem, None);

    let order = send(&shell, &close);
    // Sent and working: the position is as it was.
    assert!(only(&positions(&shell).unwrap()).open);
    let filled = fill(
        &order,
        "exec-2",
        "-2.40",
        &[(DEC_25, "1.20"), (JAN_30, "1.60")],
    );
    apply_update(&shell, &filled);
    desk.holds(Vec::new());
    refresh(&shell);

    let view = positions(&shell).unwrap();
    let closed = only(&view);
    assert_eq!(closed.id, id);
    assert!(!closed.open);
    assert!(closed.legs.is_empty());
    assert_eq!(money(&closed.realised), dec("126"));
    assert_eq!(money(&closed.cost), Decimal::ZERO);
    assert_eq!(money(&closed.unrealised), Decimal::ZERO);
    assert!(view.ungrouped.is_empty());
    // The journal agrees: one strategy, four lots, nothing left.
    let journal = shell.journal().unwrap().lock().unwrap();
    let strategies = journal.strategies().unwrap();
    assert_eq!(strategies.len(), 1);
    assert_eq!(strategies[0].lots.len(), 4);
    assert_eq!(strategies[0].position, None);
    drop(journal);

    // Nothing is left to close or roll.
    let again = ticket(&shell, &close).unwrap_err();
    assert!(matches!(&again, IpcError::Invalid { message } if message.contains("closed")));
}

#[test]
fn m10_03_a_roll_closes_one_leg_and_opens_the_next_in_the_same_strategy() {
    let db = temp_db();
    let desk = Desk::new();
    let shell = shell_on(desk.clone(), &db.path);
    open_f4(&shell, &desk);
    let id = only(&positions(&shell).unwrap()).id;

    let roll = on_position(PositionTicket::Roll {
        strategy: id,
        leg: DEC_25.into(),
        to: JAN_25.into(),
    });
    assert_eq!(
        ticket_legs(&shell, &roll),
        [
            leg("buy", DEC_25, "close", 1),
            leg("sell", JAN_25, "open", 1)
        ]
    );
    assert_eq!(ticket(&shell, &roll).unwrap().quantity, 2);

    let order = send(&shell, &roll);
    for (n, id) in ["exec-2", "exec-3"].into_iter().enumerate() {
        let mut update = fill(&order, id, "-0.50", &[(DEC_25, "1.50"), (JAN_25, "2.00")]);
        if n == 0 {
            let TradeEvent::Fill { execution } = update.event else {
                unreachable!()
            };
            update.event = TradeEvent::PartialFill { execution };
        }
        apply_update(&shell, &update);
    }

    let view = positions(&shell).unwrap();
    let held = only(&view);
    assert_eq!(held.id, id);
    assert_eq!(legs_of(held), [(JAN_30, 3), (JAN_25, -2)]);
    // The Dec calls were sold at 1.62 and bought back at 1.50: +24.
    assert_eq!(money(&held.realised), dec("24"));
    // What is open: the long at 438, the new short at −400.
    assert_eq!(money(&held.cost), dec("38"));

    // A contract the position already holds, a leg it does not, a
    // contract the chain does not list, and the leg's own contract are
    // each refused in words.
    desk.holds(vec![
        holding(JAN_30, 3, "1.46"),
        holding(JAN_25, -2, "2.00"),
    ]);
    refresh(&shell);
    for (leg, to, says) in [
        (JAN_30, JAN_25, "already holds"),
        ("UVXY261218C00030000", JAN_25, "holds no"),
        (JAN_30, "UVXY270115C00999000", "not in the chain"),
        (JAN_30, JAN_30, "different contract"),
    ] {
        let refused = ticket(
            &shell,
            &on_position(PositionTicket::Roll {
                strategy: id,
                leg: leg.into(),
                to: to.into(),
            }),
        )
        .unwrap_err();
        assert!(
            matches!(&refused, IpcError::Invalid { message } if message.contains(says)),
            "{leg} to {to}: {refused:?}"
        );
    }
}

#[test]
fn m10_03_a_position_the_account_does_not_hold_is_not_closed() {
    // The journal says F4; the account holds one of the three long calls
    // fewer (sold elsewhere). Nothing is reviewed against a holding that
    // is not there.
    let db = temp_db();
    let desk = Desk::new();
    let shell = shell_on(desk.clone(), &db.path);
    open_f4(&shell, &desk);
    desk.holds(vec![
        holding(DEC_25, -2, "1.62"),
        holding(JAN_30, 2, "1.46"),
    ]);
    refresh(&shell);
    let id = only(&positions(&shell).unwrap()).id;
    let close = on_position(PositionTicket::Close { strategy: id });
    let refused = review_order(&shell, &close).unwrap_err();
    assert!(
        matches!(&refused, IpcError::Refused { code, .. } if code == "not_held"),
        "{refused:?}"
    );
    // A position and trades at once is no ticket at all.
    let both = TicketRequest {
        trades: Some(Vec::new()),
        ..close
    };
    assert!(matches!(
        ticket(&shell, &both),
        Err(IpcError::Invalid { .. })
    ));
    // And a position the journal does not hold.
    let unknown = on_position(PositionTicket::Close { strategy: id + 7 });
    assert!(matches!(
        ticket(&shell, &unknown),
        Err(IpcError::Invalid { .. })
    ));
}

// Check 3

/// The request the strategy bar makes of a position selected in the
/// drawer: its legs, each with the price it was entered at.
fn selected(position: &PositionView) -> AnalyzeRequest {
    AnalyzeRequest {
        source: AnalysisSource::Live {
            underlying: position.underlying.clone(),
            legs: position
                .legs
                .iter()
                .map(|l| LegRequest {
                    symbol: l.symbol.clone(),
                    quantity: l.leg.quantity,
                    entry: l.entry.clone(),
                })
                .collect(),
        },
        ..live_request(LIVE_F4_LEGS)
    }
}

#[test]
fn m10_03_a_selected_position_is_analysed_at_its_leg_prices() {
    let db = temp_db();
    let desk = Desk::new();
    let shell = shell_on(desk.clone(), &db.path);
    open_f4(&shell, &desk);
    move_marks(&shell, &desk);
    let view = positions(&shell).unwrap();
    let request = selected(only(&view));

    let resolved = resolve(&shell, &request).unwrap();
    assert_eq!(resolved.request.entry, Entry::LegPrices);
    assert_eq!(
        resolved.request.strategy.entry_cost(),
        Some(Money::new(dec("114")))
    );
    assert_eq!(resolved.request.strategy.legs().len(), f4().legs().len());

    // The analysis is of what was paid, not of what it would cost now: at
    // the new mids F4 costs 3 × 1.60 − 2 × 1.20 = 2.40 a unit.
    let entry_cost = |request: &AnalyzeRequest| {
        let bytes = block(analyze(&shell, request)).unwrap();
        let (view, _): (AnalysisView, _) = decode_message(&bytes).unwrap();
        view.entry_cost
    };
    assert_eq!(entry_cost(&request), 114.0);
    assert_eq!(entry_cost(&live_request(LIVE_F4_LEGS)), 240.0);

    // Some legs with a price and some without is refused, as is a price
    // that is not one.
    let AnalysisSource::Live { underlying, legs } = &request.source else {
        unreachable!()
    };
    let with_legs = |legs: Vec<LegRequest>| AnalyzeRequest {
        source: AnalysisSource::Live {
            underlying: underlying.clone(),
            legs,
        },
        ..request.clone()
    };
    let mut mixed = legs.clone();
    mixed[1].entry = None;
    let refused = resolve(&shell, &with_legs(mixed)).unwrap_err();
    assert!(matches!(&refused, IpcError::Invalid { message } if message.contains("every leg")));
    let mut bad = legs.clone();
    bad[0].entry = Some("cheap".into());
    let refused = resolve(&shell, &with_legs(bad)).unwrap_err();
    assert!(matches!(&refused, IpcError::Invalid { message } if message.contains("entry price")));
}

// Check 4

#[test]
fn m10_03_a_one_sided_mark_leaves_that_leg_unavailable_and_the_total_partial() {
    let db = temp_db();
    let desk = Desk::new();
    let shell = shell_on(desk.clone(), &db.path);
    open_f4(&shell, &desk);
    move_marks(&shell, &desk);
    // The Jan 30 call loses its bid.
    desk.quote(JAN_30, "0", "1.65");
    refresh(&shell);

    let view = positions(&shell).unwrap();
    let held = only(&view);
    let long = &held.legs[1];
    assert_eq!(long.mark, None);
    assert_eq!(long.mark_problem.as_deref(), Some("quote_one_sided"));
    assert_eq!(long.unrealised, None);
    // What it cost is still known.
    assert_eq!(money(&long.cost), dec("438"));
    // The total is the short leg's alone, and says what it leaves out.
    assert_eq!(money(&held.unrealised), dec("84"));
    assert_eq!(held.missing, [JAN_30]);
    assert_eq!(held.legs[0].mark_problem, None);
    assert_eq!(money(&held.cost), dec("114"));

    // With no chain loaded at all, no leg has a mark and nothing is summed.
    let cold = Shell::with_account(
        StoppedClock(f3_listing().as_of),
        Environment::Paper,
        Some(desk),
    );
    drop(shell);
    cold.attach_journal(Journal::open(&db.path).unwrap())
        .unwrap();
    let view = positions(&cold).unwrap();
    let held = only(&view);
    assert!(
        held.legs
            .iter()
            .all(|l| l.mark_problem.as_deref() == Some(NO_CHAIN))
    );
    assert_eq!(held.missing, [DEC_25, JAN_30]);
    assert_eq!(money(&held.unrealised), Decimal::ZERO);
    assert_eq!(held.marks_as_of, None);
}

// Check 5

#[test]
fn m10_03_two_unrelated_fills_are_ungrouped_until_grouped_and_the_grouping_persists() {
    let db = temp_db();
    let desk = Desk::new();
    let shell = shell_on(desk.clone(), &db.path);
    // Two single-leg orders: each fill names only its net price, which is
    // its leg's.
    let first = send(&shell, &opening(&[(DEC_25, 1)]));
    apply_update(&shell, &fill(&first, "exec-1", "1.62", &[]));
    let second = send(&shell, &opening(&[(JAN_30, 2)]));
    for id in ["exec-2", "exec-3"] {
        apply_update(&shell, &fill(&second, id, "1.46", &[]));
    }

    let view = positions(&shell).unwrap();
    assert!(view.positions.is_empty());
    let lots: Vec<_> = view
        .ungrouped
        .iter()
        .map(|l| (l.symbol.as_str(), l.quantity, l.price.as_deref()))
        .collect();
    assert_eq!(
        lots,
        [
            (DEC_25, 1, Some("1.62")),
            (JAN_30, 1, Some("1.46")),
            (JAN_30, 1, Some("1.46"))
        ]
    );
    assert!(view.ungrouped.iter().all(|l| l.underlying == "UVXY"));

    let ids: Vec<u32> = view.ungrouped.iter().map(|l| l.id).collect();
    let grouped = group_lots(&shell, &ids).unwrap();
    assert!(grouped.ungrouped.is_empty());
    let held = only(&grouped);
    assert_eq!(held.origin, "manual");
    assert_eq!(legs_of(held), [(DEC_25, 1), (JAN_30, 2)]);
    assert_eq!(money(&held.cost), dec("454"));

    // Grouping them again, or grouping nothing, is refused in words.
    for lots in [ids.as_slice(), &[]] {
        assert!(matches!(
            group_lots(&shell, lots),
            Err(IpcError::Invalid { .. })
        ));
    }

    // Another session, the same file.
    drop(shell);
    let shell = shell_on(desk, &db.path);
    let view = positions(&shell).unwrap();
    assert!(view.ungrouped.is_empty());
    assert_eq!(only(&view).id, held.id);
    assert_eq!(legs_of(only(&view)), [(DEC_25, 1), (JAN_30, 2)]);
    let journal = shell.journal().unwrap().lock().unwrap();
    assert_eq!(journal.strategies().unwrap()[0].origin, Origin::Manual);
}

// Where a leg's price is not known

#[test]
fn m10_03_a_multi_leg_fill_without_leg_prices_leaves_the_cost_unknown_not_guessed() {
    let db = temp_db();
    let desk = Desk::new();
    let shell = shell_on(desk.clone(), &db.path);
    let order = send(&shell, &opening(LIVE_F4_LEGS));
    // Only the net price: 1.14 could be 1.62 and 1.46, or 0.12 and 0.46.
    apply_update(&shell, &fill(&order, "exec-1", "1.14", &[]));

    let view = positions(&shell).unwrap();
    let held = only(&view);
    assert_eq!(held.problem.as_deref(), Some(NO_FILL_PRICE));
    assert_eq!(
        (&held.cost, &held.realised, &held.unrealised),
        (&None, &None, &None)
    );
    // What is held is still shown, with its marks.
    assert_eq!(legs_of(held), [(DEC_25, -2), (JAN_30, 3)]);
    assert!(
        held.legs
            .iter()
            .all(|l| l.entry.is_none() && l.mark.is_some())
    );
}

#[test]
fn m10_03_a_fill_found_by_rereading_the_order_takes_the_legs_average_prices() {
    let db = temp_db();
    let desk = Desk::new();
    let shell = shell_on(desk.clone(), &db.path);
    // Two units of F4; the stream delivers the first and misses the second.
    let request = opening(&[(DEC_25, -4), (JAN_30, 6)]);
    let order = send(&shell, &request);
    let mut first = fill(
        &order,
        "exec-1",
        "1.14",
        &[(DEC_25, "1.62"), (JAN_30, "1.46")],
    );
    let TradeEvent::Fill { execution } = first.event else {
        unreachable!()
    };
    first.event = TradeEvent::PartialFill { execution };
    apply_update(&shell, &first);
    // The broker reports both filled, the legs at 1.60 and 1.45 on average.
    desk.reports.lock().unwrap().insert(
        order.1.clone(),
        OrderReport {
            broker_id: order.0.clone(),
            client_order_id: order.1.clone(),
            state: OrderState::Filled,
            filled: dec("2"),
            average_price: Some(dec("1.15")),
            filled_at: None,
            leg_prices: vec![
                LegPrice {
                    symbol: DEC_25.into(),
                    price: dec("1.60"),
                },
                LegPrice {
                    symbol: JAN_30.into(),
                    price: dec("1.45"),
                },
            ],
        },
    );
    assert_eq!(block(reread_orders(&shell)).unwrap(), 1);

    let view = positions(&shell).unwrap();
    let held = only(&view);
    assert_eq!(legs_of(held), [(DEC_25, -4), (JAN_30, 6)]);
    // The second unit's legs are what makes the averages the broker's:
    // 1.58 and 1.44.
    let journal = shell.journal().unwrap().lock().unwrap();
    let prices: Vec<_> = journal.strategies().unwrap()[0]
        .lots
        .iter()
        .map(|lot| lot.price.unwrap())
        .collect();
    assert_eq!(prices, [dec("1.62"), dec("1.46"), dec("1.58"), dec("1.44")]);
    // 6 × 1.45 − 4 × 1.60, times 100.
    assert_eq!(money(&held.cost), dec("230"));
    assert_eq!(
        held.legs
            .iter()
            .map(|l| l.entry.as_deref())
            .collect::<Vec<_>>(),
        [Some("1.6"), Some("1.45")]
    );
}

#[test]
fn m10_03_a_version_5_journal_gains_prices_for_its_single_leg_fills_only() {
    // A file as the last schema left it: lots without prices.
    let db = temp_db();
    let desk = Desk::new();
    {
        let shell = shell_on(desk.clone(), &db.path);
        let single = send(&shell, &opening(&[(DEC_25, 1)]));
        apply_update(&shell, &fill(&single, "exec-1", "1.62", &[]));
        let multi = send(&shell, &opening(LIVE_F4_LEGS));
        let filled = fill(
            &multi,
            "exec-2",
            "1.14",
            &[(DEC_25, "1.62"), (JAN_30, "1.46")],
        );
        apply_update(&shell, &filled);
    }
    // Schema 7 (M10-04) rebuilt the lots table and added the activity
    // tables, so going back to 5 takes those away as well as the prices.
    let conn = Connection::open(&db.path).unwrap();
    conn.execute_batch(
        "CREATE TEMP TABLE kept AS SELECT id, execution_id, leg, instrument, quantity,
            strategy_id FROM journal_lots;
         DROP TABLE journal_lots;
         DROP TABLE journal_activities;
         DROP TABLE journal_activity_polls;
         CREATE TABLE journal_lots (
            id INTEGER PRIMARY KEY,
            execution_id TEXT NOT NULL REFERENCES journal_executions (execution_id),
            leg INTEGER NOT NULL,
            instrument TEXT NOT NULL,
            quantity INTEGER NOT NULL CHECK (quantity <> 0),
            strategy_id INTEGER REFERENCES journal_strategies (id),
            UNIQUE (execution_id, leg)
         );
         INSERT INTO journal_lots SELECT * FROM kept;
         DROP TABLE kept;
         CREATE INDEX journal_lots_by_strategy ON journal_lots (strategy_id);
         ALTER TABLE journal_parked DROP COLUMN leg_prices;
         ALTER TABLE journal_strategies DROP COLUMN profit_target;
         ALTER TABLE journal_strategies DROP COLUMN loss_limit;
         PRAGMA user_version = 5;",
    )
    .unwrap();
    drop(conn);

    let journal = Journal::open(&db.path).unwrap();
    let version: i64 = Connection::open(&db.path)
        .unwrap()
        .pragma_query_value(None, "user_version", |r| r.get(0))
        .unwrap();
    assert_eq!(version, SCHEMA_VERSION);
    // The single-leg order's net price was its leg's.
    let ungrouped = journal.ungrouped().unwrap();
    assert_eq!(ungrouped.len(), 1);
    assert_eq!(
        (ungrouped[0].quantity, ungrouped[0].price),
        (1, Some(dec("1.62")))
    );
    // The spread's net price cannot be split: its legs stay unknown.
    let strategies = journal.strategies().unwrap();
    assert!(strategies[0].lots.iter().all(|lot| lot.price.is_none()));
    drop(journal);
    let shell = shell_on(desk, &db.path);
    let view = positions(&shell).unwrap();
    assert_eq!(only(&view).problem.as_deref(), Some(NO_FILL_PRICE));
}
