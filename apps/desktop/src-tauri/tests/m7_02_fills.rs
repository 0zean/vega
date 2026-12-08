//! Plan unit M7-02: no fill is lost. Check numbers refer to docs/PLAN.md.
//! The tracker's side of check 6 is
//! `crates/vega-domain/tests/m7_02_late_fills.rs`, reading an order back
//! from Alpaca is `crates/vega-alpaca/tests/m7_02_order_report.rs`, and the
//! ticket's side of check 5 is in `apps/desktop/ui/tests/ticket.test.tsx`.
//!
//! Every test runs on a temporary SQLite file, against a broker in memory
//! that can hold a submission open while the test delivers a fill, as the
//! trade stream can.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::{Arc, Mutex};

use rusqlite::Connection;
use tokio::sync::Notify;
use vega_alpaca::gateway::AlpacaGateway;
use vega_alpaca::http::{HttpRequest, HttpResponse, Method, Transport, TransportError};
use vega_alpaca::{Credentials, RestClient, RestConfig};
use vega_app::chain::ChainListing;
use vega_app::ports::{
    AccountSource, Balances, LiveChainSource, OrderGateway, OrderReport, PortError, PositionLeg,
};
use vega_desktop::codegen::{FixedBroker, StoppedClock, f3_broker, f3_shell_on, f4_ticket_request};
use vega_desktop::commands::Shell;
use vega_desktop::dto::IpcError;
use vega_desktop::journal::{Journal, JournalState, Origin, REREAD_PREFIX};
use vega_desktop::store::SCHEMA_VERSION;
use vega_desktop::trading::{
    ListenWatch, apply_update, cancel_order, open_orders, order_status, reread_orders,
    review_order, submit_order,
};
use vega_domain::{
    Decimal, Environment, Execution, OrderState, OrderUpdate, ReviewedOrder, SubmittedOrder,
    Symbol, Timestamp, TradeEvent,
};
use vega_testkit::strategies::f4;

fn block<T>(future: impl Future<Output = T>) -> T {
    tauri::async_runtime::block_on(future)
}

fn dec(text: &str) -> Decimal {
    Decimal::from_str(text).unwrap()
}

// A broker that keeps the orders it is sent.

/// Where a test holds a call open: the call says it has `reached` the
/// gate, and goes on once the test lets it `pass`.
#[derive(Default)]
struct Gate {
    reached: Notify,
    pass: Notify,
}

impl Gate {
    async fn wait(&self) {
        self.reached.notify_one();
        self.pass.notified().await;
    }
}

#[derive(Default)]
struct Book {
    /// What the broker would report of each order, by client order id.
    reports: BTreeMap<String, OrderReport>,
    cancelled: Vec<String>,
    asked: Vec<String>,
    /// Holds each submission open after the broker has taken the order.
    gate: Option<Arc<Gate>>,
    unreachable: bool,
}

/// F3's broker for the account and the chain, and a book of orders.
#[derive(Clone)]
struct Desk {
    fixed: FixedBroker,
    book: Arc<Mutex<Book>>,
}

impl Desk {
    fn new() -> Self {
        Self::on(Arc::default())
    }

    /// A desk on a book another session's desk also had: the same broker.
    fn on(book: Arc<Mutex<Book>>) -> Self {
        Self {
            fixed: f3_broker(Vec::new()),
            book,
        }
    }

    fn book(&self) -> std::sync::MutexGuard<'_, Book> {
        self.book.lock().unwrap()
    }

    /// The broker now holds `filled` units of the order at `average`.
    fn fills(&self, client_order_id: &str, filled: &str, average: &str, state: OrderState) {
        let mut book = self.book();
        let report = book.reports.get_mut(client_order_id).unwrap();
        report.filled = dec(filled);
        report.average_price = Some(dec(average));
        report.state = state;
    }
}

impl AccountSource for Desk {
    async fn balances(&self) -> Result<Balances, PortError> {
        self.fixed.balances().await
    }

    async fn positions(&self) -> Result<Vec<PositionLeg>, PortError> {
        self.fixed.positions().await
    }
}

impl LiveChainSource for Desk {
    async fn listing(&self, underlying: &Symbol) -> Result<ChainListing, PortError> {
        self.fixed.listing(underlying).await
    }
}

impl OrderGateway for Desk {
    fn client_order_id(&self, order: &ReviewedOrder) -> String {
        vega_alpaca::orders::client_order_id(order.id())
    }

    async fn report(&self, client_order_id: &str) -> Result<Option<OrderReport>, PortError> {
        let mut book = self.book();
        book.asked.push(client_order_id.to_string());
        if book.unreachable {
            return Err(PortError::new("operation timed out"));
        }
        Ok(book.reports.get(client_order_id).cloned())
    }

    async fn submit(&self, order: &ReviewedOrder) -> Result<SubmittedOrder, PortError> {
        let client_order_id = self.client_order_id(order);
        let (broker_id, gate) = {
            let mut book = self.book();
            let broker_id = format!("order-{}", book.reports.len() + 1);
            book.reports.insert(
                client_order_id.clone(),
                OrderReport {
                    broker_id: broker_id.clone(),
                    client_order_id: client_order_id.clone(),
                    state: OrderState::Working,
                    filled: Decimal::ZERO,
                    average_price: None,
                    filled_at: None,
                    leg_prices: Vec::new(),
                },
            );
            (broker_id, book.gate.clone())
        };
        if let Some(gate) = gate {
            gate.wait().await;
        }
        Ok(SubmittedOrder {
            order: order.clone(),
            broker_id,
            client_order_id,
            replaces: None,
        })
    }

