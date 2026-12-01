//! Plan unit M7-04, the adapter's side. Check numbers refer to
//! docs/PLAN.md. Check 4: what Alpaca's order format cannot express is
//! said by the gateway's `check`, which review calls before it issues an
//! id. Check 2: a submission left without a clear answer is marked as
//! such, so the shell can hold it as unresolved rather than as a failure.

use std::str::FromStr;
use std::sync::{Arc, Mutex};

use vega_alpaca::gateway::AlpacaGateway;
use vega_alpaca::http::{HttpRequest, HttpResponse, Transport, TransportError};
use vega_alpaca::{Credentials, RestClient, RestConfig};
use vega_app::ports::OrderGateway;
use vega_domain::{
    Contract, Decimal, Deliverable, Environment, Expiry, Instrument, Intent, Leg, OrderDraft,
    Permissions, Quantity, ReviewId, ReviewedOrder, Right, RiskSummary, Side, Strategy, Strike,
    Symbol,
};

fn uvxy() -> Symbol {
    Symbol::parse("UVXY").unwrap()
}

fn call(strike: &str) -> Contract {
    Contract::standard(
        uvxy(),
        Expiry::from_ymd(2026, 12, 18).unwrap(),
        Strike::parse(strike).unwrap(),
        Right::Call,
    )
}

fn reviewed(draft: OrderDraft, limit: &str) -> ReviewedOrder {
    draft
        .with_limit(Decimal::from_str(limit).unwrap())
        .review(
            &Permissions {
                options_level: 3,
                shares_held: 100,
            },
            RiskSummary {
                max_loss: None,
                buying_power: None,
            },
            ReviewId::new(1),
        )
        .unwrap()
}

/// A broker whose every reply is scripted, counting what it is sent.
#[derive(Clone, Default)]
struct Scripted {
    replies: Arc<Mutex<Vec<Result<HttpResponse, TransportError>>>>,
    sent: Arc<Mutex<u32>>,
}

impl Transport for Scripted {
    async fn send(&self, _: HttpRequest) -> Result<HttpResponse, TransportError> {
        *self.sent.lock().unwrap() += 1;
        let mut replies = self.replies.lock().unwrap();
        if replies.is_empty() {
            Err(TransportError("operation timed out".into()))
        } else {
            replies.remove(0)
        }
    }
}

fn gateway(net: &Scripted) -> AlpacaGateway<Scripted> {
    let mut config = RestConfig::alpaca(Environment::Paper);
    config.first_backoff = std::time::Duration::ZERO;
    AlpacaGateway::new(RestClient::new(
        net.clone(),
        Credentials::new("key", "secret"),
        config,
    ))
}

// Check 4

#[test]
fn m7_04_check_refuses_a_single_leg_priced_the_wrong_way() {
    let net = Scripted::default();
    let long_call = Strategy::new([Leg::option(call("25"), Quantity::new(1).unwrap())]).unwrap();
    let order = reviewed(OrderDraft::open(&long_call), "-0.10");
    let refused = gateway(&net).check(&order).unwrap_err();
    assert!(
        refused.message.contains("single buy"),
        "{}",
        refused.message
    );
    assert!(!refused.unanswered);
    // The same order at a debit is fine, and checking sends nothing.
    assert!(
        gateway(&net)
            .check(&reviewed(OrderDraft::open(&long_call), "0.10"))
            .is_ok()
    );
    assert_eq!(*net.sent.lock().unwrap(), 0);
}

#[test]
fn m7_04_check_refuses_shares_in_a_multi_leg_order() {
    // A covered call as one order: Alpaca's multi-leg orders hold options only.
    let draft = OrderDraft::of_counts(
        uvxy(),
        [
            (Instrument::Shares(uvxy()), Side::Buy, Intent::Open, 100),
            (Instrument::Option(call("25")), Side::Sell, Intent::Open, 1),
        ],
    );
    let refused = gateway(&Scripted::default())
        .check(&reviewed(draft, "22.00"))
        .unwrap_err();
    assert!(
        refused.message.contains("leg 0 is shares"),
        "{}",
        refused.message
    );
}

#[test]
fn m7_04_check_refuses_an_adjusted_contract_whose_symbol_is_not_known() {
    let adjusted = Contract {
        deliverable: Deliverable::NonStandard,
        ..call("25")
    };
    let held = Strategy::new([Leg::option(adjusted, Quantity::new(1).unwrap())]).unwrap();
    let refused = gateway(&Scripted::default())
        .check(&reviewed(OrderDraft::close(&held), "-1.00"))
        .unwrap_err();
    assert!(
        refused.message.contains("leg 0 is an adjusted contract"),
        "{}",
        refused.message
    );
}

// Check 2

#[tokio::test]
async fn m7_04_a_submission_with_no_clear_answer_is_marked_unanswered() {
    // Every attempt and every lookup times out.
    let net = Scripted::default();
    let f4 = Strategy::new([
        Leg::option(call("25"), Quantity::new(-2).unwrap()),
        Leg::option(call("30"), Quantity::new(3).unwrap()),
    ])
    .unwrap();
    let failed = gateway(&net)
        .submit(&reviewed(OrderDraft::open(&f4), "1.14"))
        .await
        .unwrap_err();
    assert!(failed.unanswered, "{}", failed.message);
    assert!(
        failed.message.contains("no clear answer"),
        "{}",
        failed.message
    );
}

#[tokio::test]
async fn m7_04_a_rejection_is_an_answer() {
    let net = Scripted::default();
    net.replies.lock().unwrap().push(Ok(HttpResponse {
        status: 403,
        body: r#"{"code":40310000,"message":"insufficient buying power"}"#.into(),
    }));
    let f4 = Strategy::new([
        Leg::option(call("25"), Quantity::new(-2).unwrap()),
        Leg::option(call("30"), Quantity::new(3).unwrap()),
    ])
    .unwrap();
    let failed = gateway(&net)
        .submit(&reviewed(OrderDraft::open(&f4), "1.14"))
        .await
        .unwrap_err();
    assert!(!failed.unanswered);
    assert!(failed.message.contains("insufficient buying power"));
}
