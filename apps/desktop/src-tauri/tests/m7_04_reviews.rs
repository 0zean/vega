//! Plan unit M7-04, the shell's side: one review, one order. Check numbers
//! refer to docs/PLAN.md. Check 1 is the ticket's reducer, in
//! `apps/desktop/ui/tests/ticket.test.tsx` with the ticket's side of the
//! rest; the gateway's side of checks 2 and 4 is
//! `crates/vega-alpaca/tests/m7_04_gateway.rs`.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use vega_app::chain::ChainListing;
use vega_app::ports::{
    AccountSource, Balances, LiveChainSource, OrderGateway, OrderReport, PortError, PositionLeg,
};
use vega_desktop::codegen::{
    FixedBroker, StoppedClock, f3_broker, f3_shell_on, f4_ticket_request, live_request,
};
use vega_desktop::commands::Shell;
use vega_desktop::dto::{IpcError, TicketRequest};
use vega_desktop::journal::{Journal, JournalState};
use vega_desktop::trading::{
    cancel_order, order_status, resolve_order, review_order, submit_order, ticket,
};
use vega_domain::{Decimal, Environment, OrderState, ReviewedOrder, SubmittedOrder, Symbol};

fn block<T>(future: impl Future<Output = T>) -> T {
    tauri::async_runtime::block_on(future)
}

/// What the broker does with a submission.
#[derive(Clone, Copy, PartialEq)]
enum Line {
    /// Takes the order and answers.
    Clear,
    /// Takes the order; the answer never arrives.
    AnswerLost,
    /// Never receives the order, and nothing says so.
    Dead,
}

#[derive(Default)]
struct Book {
    /// Orders the broker holds, by client order id.
    held: Vec<OrderReport>,
    submissions: u32,
    cancelled: Vec<String>,
    unreachable: bool,
}

/// F3's broker for the account and the chain; orders go down a line that
/// can fail, and are checked as Alpaca's own gateway checks them.
#[derive(Clone)]
struct Desk {
    fixed: FixedBroker,
    line: Arc<Mutex<Line>>,
    book: Arc<Mutex<Book>>,
}

impl Desk {
    fn new(line: Line) -> Self {
        Self {
            fixed: f3_broker(Vec::new()),
            line: Arc::new(Mutex::new(line)),
            book: Arc::default(),
        }
    }