    async fn cancel(&self, broker_id: &str) -> Result<(), PortError> {
        self.book().cancelled.push(broker_id.to_string());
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

/// A paper shell on `broker` with F3 loaded and the journal at `path`.
fn shell_on<A: AccountSource + LiveChainSource>(broker: A, path: &Path) -> Shell<StoppedClock, A> {
    let shell = f3_shell_on(Environment::Paper, broker);
    shell
        .attach_journal(Journal::open(path).unwrap())
        .expect("the shell has no journal yet");
    shell
}

/// Reviews F4 at the default limit, 1.14: one unit of −2 Dec 25 calls and
/// +3 Jan 30 calls. Returns the review id and the id it will be sent under.
fn review_f4<A: OrderGateway>(shell: &Shell<StoppedClock, A>) -> (String, String) {
    let reviewed = review_order(shell, &f4_ticket_request(None)).unwrap();
    let client_order_id = format!("vega-{}", reviewed.review_id);
    (reviewed.review_id, client_order_id)
}

/// Sends F4 and returns the id it was sent under.
fn send_f4(shell: &Shell<StoppedClock, Desk>) -> String {
    let (review_id, client_order_id) = review_f4(shell);
    let sent = block(submit_order(shell, &review_id)).unwrap();
    assert_eq!(sent.client_order_id, client_order_id);
    assert_eq!(sent.journal_problem, None);
    client_order_id
}

fn execution(id: &str, units: &str, price: &str) -> Execution {
    Execution {
        id: id.to_string(),
        qty: dec(units),
        price: dec(price),
        at: Timestamp::from_str("2026-11-30T15:00:01Z").unwrap(),
        legs: Vec::new(),
    }
}

fn fill(broker_id: &str, client_order_id: &str, execution: Execution) -> OrderUpdate {
    OrderUpdate {
        broker_id: broker_id.to_string(),
        client_order_id: client_order_id.to_string(),
        event: TradeEvent::Fill { execution },
    }
}

fn partial(broker_id: &str, client_order_id: &str, execution: Execution) -> OrderUpdate {
    OrderUpdate {
        broker_id: broker_id.to_string(),
        client_order_id: client_order_id.to_string(),
        event: TradeEvent::PartialFill { execution },
    }
}

fn journal<K, A>(shell: &Shell<K, A>) -> std::sync::MutexGuard<'_, Journal> {
    shell.journal().unwrap().lock().unwrap()
}

/// The journal holds exactly F4, once, as one strategy made by its order.
fn assert_holds_f4_once<K, A>(shell: &Shell<K, A>) {
    let journal = journal(shell);
    let strategies = journal.strategies().unwrap();
    assert_eq!(strategies.len(), 1);
    assert_eq!(strategies[0].origin, Origin::Order);
    assert_eq!(strategies[0].position, Some(f4()));
    assert_eq!(strategies[0].lots.len(), 2);
    assert!(journal.ungrouped().unwrap().is_empty());
    assert_eq!(journal.parked().unwrap(), 0);
}

// Check 1

#[test]
fn m7_02_a_fill_delivered_before_submit_returns_is_recorded_once_with_its_strategy() {
    let db = temp_db();
    let desk = Desk::new();
    let gate = Arc::new(Gate::default());
    desk.book().gate = Some(gate.clone());
    let shell = shell_on(desk, &db.path);
    let (review_id, client_order_id) = review_f4(&shell);

    let sent = block(async {
        let (sent, ()) = tokio::join!(submit_order(&shell, &review_id), async {
            // The broker has the order; its reply has not come back.
            gate.reached.notified().await;
            let held = journal(&shell).order(&client_order_id).unwrap().unwrap();
            assert_eq!(held.state, JournalState::Pending);
            assert_eq!(held.broker_id, None);
            // The trade stream is quicker than the reply.
            let update = fill(
                "order-1",
                &client_order_id,
                execution("exec-1", "1", "1.14"),
            );
            apply_update(&shell, &update);
            assert_holds_f4_once(&shell);
            gate.pass.notify_one();
        });
        sent.unwrap()
    });

    assert_eq!(sent.broker_id, "order-1");
    assert_eq!(sent.journal_problem, None);
    assert_holds_f4_once(&shell);
    let held = journal(&shell).order(&client_order_id).unwrap().unwrap();
    assert_eq!(held.broker_id.as_deref(), Some("order-1"));
    assert_eq!(held.state, JournalState::Filled);
    assert_eq!(held.filled(), dec("1"));
    // The stream replaying it, after the reply this time, adds nothing.
    apply_update(
        &shell,
        &fill(
            "order-1",
            &client_order_id,
            execution("exec-1", "1", "1.14"),
        ),
    );
    assert_holds_f4_once(&shell);
    let status = order_status(&shell, "order-1").unwrap();
    assert_eq!(
        (status.state.as_str(), status.filled.as_str()),
        ("filled", "1")
    );
}

#[test]
fn m7_02_a_fill_that_names_no_client_order_id_waits_for_the_reply() {
    // The same race, but the update carries only the broker's id, which the
    // journal cannot know until the reply: the fill is parked, not dropped.
    let db = temp_db();
    let desk = Desk::new();
    let gate = Arc::new(Gate::default());
    desk.book().gate = Some(gate.clone());
    let shell = shell_on(desk, &db.path);
    let (review_id, client_order_id) = review_f4(&shell);

    block(async {
        let (sent, ()) = tokio::join!(submit_order(&shell, &review_id), async {
            gate.reached.notified().await;
            let update = fill("order-1", "", execution("exec-1", "1", "1.14"));
            apply_update(&shell, &update);
            apply_update(&shell, &update);
            let journal = journal(&shell);
            assert_eq!(journal.parked().unwrap(), 1);
            assert!(journal.strategies().unwrap()[0].lots.is_empty());
            drop(journal);
            gate.pass.notify_one();
        });
        sent.unwrap();
    });

    assert_holds_f4_once(&shell);
    let held = journal(&shell).order(&client_order_id).unwrap().unwrap();
    assert_eq!(held.state, JournalState::Filled);
    assert_eq!(held.executions.len(), 1);
    assert_eq!(held.executions[0].id, "exec-1");
}

#[test]
fn m7_02_a_fill_of_an_order_vega_never_sent_stays_parked() {
    let db = temp_db();
    let shell = shell_on(Desk::new(), &db.path);
    apply_update(
        &shell,
        &fill("someone-elses", "web-1", execution("exec-9", "1", "2.00")),
    );
    let client_order_id = send_f4(&shell);
    let journal = journal(&shell);
    assert_eq!(journal.parked().unwrap(), 1);
    let held = journal.order(&client_order_id).unwrap().unwrap();
    assert!(held.executions.is_empty());
    assert_eq!(shell.trading().journal_problem(), None);
}

// Check 2

/// Alpaca's order endpoints, in memory: it takes an order and loses the
/// reply, so the gateway must look the order up (M4-04 check 4), and it
/// holds that lookup open at a gate.
#[derive(Clone)]
struct LostReply {
    orders: Arc<Mutex<Vec<serde_json::Value>>>,
    posts: Arc<Mutex<u32>>,
    gate: Arc<Gate>,
}

impl Transport for LostReply {
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse, TransportError> {
        match (request.method, request.url.path()) {
            (Method::Post, "/v2/orders") => {
                *self.posts.lock().unwrap() += 1;
                let body: serde_json::Value =
                    serde_json::from_str(request.body.as_deref().unwrap()).unwrap();
                self.orders.lock().unwrap().push(serde_json::json!({
                    "id": "order-1",
                    "client_order_id": body["client_order_id"],
                    "status": "accepted",
                }));
                Err(TransportError("operation timed out".into()))
            }
            (Method::Get, "/v2/orders:by_client_order_id") => {
                self.gate.wait().await;
                let order = self.orders.lock().unwrap()[0].to_string();
                Ok(HttpResponse {
                    status: 200,
                    body: order,
                })
            }
            other => panic!("unexpected call {other:?}"),
        }
    }
}

/// F3's broker for the account and the chain, and Alpaca's own gateway for
/// orders.
struct Wired {
    fixed: FixedBroker,
    gateway: AlpacaGateway<LostReply>,
}

impl AccountSource for Wired {
    async fn balances(&self) -> Result<Balances, PortError> {
        self.fixed.balances().await
    }

