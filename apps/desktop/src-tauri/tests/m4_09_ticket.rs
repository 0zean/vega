//! Plan unit M4-09, the shell's side: the ticket's prices, review before
//! submit, the live guard and the limit warning. The UI's side is in
//! `apps/desktop/ui/tests/ticket.test.tsx`.

use vega_desktop::codegen::{
    StoppedClock, f4_ticket, f4_ticket_request, fixture_broker, fixture_request,
};
use vega_desktop::commands::{self, Shell};
use vega_desktop::dto::IpcError;
use vega_desktop::trading::{
    LIVE_CONFIRMATION, enable_live_trading, order_status, review_order, submit_order, ticket,
};
use vega_domain::{Environment, Timestamp};

fn as_of() -> Timestamp {
    vega_desktop::fixtures::Fixtures::load()
        .get("uvxy")
        .unwrap()
        .chain
        .as_of()
}

fn shell(environment: Environment) -> Shell<StoppedClock, vega_desktop::codegen::FixedBroker> {
    Shell::with_account(StoppedClock(as_of()), environment, Some(fixture_broker()))
}

fn block<T>(future: impl Future<Output = T>) -> T {
    tauri::async_runtime::block_on(future)
}

// Check 1

#[test]
fn m4_09_f4_on_f3s_quotes_prices_exactly() {
    let view = f4_ticket();
    assert_eq!(
        (
            view.mid.as_str(),
            view.natural.as_str(),
            view.opposite.as_str()
        ),
        ("1.138539", "1.291024", "0.986054")
    );
    // The default limit is the mid to the cent, which passes every check.
    assert_eq!(view.limit, "1.14");
    assert_eq!(view.problem, None);
    assert_eq!(view.warning, None);
    // M4-02's estimate at 1.14. F4 spans two expiries, so its max loss
    // here is only that bound, and says so.
    assert_eq!(view.buying_power.as_deref(), Some("1114.00"));
    assert_eq!(
        view.max_loss,
        vega_desktop::dto::MaxLossView::Bound {
            amount: "1114.00".into()
        }
    );
    let legs: Vec<_> = view
        .legs
        .iter()
        .map(|l| (l.symbol.as_str(), l.side.as_str(), l.ratio))
        .collect();
    assert_eq!(
        legs,
        [
            ("UVXY261218C00025000", "sell", 2),
            ("UVXY270115C00030000", "buy", 3)
        ]
    );
}

// Check 2

#[test]
fn m4_09_submit_is_reachable_only_from_the_reviewed_state() {
    let shell = shell(Environment::Paper);
    // An id that no review issued is refused, and nothing is sent.
    let made_up = format!("{:032x}", 7u128);
    assert!(matches!(
        block(submit_order(&shell, &made_up)),
        Err(IpcError::Invalid { .. })
    ));
    assert_eq!(
        shell
            .account()
            .unwrap()
            .sent
            .load(std::sync::atomic::Ordering::SeqCst),
        0
    );

    // A ticket review refuses can never be submitted: there is no id.
    let sub_penny = f4_ticket_request(Some("1.145"));
    assert!(ticket(&shell, &sub_penny).unwrap().problem.is_some());
    assert!(review_order(&shell, &sub_penny).is_err());

    // Reviewed, it can be sent, once.
    let reviewed = review_order(&shell, &f4_ticket_request(None)).unwrap();
    let sent = block(submit_order(&shell, &reviewed.review_id)).unwrap();
    assert_eq!(sent.broker_id, "order-1");
    assert_eq!(sent.client_order_id, format!("vega-{}", reviewed.review_id));
    assert!(block(submit_order(&shell, &reviewed.review_id)).is_err());
    assert_eq!(order_status(&shell, "order-1").unwrap().state, "working");

    // Each review is a new id, so a new order.
    let again = review_order(&shell, &f4_ticket_request(None)).unwrap();
    assert_ne!(again.review_id, reviewed.review_id);
}

#[test]
fn m4_09_review_keeps_the_analysis_the_screen_showed() {
    let shell = shell(Environment::Paper);
    let shown = block(commands::analyze(
        &shell,
        &fixture_request("uvxy", "calendar_back_ratio"),
    ))
    .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let journal = vega_desktop::journal::Journal::open(&dir.path().join("vega.sqlite")).unwrap();
    shell.attach_journal(journal).unwrap();
    let reviewed = review_order(&shell, &f4_ticket_request(None)).unwrap();
    block(submit_order(&shell, &reviewed.review_id)).unwrap();
    let journal = shell.journal().unwrap().lock().unwrap();
    assert_eq!(journal.order_analysis("order-1").unwrap(), Some(shown));
}

// Check 3

#[test]
fn m4_09_live_orders_need_an_explicit_per_session_enable() {
    let shell = shell(Environment::Live);
    let account = block(commands::load_account(&shell)).unwrap();
    assert!(!account.live_trading);

    let reviewed = review_order(&shell, &f4_ticket_request(None)).unwrap();
    assert_eq!(
        reviewed.ticket.environment,
        vega_desktop::dto::EnvironmentView::Live
    );
    let refused = block(submit_order(&shell, &reviewed.review_id));
    assert!(
        matches!(refused, Err(IpcError::Invalid { message }) if message.contains("not enabled"))
    );
    assert_eq!(
        shell
            .account()
            .unwrap()
            .sent
            .load(std::sync::atomic::Ordering::SeqCst),
        0
    );

    // Not without the exact words.
    assert!(enable_live_trading(&shell, "yes").is_err());
    assert!(!block(commands::load_account(&shell)).unwrap().live_trading);
    enable_live_trading(&shell, LIVE_CONFIRMATION).unwrap();
    assert!(block(commands::load_account(&shell)).unwrap().live_trading);
    // The review refused earlier is still there to send.
    assert!(block(submit_order(&shell, &reviewed.review_id)).is_ok());

    // A new session starts with it off again, and paper has none to enable.
    assert!(
        !block(commands::load_account(&self::shell(Environment::Live)))
            .unwrap()
            .live_trading
    );
    let paper = self::shell(Environment::Paper);
    assert!(enable_live_trading(&paper, LIVE_CONFIRMATION).is_err());
    assert!(!block(commands::load_account(&paper)).unwrap().live_trading);
}

// Check 4

#[test]
fn m4_09_a_limit_beyond_the_natural_price_warns_before_review() {
    let shell = shell(Environment::Paper);
    let beyond = ticket(&shell, &f4_ticket_request(Some("1.30"))).unwrap();
    let warning = beyond.warning.expect("1.30 is above the natural 1.291024");
    assert!(warning.contains("1.291024"), "{warning}");
    // At the natural price itself, and below it, no warning.
    for limit in ["1.29", "1.14", "0.90"] {
        let view = ticket(&shell, &f4_ticket_request(Some(limit))).unwrap();
        assert_eq!(view.warning, None, "{limit}");
    }
    // A warning does not block review; it is raised before it.
    let reviewed = review_order(&shell, &f4_ticket_request(Some("1.30"))).unwrap();
    assert!(reviewed.ticket.warning.is_some());
}