    fn book(&self) -> std::sync::MutexGuard<'_, Book> {
        self.book.lock().unwrap()
    }

    fn set(&self, line: Line) {
        *self.line.lock().unwrap() = line;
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

    fn check(&self, order: &ReviewedOrder) -> Result<(), PortError> {
        vega_alpaca::orders::order_request(order)
            .map(|_| ())
            .map_err(|e| PortError::new(format!("Alpaca cannot take this order: {e}")))
    }

    async fn report(&self, client_order_id: &str) -> Result<Option<OrderReport>, PortError> {
        let book = self.book();
        if book.unreachable {
            return Err(PortError::new("operation timed out"));
        }
        Ok(book
            .held
            .iter()
            .find(|o| o.client_order_id == client_order_id)
            .cloned())
    }

    async fn submit(&self, order: &ReviewedOrder) -> Result<SubmittedOrder, PortError> {
        let line = *self.line.lock().unwrap();
        let mut book = self.book();
        book.submissions += 1;
        if line == Line::Dead {
            return Err(PortError::unanswered("no clear answer after 5 attempts"));
        }
        let client_order_id = self.client_order_id(order);
        let broker_id = format!("order-{}", book.held.len() + 1);
        book.held.push(OrderReport {
            broker_id: broker_id.clone(),
            client_order_id: client_order_id.clone(),
            state: OrderState::Working,
            filled: Decimal::ZERO,
            average_price: None,
            filled_at: None,
            leg_prices: Vec::new(),
        });
        if line == Line::AnswerLost {
            return Err(PortError::unanswered("no clear answer after 5 attempts"));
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

struct TempDb {
    _dir: tempfile::TempDir,
    path: PathBuf,
}

/// A paper shell on `desk` with F3 loaded and a journal on a temporary file.
fn shell_on(desk: &Desk) -> (Shell<StoppedClock, Desk>, TempDb) {
    let dir = tempfile::tempdir().unwrap();
    let db = TempDb {
        path: dir.path().join("vega.sqlite"),
        _dir: dir,
    };
    let shell = f3_shell_on(Environment::Paper, desk.clone());
    shell
        .attach_journal(Journal::open(&db.path).unwrap())
        .expect("the shell has no journal yet");
    (shell, db)
}

fn refusal(result: Result<impl std::fmt::Debug, IpcError>) -> (String, String) {
    match result {
        Err(IpcError::Refused { code, message }) => (code, message),
        other => panic!("expected a refusal, got {other:?}"),
    }
}

/// Reviews and submits F4 down a line that gives no answer. Returns the
/// review id and the client order id.
fn send_unanswered(shell: &Shell<StoppedClock, Desk>) -> (String, String) {
    let reviewed = review_order(shell, &f4_ticket_request(None)).unwrap();
    let client_order_id = format!("vega-{}", reviewed.review_id);
    let (code, message) = refusal(block(submit_order(shell, &reviewed.review_id)));
    assert_eq!(code, "unanswered");
    assert!(message.contains(&client_order_id), "{message}");
    (reviewed.review_id, client_order_id)
}

fn opening(legs: &[(&str, i32)], limit: Option<&str>) -> TicketRequest {
    TicketRequest {
        source: live_request(legs).source,
        limit: limit.map(str::to_string),
        trades: None,
        position: None,
    }
}

// Check 2

#[test]
fn m7_04_after_an_unanswered_submit_a_second_review_is_refused_naming_the_order() {
    let desk = Desk::new(Line::AnswerLost);
    let (shell, _db) = shell_on(&desk);
    let (review_id, client_order_id) = send_unanswered(&shell);

    let (code, message) = refusal(review_order(&shell, &f4_ticket_request(None)));
    assert_eq!(code, "unresolved_order");
    assert!(message.contains(&client_order_id), "{message}");
    // At another limit it is the same strategy, and refused the same.
    let (code, _) = refusal(review_order(&shell, &f4_ticket_request(Some("1.20"))));
    assert_eq!(code, "unresolved_order");
    // The ticket can still be priced; it is review that waits.
    assert!(ticket(&shell, &f4_ticket_request(None)).is_ok());

    // The spent review cannot be sent again either: one submission went.
    let again = block(submit_order(&shell, &review_id));
    assert!(matches!(again, Err(IpcError::Invalid { .. })), "{again:?}");
    assert_eq!(desk.book().submissions, 1);
    // The journal has the order, recorded before it was sent.
    let journal = shell.journal().unwrap().lock().unwrap();
    let held = journal.order(&client_order_id).unwrap().unwrap();
    assert_eq!(held.state, JournalState::Pending);
}

#[test]
fn m7_04_an_unresolved_order_holds_only_its_own_strategy() {
    let desk = Desk::new(Line::AnswerLost);
    let (shell, _db) = shell_on(&desk);
    send_unanswered(&shell);
    // Another strategy on the same underlying is reviewed as usual.
    let other = opening(&[("UVXY270115C00030000", 1)], None);
    assert!(review_order(&shell, &other).is_ok());
}

#[test]
fn m7_04_a_definite_refusal_keeps_the_review_and_holds_nothing() {
    // A broker that answers "no" has answered: nothing is unresolved.
    #[derive(Clone)]
    struct Refusing(Desk);
    impl AccountSource for Refusing {
        async fn balances(&self) -> Result<Balances, PortError> {
            self.0.balances().await
        }
        async fn positions(&self) -> Result<Vec<PositionLeg>, PortError> {
            self.0.positions().await
        }
    }
    impl LiveChainSource for Refusing {
        async fn listing(&self, underlying: &Symbol) -> Result<ChainListing, PortError> {
            self.0.listing(underlying).await
        }
    }
    impl OrderGateway for Refusing {
        fn client_order_id(&self, order: &ReviewedOrder) -> String {
            self.0.client_order_id(order)
        }
        async fn report(&self, id: &str) -> Result<Option<OrderReport>, PortError> {
            self.0.report(id).await
        }
        async fn submit(&self, _: &ReviewedOrder) -> Result<SubmittedOrder, PortError> {
            Err(PortError::new(
                "Alpaca rejected the order: insufficient buying power",
            ))
        }
        async fn cancel(&self, id: &str) -> Result<(), PortError> {
            self.0.cancel(id).await
        }
    }
    let shell = f3_shell_on(Environment::Paper, Refusing(Desk::new(Line::Clear)));
    let reviewed = review_order(&shell, &f4_ticket_request(None)).unwrap();
    let refused = block(submit_order(&shell, &reviewed.review_id));
    assert!(matches!(refused, Err(IpcError::Data { message }) if message.contains("buying power")));
    assert!(review_order(&shell, &f4_ticket_request(None)).is_ok());
    assert!(block(resolve_order(&shell, &reviewed.review_id)).is_err());
}

// Check 3

#[test]
fn m7_04_resolving_finds_the_order_which_is_tracked_journalled_and_cancellable() {
    let desk = Desk::new(Line::AnswerLost);
    let (shell, _db) = shell_on(&desk);
    let (review_id, client_order_id) = send_unanswered(&shell);

    let found = block(resolve_order(&shell, &review_id)).unwrap();
    assert_eq!(found.client_order_id, client_order_id);
    assert_eq!(found.broker_id.as_deref(), Some("order-1"));
    assert_eq!(found.journal_problem, None);

    // Tracked.
    let status = order_status(&shell, "order-1").unwrap();
    assert_eq!(
        (status.state.as_str(), status.filled.as_str()),
        ("working", "0")
    );
    // Journalled, with the broker's id, as an order that went.
    {
        let journal = shell.journal().unwrap().lock().unwrap();
        let held = journal.order(&client_order_id).unwrap().unwrap();
        assert_eq!(held.broker_id.as_deref(), Some("order-1"));
        assert_eq!(held.state, JournalState::Working);
    }
    // Cancellable.
    block(cancel_order(&shell, "order-1")).unwrap();
    assert_eq!(desk.book().cancelled, ["order-1"]);

    // The hold is gone: it cannot be resolved twice, and review is open.
    assert!(block(resolve_order(&shell, &review_id)).is_err());
    assert!(review_order(&shell, &f4_ticket_request(None)).is_ok());
    assert_eq!(desk.book().submissions, 1);
}

#[test]
fn m7_04_resolving_takes_a_fill_the_order_had_meanwhile() {
    let desk = Desk::new(Line::AnswerLost);
    let (shell, _db) = shell_on(&desk);
    let (review_id, client_order_id) = send_unanswered(&shell);
    {
        let mut book = desk.book();
        book.held[0].state = OrderState::Filled;
        book.held[0].filled = Decimal::ONE;
        book.held[0].average_price = Some(Decimal::new(114, 2));
    }
    block(resolve_order(&shell, &review_id)).unwrap();
    let status = order_status(&shell, "order-1").unwrap();
    assert_eq!(
        (status.state.as_str(), status.filled.as_str()),
        ("filled", "1")
    );
    let journal = shell.journal().unwrap().lock().unwrap();
    let held = journal.order(&client_order_id).unwrap().unwrap();
    assert_eq!(held.state, JournalState::Filled);
    assert_eq!(held.filled(), Decimal::ONE);
}

#[test]
fn m7_04_resolving_finds_nothing_so_the_hold_is_cleared_and_review_is_allowed() {
    let desk = Desk::new(Line::Dead);
    let (shell, _db) = shell_on(&desk);
    let (review_id, client_order_id) = send_unanswered(&shell);
    assert_eq!(
        refusal(review_order(&shell, &f4_ticket_request(None))).0,
        "unresolved_order"
    );

    let found = block(resolve_order(&shell, &review_id)).unwrap();
    assert_eq!(found.broker_id, None);
    assert_eq!(found.client_order_id, client_order_id);
    // Nothing was sent, and the journal says so.
    {
        let journal = shell.journal().unwrap().lock().unwrap();
        let held = journal.order(&client_order_id).unwrap().unwrap();
        assert_eq!(held.state, JournalState::Unsent);
        assert!(journal.open_orders().unwrap().is_empty());
    }
    // Review is allowed again, as a new order under a new id.
    desk.set(Line::Clear);
    let reviewed = review_order(&shell, &f4_ticket_request(None)).unwrap();
    assert_ne!(reviewed.review_id, review_id);
    let sent = block(submit_order(&shell, &reviewed.review_id)).unwrap();
    assert_eq!(sent.broker_id, "order-1");
    assert_eq!(desk.book().held.len(), 1);
}

#[test]
fn m7_04_a_broker_that_cannot_be_asked_leaves_the_hold_in_place() {
    let desk = Desk::new(Line::AnswerLost);
    let (shell, _db) = shell_on(&desk);
    let (review_id, _) = send_unanswered(&shell);
    desk.book().unreachable = true;
    let failed = block(resolve_order(&shell, &review_id));
    assert!(matches!(failed, Err(IpcError::Data { message }) if message.contains("timed out")));
    assert_eq!(
        refusal(review_order(&shell, &f4_ticket_request(None))).0,
        "unresolved_order"
    );
    desk.book().unreachable = false;
    assert!(block(resolve_order(&shell, &review_id)).is_ok());
}

// Check 4

#[test]
fn m7_04_an_order_the_broker_cannot_express_is_refused_at_review_with_no_id() {
    let desk = Desk::new(Line::Clear);
    let (shell, _db) = shell_on(&desk);
    // One long call, bought for a credit: the wrong way round.
    let wrong_way = opening(&[("UVXY270115C00030000", 1)], Some("-0.10"));
    let priced = ticket(&shell, &wrong_way).unwrap();
    assert_eq!(priced.limit, "-0.10");
    let refused = review_order(&shell, &wrong_way);
    let Err(IpcError::Invalid { message }) = refused else {
        panic!("expected review to refuse, got {refused:?}");
    };
    assert!(
        message.contains("Alpaca cannot take this order"),
        "{message}"
    );
    assert!(message.contains("single buy"), "{message}");
    // No review id came back, so there is nothing to submit; the same
    // order the right way round reviews and goes.
    assert_eq!(desk.book().submissions, 0);
    let right_way = opening(&[("UVXY270115C00030000", 1)], None);
    let reviewed = review_order(&shell, &right_way).unwrap();
    assert!(block(submit_order(&shell, &reviewed.review_id)).is_ok());
    assert_eq!(desk.book().submissions, 1);
}

// Check 5

#[test]
fn m7_04_a_structure_of_five_legs_shows_its_sequenced_plan() {
    let desk = Desk::new(Line::Clear);
    let (shell, _db) = shell_on(&desk);
    // An iron condor in December and a long January call.
    let five = opening(
        &[
            ("UVXY261218C00025000", -1),
            ("UVXY261218C00026000", 1),
            ("UVXY261218P00025000", -1),
            ("UVXY261218P00024000", 1),
            ("UVXY270115C00030000", 1),
        ],
        None,
    );
    let view = ticket(&shell, &five).unwrap();
    let problem = view.problem.clone().unwrap();
    assert!(problem.contains("5 legs"), "{problem}");
    let plan = view.plan.expect("five covered legs split into orders");
    assert!(plan.warning.contains("2 orders"), "{}", plan.warning);
    let orders: Vec<Vec<(&str, &str)>> = plan
        .orders
        .iter()
        .map(|o| {
            o.legs
                .iter()
                .map(|l| (l.symbol.as_str(), l.side.as_str()))
                .collect()
        })
        .collect();
    assert_eq!(
        orders,
        [
            vec![
                ("UVXY261218C00025000", "sell"),
                ("UVXY261218C00026000", "buy"),
                ("UVXY261218P00025000", "sell"),
                ("UVXY261218P00024000", "buy"),
            ],
            vec![("UVXY270115C00030000", "buy")],
        ]
    );
    // Every leg is in exactly one order, and none holds more than four.
    assert_eq!(orders.iter().map(Vec::len).sum::<usize>(), 5);
    assert!(orders.iter().all(|o| o.len() <= 4));
    // It still cannot be reviewed as one order.
    assert!(matches!(
        review_order(&shell, &five),
        Err(IpcError::Invalid { message }) if message == problem
    ));
    // Four legs need no plan.
    assert_eq!(ticket(&shell, &f4_ticket_request(None)).unwrap().plan, None);
}