    async fn positions(&self) -> Result<Vec<PositionLeg>, PortError> {
        self.fixed.positions().await
    }
}

impl LiveChainSource for Wired {
    async fn listing(&self, underlying: &Symbol) -> Result<ChainListing, PortError> {
        self.fixed.listing(underlying).await
    }
}

impl OrderGateway for Wired {
    fn client_order_id(&self, order: &ReviewedOrder) -> String {
        self.gateway.client_order_id(order)
    }

    async fn report(&self, client_order_id: &str) -> Result<Option<OrderReport>, PortError> {
        OrderGateway::report(&self.gateway, client_order_id).await
    }

    async fn submit(&self, order: &ReviewedOrder) -> Result<SubmittedOrder, PortError> {
        self.gateway.submit(order).await
    }

    async fn cancel(&self, broker_id: &str) -> Result<(), PortError> {
        OrderGateway::cancel(&self.gateway, broker_id).await
    }
}

#[test]
fn m7_02_a_fill_during_the_timeout_then_lookup_wait_is_recorded_once() {
    let db = temp_db();
    let net = LostReply {
        orders: Arc::default(),
        posts: Arc::default(),
        gate: Arc::default(),
    };
    let mut config = RestConfig::alpaca(Environment::Paper);
    config.first_backoff = std::time::Duration::from_millis(1);
    let wired = Wired {
        fixed: f3_broker(Vec::new()),
        gateway: AlpacaGateway::new(RestClient::new(
            net.clone(),
            Credentials::new("key", "secret"),
            config,
        )),
    };
    let shell = shell_on(wired, &db.path);
    let (review_id, client_order_id) = review_f4(&shell);

    let sent = block(async {
        let (sent, ()) = tokio::join!(submit_order(&shell, &review_id), async {
            // The submission timed out and the gateway is asking for the
            // order by its client order id. The order fills meanwhile.
            net.gate.reached.notified().await;
            let update = fill(
                "order-1",
                &client_order_id,
                execution("exec-1", "1", "1.14"),
            );
            apply_update(&shell, &update);
            net.gate.pass.notify_one();
        });
        sent.unwrap()
    });

    // One order placed, found by the lookup, and one fill in the journal.
    assert_eq!(*net.posts.lock().unwrap(), 1);
    assert_eq!(sent.broker_id, "order-1");
    assert_eq!(sent.client_order_id, client_order_id);
    assert_holds_f4_once(&shell);
    let held = journal(&shell).order(&client_order_id).unwrap().unwrap();
    assert_eq!(held.broker_id.as_deref(), Some("order-1"));
    assert_eq!(held.executions.len(), 1);
    apply_update(
        &shell,
        &fill(
            "order-1",
            &client_order_id,
            execution("exec-1", "1", "1.14"),
        ),
    );
    assert_holds_f4_once(&shell);
}

// Check 3

#[test]
fn m7_02_an_order_filled_while_the_stream_was_down_is_complete_after_the_reread() {
    let db = temp_db();
    let desk = Desk::new();
    let shell = shell_on(desk.clone(), &db.path);
    let client_order_id = send_f4(&shell);
    assert!(journal(&shell).strategies().unwrap()[0].lots.is_empty());

    // The stream is away; the order fills; nothing tells the journal.
    desk.fills(&client_order_id, "1", "1.13", OrderState::Filled);
    // The stream listens again, which is when the orders are read again.
    let mut watch = ListenWatch::default();
    assert!(!watch.moved(0));
    assert!(watch.moved(1));
    assert!(!watch.moved(1));
    assert_eq!(block(reread_orders(&shell)).unwrap(), 1);

    assert_holds_f4_once(&shell);
    let held = journal(&shell).order(&client_order_id).unwrap().unwrap();
    assert_eq!(held.state, JournalState::Filled);
    assert_eq!(held.filled(), dec("1"));
    assert_eq!(held.executions[0].price, dec("1.13"));
    assert!(held.executions[0].id.starts_with(REREAD_PREFIX));
    let status = order_status(&shell, "order-1").unwrap();
    assert_eq!(
        (status.state.as_str(), status.filled.as_str()),
        ("filled", "1")
    );

    // Rereading twice changes nothing: not the journal, not a byte of it
    // that a strategy is made of.
    let before = journal(&shell).strategies().unwrap();
    assert_eq!(block(reread_orders(&shell)).unwrap(), 0);
    assert_eq!(block(reread_orders(&shell)).unwrap(), 0);
    assert_eq!(journal(&shell).strategies().unwrap(), before);
    // A settled order is not even asked about again.
    assert_eq!(desk.book().asked.len(), 1);
}

#[test]
fn m7_02_a_reread_records_only_the_units_the_journal_lacks_at_their_price() {
    // Three units; the stream delivers the first at 1.10, misses the second
    // and third. The broker's average of 1.12 over three puts the missing
    // two at 1.13.
    let db = temp_db();
    let desk = Desk::new();
    let shell = shell_on(desk.clone(), &db.path);
    let request = vega_desktop::dto::TicketRequest {
        source: vega_desktop::codegen::live_request(&[
            ("UVXY261218C00025000", -6),
            ("UVXY270115C00030000", 9),
        ])
        .source,
        limit: None,
        trades: None,
        position: None,
    };
    let reviewed = review_order(&shell, &request).unwrap();
    assert_eq!(reviewed.ticket.quantity, 3);
    let client_order_id = format!("vega-{}", reviewed.review_id);
    block(submit_order(&shell, &reviewed.review_id)).unwrap();
    apply_update(
        &shell,
        &partial(
            "order-1",
            &client_order_id,
            execution("exec-1", "1", "1.10"),
        ),
    );

    desk.fills(&client_order_id, "3", "1.12", OrderState::Filled);
    assert_eq!(block(reread_orders(&shell)).unwrap(), 1);
    let held = journal(&shell).order(&client_order_id).unwrap().unwrap();
    assert_eq!(held.filled(), dec("3"));
    let reread = held
        .executions
        .iter()
        .find(|e| e.id.starts_with(REREAD_PREFIX))
        .unwrap();
    assert_eq!((reread.qty, reread.price), (dec("2"), dec("1.13")));
    let position = journal(&shell).strategies().unwrap()[0]
        .position
        .clone()
        .unwrap();
    let quantities: Vec<i32> = position.legs().iter().map(|l| l.quantity.get()).collect();
    assert_eq!(quantities, [-6, 9]);
}

#[test]
fn m7_02_a_fill_the_stream_delivers_after_a_reread_counted_it_is_not_counted_twice() {
    // The reread and the stream both report the same fill, the reread
    // first: the order would hold more than its quantity, so the reread's
    // share gives way to the execution the stream names.
    let db = temp_db();
    let desk = Desk::new();
    let shell = shell_on(desk.clone(), &db.path);
    let client_order_id = send_f4(&shell);
    desk.fills(&client_order_id, "1", "1.14", OrderState::Filled);
    block(reread_orders(&shell)).unwrap();
    assert_holds_f4_once(&shell);

    apply_update(
        &shell,
        &fill(
            "order-1",
            &client_order_id,
            execution("exec-1", "1", "1.14"),
        ),
    );
    assert_holds_f4_once(&shell);
    let held = journal(&shell).order(&client_order_id).unwrap().unwrap();
    assert_eq!(held.executions.len(), 1);
    assert_eq!(held.executions[0].id, "exec-1");
}

#[test]
fn m7_02_a_stream_fill_on_an_order_with_reread_units_asks_for_another_reread() {
    // Three units. A reread finds one filled; then the stream delivers a
    // fill of one. Whether that is the same unit or a second, only the
    // broker can say, so the shell is told to ask it.
    let db = temp_db();
    let desk = Desk::new();
    let shell = shell_on(desk.clone(), &db.path);
    let request = vega_desktop::dto::TicketRequest {
        source: vega_desktop::codegen::live_request(&[
            ("UVXY261218C00025000", -6),
            ("UVXY270115C00030000", 9),
        ])
        .source,
        limit: None,
        trades: None,
        position: None,
    };
    let reviewed = review_order(&shell, &request).unwrap();
    let client_order_id = format!("vega-{}", reviewed.review_id);
    block(submit_order(&shell, &reviewed.review_id)).unwrap();

    desk.fills(&client_order_id, "1", "1.14", OrderState::PartiallyFilled);
    block(reread_orders(&shell)).unwrap();
    // The same unit, as it turns out: the broker still reports one.
    let again = apply_update(
        &shell,
        &partial(
            "order-1",
            &client_order_id,
            execution("exec-1", "1", "1.14"),
        ),
    );
    assert!(again, "the count is in doubt until the broker is asked");
    assert_eq!(
        journal(&shell)
            .order(&client_order_id)
            .unwrap()
            .unwrap()
            .filled(),
        dec("2")
    );
    block(reread_orders(&shell)).unwrap();
    let held = journal(&shell).order(&client_order_id).unwrap().unwrap();
    assert_eq!(held.filled(), dec("1"));
    assert_eq!(held.executions[0].id, "exec-1");

    // With no reread units left, a fill needs no second opinion.
    let again = apply_update(
        &shell,
        &partial(
            "order-1",
            &client_order_id,
            execution("exec-2", "1", "1.14"),
        ),
    );
    assert!(!again);
}

#[test]
fn m7_02_an_order_the_broker_cannot_be_asked_about_is_reported_until_it_can() {
    let db = temp_db();
    let desk = Desk::new();
    let shell = shell_on(desk.clone(), &db.path);
    send_f4(&shell);
    desk.book().unreachable = true;
    let failed = block(reread_orders(&shell));
    assert!(matches!(failed, Err(IpcError::Data { message }) if message.contains("timed out")));
    let problem = open_orders(&shell).unwrap().journal_problem.unwrap();
    assert!(problem.contains("a fill may be missing"), "{problem}");
    assert_eq!(
        order_status(&shell, "order-1").unwrap().journal_problem,
        Some(problem)
    );

    desk.book().unreachable = false;
    block(reread_orders(&shell)).unwrap();
    assert_eq!(open_orders(&shell).unwrap().journal_problem, None);
}

// Check 4

#[test]
fn m7_02_a_journal_reopened_with_a_working_order_now_filled_holds_the_fill_after_startup() {
    let db = temp_db();
    let book = Arc::<Mutex<Book>>::default();
    let client_order_id = {
        let shell = shell_on(Desk::on(book.clone()), &db.path);
        let id = send_f4(&shell);
        assert_eq!(
            journal(&shell).order(&id).unwrap().unwrap().state,
            JournalState::Working
        );
        id
    };
    // The app is closed; the order fills.
    let desk = Desk::on(book);
    desk.fills(&client_order_id, "1", "1.14", OrderState::Filled);

    // The app starts again: a new shell, the same journal file.
    let shell = shell_on(desk, &db.path);
    assert!(journal(&shell).strategies().unwrap()[0].lots.is_empty());
    assert_eq!(block(reread_orders(&shell)).unwrap(), 1);
    assert_holds_f4_once(&shell);
    let held = journal(&shell).order(&client_order_id).unwrap().unwrap();
    assert_eq!(held.state, JournalState::Filled);
    assert_eq!(held.filled(), dec("1"));
    assert!(open_orders(&shell).unwrap().orders.is_empty());
}

#[test]
fn m7_02_a_pending_order_the_broker_never_received_is_marked_unsent_and_can_go_again() {
    // The app stopped between recording the order and sending it.
    let db = temp_db();
    let desk = Desk::new();
    let shell = shell_on(desk.clone(), &db.path);
    let (review_id, client_order_id) = review_f4(&shell);
    {
        let order = vega_domain::OrderDraft::open(&f4())
            .with_limit(dec("1.14"))
            .review(
                &vega_desktop::trading::ASSUMED_PERMISSIONS,
                vega_domain::RiskSummary {
                    max_loss: None,
                    buying_power: None,
                },
                vega_domain::ReviewId::new(u128::from_str_radix(&review_id, 16).unwrap()),
            )
            .unwrap();
        let at = Timestamp::from_str("2026-11-30T15:00:00Z").unwrap();
        journal(&shell)
            .record_pending(&order, &client_order_id, at, None, None)
            .unwrap();
    }
    assert_eq!(open_orders(&shell).unwrap().orders[0].state, "pending");
    assert_eq!(block(reread_orders(&shell)).unwrap(), 1);
    assert_eq!(
        journal(&shell)
            .order(&client_order_id)
            .unwrap()
            .unwrap()
            .state,
        JournalState::Unsent
    );
    assert!(open_orders(&shell).unwrap().orders.is_empty());

    // Sending that review now is the same order, recorded once.
    block(submit_order(&shell, &review_id)).unwrap();
    let held = journal(&shell).order(&client_order_id).unwrap().unwrap();
    assert_eq!(held.state, JournalState::Working);
    assert_eq!(journal(&shell).strategies().unwrap().len(), 1);
}

// Check 5

#[test]
fn m7_02_a_journal_that_cannot_record_the_order_stops_it_and_says_so() {
    let db = temp_db();
    let desk = Desk::new();
    let shell = shell_on(desk.clone(), &db.path);
    let (review_id, _) = review_f4(&shell);
    // The journal's file loses a table it writes an order's legs to.
    Connection::open(&db.path)
        .unwrap()
        .execute_batch("DROP TABLE journal_order_legs")
        .unwrap();

    let refused = block(submit_order(&shell, &review_id));
    let Err(IpcError::Data { message }) = refused else {
        panic!("expected the failure, got {refused:?}");
    };
    assert!(message.contains("could not record the order"), "{message}");
    assert!(message.contains("was not sent"), "{message}");
    assert!(message.contains("journal_order_legs"), "{message}");
    // Nothing reached the broker, and nothing half-written is left behind.
    assert!(desk.book().reports.is_empty());
    assert!(journal(&shell).open_orders().unwrap().is_empty());

    // The review is kept: once the journal is whole again it can be sent.
    let legs = "CREATE TABLE journal_order_legs (
        client_order_id TEXT NOT NULL REFERENCES journal_orders (client_order_id),
        leg INTEGER NOT NULL, instrument TEXT NOT NULL, side TEXT NOT NULL,
        intent TEXT NOT NULL, ratio INTEGER NOT NULL,
        PRIMARY KEY (client_order_id, leg)) WITHOUT ROWID";
    Connection::open(&db.path)
        .unwrap()
        .execute_batch(legs)
        .unwrap();
    assert!(block(submit_order(&shell, &review_id)).is_ok());
    assert_eq!(desk.book().reports.len(), 1);
}

#[test]
fn m7_02_a_journal_write_that_fails_after_the_order_is_sent_reaches_every_order_view() {
    let db = temp_db();
    let desk = Desk::new();
    let gate = Arc::new(Gate::default());
    desk.book().gate = Some(gate.clone());
    let shell = shell_on(desk, &db.path);
    let (review_id, client_order_id) = review_f4(&shell);

    let sent = block(async {
        let (sent, ()) = tokio::join!(submit_order(&shell, &review_id), async {
            gate.reached.notified().await;
            // While the order is with the broker, the journal breaks.
            Connection::open(&db.path)
                .unwrap()
                .execute_batch("DROP TABLE journal_parked")
                .unwrap();
            gate.pass.notify_one();
        });
        sent.unwrap()
    });

    // The order went, and the view that says so says what did not.
    assert_eq!(sent.broker_id, "order-1");
    let problem = sent.journal_problem.expect("the failure is returned");
    assert!(problem.contains("order was sent"), "{problem}");
    assert!(problem.contains("journal_parked"), "{problem}");
    assert_eq!(
        order_status(&shell, "order-1").unwrap().journal_problem,
        Some(problem.clone())
    );
    assert_eq!(shell.trading().journal_problem(), Some(problem.clone()));

    // A fill the journal cannot take is not only printed either, and the
    // first problem is the one that stays.
    apply_update(
        &shell,
        &fill("unknown", "", execution("exec-1", "1", "1.14")),
    );
    assert_eq!(shell.trading().journal_problem(), Some(problem));
    // The order itself was recorded before it was sent.
    assert!(journal(&shell).order(&client_order_id).unwrap().is_some());
}

#[test]
fn m7_02_a_fill_the_journal_cannot_record_is_kept_as_a_problem() {
    let db = temp_db();
    let shell = shell_on(Desk::new(), &db.path);
    let client_order_id = send_f4(&shell);
    assert_eq!(shell.trading().journal_problem(), None);
    // Half a unit is not something an order can fill.
    apply_update(
        &shell,
        &fill(
            "order-1",
            &client_order_id,
            execution("exec-1", "0.5", "1.14"),
        ),
    );
    let problem = shell.trading().journal_problem().unwrap();
    assert!(problem.contains("order-1"), "{problem}");
    assert!(problem.contains("0.5"), "{problem}");
}

#[test]
fn m7_02_an_order_sent_with_no_journal_open_says_it_is_not_recorded() {
    let shell = f3_shell_on(Environment::Paper, Desk::new());
    let (review_id, _) = review_f4(&shell);
    let sent = block(submit_order(&shell, &review_id)).unwrap();
    assert!(sent.journal_problem.unwrap().contains("No journal is open"));
}

// Check 6

#[test]
fn m7_02_a_partial_fill_after_the_final_fill_is_in_the_journal_and_the_status() {
    // Three units: the final fill of two is reported before the partial of
    // one that preceded it.
    let db = temp_db();
    let shell = shell_on(Desk::new(), &db.path);
    let request = vega_desktop::dto::TicketRequest {
        source: vega_desktop::codegen::live_request(&[
            ("UVXY261218C00025000", -6),
            ("UVXY270115C00030000", 9),
        ])
        .source,
        limit: None,
        trades: None,
        position: None,
    };
    let reviewed = review_order(&shell, &request).unwrap();
    let client_order_id = format!("vega-{}", reviewed.review_id);
    block(submit_order(&shell, &reviewed.review_id)).unwrap();

    apply_update(
        &shell,
        &fill(
            "order-1",
            &client_order_id,
            execution("exec-b", "2", "1.14"),
        ),
    );
    assert_eq!(order_status(&shell, "order-1").unwrap().filled, "2");
    apply_update(
        &shell,
        &partial(
            "order-1",
            &client_order_id,
            execution("exec-a", "1", "1.13"),
        ),
    );

    let status = order_status(&shell, "order-1").unwrap();
    assert_eq!(
        (status.state.as_str(), status.filled.as_str()),
        ("filled", "3")
    );
    let held = journal(&shell).order(&client_order_id).unwrap().unwrap();
    assert_eq!(held.state, JournalState::Filled);
    assert_eq!(held.filled(), dec("3"));
    assert_eq!(held.executions.len(), 2);
    // Replayed, neither counts again.
    apply_update(
        &shell,
        &partial(
            "order-1",
            &client_order_id,
            execution("exec-a", "1", "1.13"),
        ),
    );
    assert_eq!(order_status(&shell, "order-1").unwrap().filled, "3");
    assert_eq!(
        journal(&shell)
            .order(&client_order_id)
            .unwrap()
            .unwrap()
            .filled(),
        dec("3")
    );
}

#[test]
fn m7_02_an_order_marked_filled_but_short_of_its_units_is_read_again() {
    // The final fill was seen and the partial before it missed while the
    // stream was away: the state says filled, the executions say two of
    // three, so the order is still one to ask the broker about.
    let db = temp_db();
    let desk = Desk::new();
    let shell = shell_on(desk.clone(), &db.path);
    let request = vega_desktop::dto::TicketRequest {
        source: vega_desktop::codegen::live_request(&[
            ("UVXY261218C00025000", -6),
            ("UVXY270115C00030000", 9),
        ])
        .source,
        limit: None,
        trades: None,
        position: None,
    };
    let reviewed = review_order(&shell, &request).unwrap();
    let client_order_id = format!("vega-{}", reviewed.review_id);
    block(submit_order(&shell, &reviewed.review_id)).unwrap();
    apply_update(
        &shell,
        &fill(
            "order-1",
            &client_order_id,
            execution("exec-b", "2", "1.14"),
        ),
    );
    assert!(journal(&shell).open_orders().unwrap().is_empty());
    assert_eq!(journal(&shell).unsettled().unwrap().len(), 1);

    desk.fills(&client_order_id, "3", "1.14", OrderState::Filled);
    assert_eq!(block(reread_orders(&shell)).unwrap(), 1);
    assert_eq!(
        journal(&shell)
            .order(&client_order_id)
            .unwrap()
            .unwrap()
            .filled(),
        dec("3")
    );
    assert!(journal(&shell).unsettled().unwrap().is_empty());
}

// Check 7

#[test]
fn m7_02_an_order_sent_in_an_earlier_session_can_be_seen_and_cancelled() {
    let db = temp_db();
    let book = Arc::<Mutex<Book>>::default();
    let client_order_id = send_f4(&shell_on(Desk::on(book.clone()), &db.path));

    // A new session. Before anything is asked of the broker, the session
    // knows nothing of the order.
    let desk = Desk::on(book);
    let shell = shell_on(desk.clone(), &db.path);
    assert!(order_status(&shell, "order-1").is_err());
    block(reread_orders(&shell)).unwrap();

    // Seen: in the list of open orders, and by its status.
    let open = open_orders(&shell).unwrap();
    assert_eq!(open.journal_problem, None);
    assert_eq!(open.orders.len(), 1);
    let order = &open.orders[0];
    assert_eq!(order.client_order_id, client_order_id);
    assert_eq!(order.broker_id.as_deref(), Some("order-1"));
    assert_eq!((order.underlying.as_str(), order.quantity), ("UVXY", 1));
    assert_eq!(
        (order.limit.as_str(), order.state.as_str()),
        ("1.14", "working")
    );
    assert_eq!(order.filled, "0");
    let legs: Vec<_> = order
        .legs
        .iter()
        .map(|l| {
            (
                l.symbol.as_str(),
                l.side.as_str(),
                l.intent.as_str(),
                l.ratio,
            )
        })
        .collect();
    assert_eq!(
        legs,
        [
            ("UVXY261218C00025000", "sell", "open", 2),
            ("UVXY270115C00030000", "buy", "open", 3),
        ]
    );
    let status = order_status(&shell, "order-1").unwrap();
    assert_eq!(
        (status.state.as_str(), status.filled.as_str()),
        ("working", "0")
    );

    // Cancelled: the request reaches the broker under the broker's id.
    block(cancel_order(&shell, "order-1")).unwrap();
    assert_eq!(desk.book().cancelled, ["order-1"]);
    // The stream says when it is done, and the order leaves the list.
    apply_update(
        &shell,
        &OrderUpdate {
            broker_id: "order-1".into(),
            client_order_id,
            event: TradeEvent::Canceled,
        },
    );
    assert_eq!(order_status(&shell, "order-1").unwrap().state, "canceled");
    assert!(open_orders(&shell).unwrap().orders.is_empty());

    // An id Vega never sent is still refused.
    let refused = block(cancel_order(&shell, "someone-elses"));
    assert!(matches!(refused, Err(IpcError::Invalid { .. })));
    assert_eq!(desk.book().cancelled, ["order-1"]);
}

#[test]
fn m7_02_an_earlier_sessions_order_is_seen_even_when_the_broker_cannot_be_reached() {
    let db = temp_db();
    let book = Arc::<Mutex<Book>>::default();
    send_f4(&shell_on(Desk::on(book.clone()), &db.path));
    let desk = Desk::on(book);
    desk.book().unreachable = true;
    let shell = shell_on(desk, &db.path);
    assert!(block(reread_orders(&shell)).is_err());
    assert_eq!(order_status(&shell, "order-1").unwrap().state, "working");
    assert_eq!(open_orders(&shell).unwrap().orders.len(), 1);
}

// The schema change underneath all of it.

/// The journal's tables as schema version 2 had them (M4-05).
const VERSION_2_JOURNAL: &str = "
    CREATE TABLE journal_strategies (
        id INTEGER PRIMARY KEY, underlying TEXT NOT NULL,
        created_at_ns INTEGER NOT NULL,
        origin TEXT NOT NULL CHECK (origin IN ('order', 'manual')));
    CREATE TABLE journal_orders (
        broker_id TEXT PRIMARY KEY, client_order_id TEXT NOT NULL UNIQUE,
        underlying TEXT NOT NULL, quantity INTEGER NOT NULL, limit_price TEXT NOT NULL,
        submitted_at_ns INTEGER NOT NULL, replaces TEXT,
        strategy_id INTEGER REFERENCES journal_strategies (id), analysis BLOB) WITHOUT ROWID;
    CREATE TABLE journal_order_legs (
        broker_id TEXT NOT NULL REFERENCES journal_orders (broker_id),
        leg INTEGER NOT NULL, instrument TEXT NOT NULL,
        side TEXT NOT NULL CHECK (side IN ('buy', 'sell')),
        intent TEXT NOT NULL CHECK (intent IN ('open', 'close')),
        ratio INTEGER NOT NULL CHECK (ratio > 0),
        PRIMARY KEY (broker_id, leg)) WITHOUT ROWID;
    CREATE TABLE journal_executions (
        execution_id TEXT PRIMARY KEY,
        broker_id TEXT NOT NULL REFERENCES journal_orders (broker_id),
        units TEXT NOT NULL, price TEXT NOT NULL, at_ns INTEGER NOT NULL) WITHOUT ROWID;
    CREATE TABLE journal_lots (
        id INTEGER PRIMARY KEY,
        execution_id TEXT NOT NULL REFERENCES journal_executions (execution_id),
        leg INTEGER NOT NULL, instrument TEXT NOT NULL,
        quantity INTEGER NOT NULL CHECK (quantity <> 0),
        strategy_id INTEGER REFERENCES journal_strategies (id),
        UNIQUE (execution_id, leg));
    CREATE INDEX journal_lots_by_strategy ON journal_lots (strategy_id);
    -- Later migrations touch the archive's tables too; this stands in for them.
    CREATE TABLE snapshots (id INTEGER PRIMARY KEY);
    PRAGMA user_version = 2;";

#[test]
fn m7_02_a_version_2_journal_keeps_its_orders_fills_and_strategies() {
    // What the journal holds for F4 filled, written by the current build,
    // is moved into version 2's tables as that build would have left it;
    // opening the file again must give the same strategies back.
    let current = temp_db();
    let shell = shell_on(Desk::new(), &current.path);
    let client_order_id = send_f4(&shell);
    apply_update(
        &shell,
        &fill(
            "order-1",
            &client_order_id,
            execution("exec-1", "1", "1.14"),
        ),
    );
    let expected = journal(&shell).strategies().unwrap();
    assert_eq!(expected[0].position, Some(f4()));
    drop(shell);

    let old = temp_db();
    let conn = Connection::open(&old.path).unwrap();
    conn.execute_batch(VERSION_2_JOURNAL).unwrap();
    conn.execute(
        "ATTACH DATABASE ?1 AS now",
        [current.path.to_str().unwrap()],
    )
    .unwrap();
    conn.execute_batch(
        "INSERT INTO journal_strategies SELECT id, underlying, created_at_ns, origin
            FROM now.journal_strategies;
         INSERT INTO journal_orders SELECT broker_id, client_order_id, underlying, quantity,
            limit_price, submitted_at_ns, replaces, strategy_id, analysis FROM now.journal_orders;
         INSERT INTO journal_order_legs SELECT o.broker_id, l.leg, l.instrument, l.side,
            l.intent, l.ratio FROM now.journal_order_legs l
            JOIN now.journal_orders o USING (client_order_id);
         INSERT INTO journal_executions SELECT e.execution_id, o.broker_id,
            CAST(e.units AS TEXT), e.price, e.at_ns FROM now.journal_executions e
            JOIN now.journal_orders o USING (client_order_id);
         INSERT INTO journal_lots SELECT id, execution_id, leg, instrument, quantity,
            strategy_id FROM now.journal_lots;
         DETACH DATABASE now;",
    )
    .unwrap();
    drop(conn);

    let migrated = Journal::open(&old.path).unwrap();
    let version: i64 = Connection::open(&old.path)
        .unwrap()
        .pragma_query_value(None, "user_version", |r| r.get(0))
        .unwrap();
    assert_eq!(version, SCHEMA_VERSION);
    assert_eq!(migrated.strategies().unwrap(), expected);
    let held = migrated.order(&client_order_id).unwrap().unwrap();
    assert_eq!(held.broker_id.as_deref(), Some("order-1"));
    assert_eq!(held.filled(), dec("1"));
    assert_eq!(held.executions[0].id, "exec-1");
    // Its state was not kept before: it is taken as working, so the first
    // reread asks the broker and settles it.
    assert_eq!(held.state, JournalState::Working);
    assert_eq!(migrated.unsettled().unwrap().len(), 1);
}
