//! Plan unit M1-11: the 2:3 calendar back ratio as one multi-leg order in
//! paper, submitted by the account owner with
//! `cargo run -p vega-alpaca --example calendar_order -- --submit`. Check
//! numbers refer to docs/PLAN.md.
//!
//! The two checks on the recorded order are ignored until the probe has
//! run. The rest check the order the probe sends and how it watches and
//! cancels it, against a scripted server on Tokio's paused clock.

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::Mutex;
use std::time::Duration;

use serde_json::{Value, json};
use url::Url;
use vega_alpaca::http::{HttpRequest, HttpResponse, Method, Transport, TransportError};
use vega_alpaca::order_probe::{self, Patience, Step, Verdict};
use vega_alpaca::record::{self, REDACTED, ZERO_ID};
use vega_alpaca::{Credentials, RestClient, RestConfig};
use vega_domain::Decimal;

fn dec(text: &str) -> Decimal {
    Decimal::from_str(text).unwrap()
}

#[test]
fn m1_11_f4_order_is_one_mleg_day_limit_with_both_legs_opening() {
    let body = order_probe::order_body(&order_probe::f4_legs(), dec("2.98"), "vega-m1-11-1");
    assert_eq!(
        body,
        json!({
            "order_class": "mleg",
            "qty": "1",
            "type": "limit",
            "limit_price": "2.98",
            "time_in_force": "day",
            "client_order_id": "vega-m1-11-1",
            "legs": [
                {
                    "symbol": "UVXY261218C00025000",
                    "ratio_qty": "2",
                    "side": "sell",
                    "position_intent": "sell_to_open",
                },
                {
                    "symbol": "UVXY270115C00030000",
                    "ratio_qty": "3",
                    "side": "buy",
                    "position_intent": "buy_to_open",
                },
            ],
        })
    );
}

#[test]
fn m1_11_limit_sits_far_on_the_passive_side_of_the_mid() {
    for (net_mid, limit) in [
        ("5.975", "2.98"),
        ("1.14", "0.57"),
        ("0.40", "-0.10"),
        ("0.50", "-0.01"),
        ("-1.00", "-1.50"),
        ("-3.00", "-4.50"),
    ] {
        let got = order_probe::far_limit(dec(net_mid));
        assert_eq!(got, dec(limit), "net mid {net_mid}");
        assert!(got <= dec(net_mid) - dec("0.49"), "net mid {net_mid}");
        assert!(!got.is_zero());
    }
}

#[test]
fn m1_11_order_ids_are_redacted_at_every_depth() {
    let reply = json!({
        "id": "61e69015-8549-4bfd-b9c3-01e75843f47d",
        "client_order_id": "vega-m1-11-1764263693000",
        "replaces": null,
        "status": "accepted",
        "asset_id": "5b9b164e-0caa-4b4c-91cc-2afbc806c39e",
        "legs": [{ "id": "a2c5e3f7-1b4d-4e6a-8c9f-0d1e2f3a4b5c",
                   "client_order_id": "c3d4", "symbol": "UVXY261218C00025000" }],
    });
    let redacted: Value =
        serde_json::from_str(&order_probe::redact_order(&reply.to_string())).unwrap();
    assert_eq!(redacted["id"], ZERO_ID);
    assert_eq!(redacted["client_order_id"], REDACTED);
    assert_eq!(redacted["replaces"], Value::Null);
    assert_eq!(redacted["legs"][0]["id"], ZERO_ID);
    assert_eq!(redacted["legs"][0]["client_order_id"], REDACTED);
    assert_eq!(redacted["status"], "accepted");
    assert_eq!(redacted["asset_id"], reply["asset_id"]);
    assert_eq!(redacted["legs"][0]["symbol"], "UVXY261218C00025000");
}

/// Answers each (method, path) with its replies in turn, repeating the
/// last, and keeps every request.
/// A scripted reply: a status and body, or `None` for no response.
type Script = VecDeque<Option<(u16, Value)>>;

#[derive(Default)]
struct Scripted {
    replies: Mutex<HashMap<(Method, String), Script>>,
    received: Mutex<Vec<HttpRequest>>,
}

impl Scripted {
    /// `None` is a call that gets no response.
    fn on(self, method: Method, path: &str, replies: Vec<Option<(u16, Value)>>) -> Self {
        self.replies
            .lock()
            .unwrap()
            .insert((method, path.to_string()), replies.into());
        self
    }

    fn calls(&self) -> Vec<(Method, String)> {
        self.received
            .lock()
            .unwrap()
            .iter()
            .map(|r| (r.method, r.url.path().to_string()))
            .collect()
    }
}

impl Transport for &Scripted {
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse, TransportError> {
        let key = (request.method, request.url.path().to_string());
        self.received.lock().unwrap().push(request);
        let mut replies = self.replies.lock().unwrap();
        let script = replies
            .get_mut(&key)
            .unwrap_or_else(|| panic!("unscripted call {key:?}"));
        let reply = if script.len() > 1 {
            script.pop_front().unwrap()
        } else {
            script.front().unwrap().clone()
        };
        match reply {
            Some((status, body)) => Ok(HttpResponse {
                status,
                body: if body.is_null() {
                    String::new()
                } else {
                    body.to_string()
                },
            }),
            None => Err(TransportError("connection reset".to_string())),
        }
    }
}

const ORDER_ID: &str = "61e69015-8549-4bfd-b9c3-01e75843f47d";
const ORDER_PATH: &str = "/v2/orders/61e69015-8549-4bfd-b9c3-01e75843f47d";

fn order(status: &str) -> Option<(u16, Value)> {
    Some((
        200,
        json!({ "id": ORDER_ID, "status": status, "order_class": "mleg" }),
    ))
}

fn client(server: &Scripted) -> RestClient<&Scripted> {
    RestClient::new(
        server,
        Credentials::new(
            "PKTEST7Q2M4V9X1Z3B5N",
            "tEsTsEcReT9f8e7d6c5b4a3F2E1D0C9B8A7f6e5d",
        ),
        RestConfig::new(
            Url::parse("http://data.mock").unwrap(),
            Url::parse("http://trading.mock").unwrap(),
        ),
    )
}

fn body() -> Value {
    order_probe::order_body(&order_probe::f4_legs(), dec("2.98"), "vega-m1-11-1")
}

fn steps(run: &order_probe::ProbeRun) -> Vec<(Step, u16)> {
    run.replies.iter().map(|r| (r.step, r.status)).collect()
}

const PATIENCE: Patience = Patience {
    every: Duration::from_secs(1),
    looks: 5,
};

#[tokio::test(start_paused = true)]
async fn m1_11_an_accepted_order_is_cancelled_and_every_reply_kept() {
    let server = Scripted::default()
        .on(Method::Post, "/v2/orders", vec![order("pending_new")])
        .on(
            Method::Get,
            ORDER_PATH,
            vec![order("pending_new"), order("accepted"), order("canceled")],
        )
        .on(Method::Delete, ORDER_PATH, vec![Some((204, Value::Null))]);
    let run = order_probe::run(&client(&server), &body(), PATIENCE)
        .await
        .unwrap();

    assert_eq!(run.verdict, Verdict::Accepted);
    assert_eq!(run.statuses, ["pending_new", "accepted", "canceled"]);
    assert_eq!(
        steps(&run),
        [
            (Step::Submit, 200),
            (Step::Look, 200),
            (Step::Look, 200),
            (Step::Cancel, 204),
            (Step::Look, 200),
        ]
    );
    let sent = server.received.lock().unwrap()[0].clone();
    assert_eq!(sent.method, Method::Post);
    assert_eq!(
        serde_json::from_str::<Value>(sent.body.as_deref().unwrap()).unwrap(),
        body()
    );
    assert_eq!(sent.header("APCA-API-KEY-ID"), Some("PKTEST7Q2M4V9X1Z3B5N"));
}

#[tokio::test(start_paused = true)]
async fn m1_11_a_refused_submission_is_rejected_and_nothing_follows() {
    let refusal = json!({ "code": 42210000, "message": "invalid leg ratio" });
    let server = Scripted::default().on(
        Method::Post,
        "/v2/orders",
        vec![Some((422, refusal.clone()))],
    );
    let run = order_probe::run(&client(&server), &body(), PATIENCE)
        .await
        .unwrap();
    assert_eq!(run.verdict, Verdict::Rejected);
    assert_eq!(steps(&run), [(Step::Submit, 422)]);
    assert_eq!(run.submit().body, refusal.to_string());
    assert_eq!(server.calls().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn m1_11_a_rejection_after_acceptance_is_rejected_and_not_cancelled() {
    let server = Scripted::default()
        .on(Method::Post, "/v2/orders", vec![order("pending_new")])
        .on(Method::Get, ORDER_PATH, vec![order("rejected")]);
    let run = order_probe::run(&client(&server), &body(), PATIENCE)
        .await
        .unwrap();
    assert_eq!(run.verdict, Verdict::Rejected);
    assert_eq!(run.statuses, ["pending_new", "rejected"]);
    assert!(!server.calls().iter().any(|(m, _)| *m == Method::Delete));
}

#[tokio::test(start_paused = true)]
async fn m1_11_a_fill_is_reported_and_not_cancelled() {
    let server = Scripted::default()
        .on(Method::Post, "/v2/orders", vec![order("new")])
        .on(Method::Get, ORDER_PATH, vec![order("filled")])
        .on(Method::Delete, ORDER_PATH, vec![Some((422, json!({})))]);
    let run = order_probe::run(&client(&server), &body(), PATIENCE)
        .await
        .unwrap();
    // `new` is decided, so the cancel goes straight out; the fill shows on
    // the next look and the order is final.
    assert_eq!(run.verdict, Verdict::Filled);
    assert_eq!(run.statuses, ["new", "filled"]);
}

#[tokio::test(start_paused = true)]
async fn m1_11_a_lost_look_still_leads_to_the_cancel() {
    let server = Scripted::default()
        .on(Method::Post, "/v2/orders", vec![order("pending_new")])
        .on(
            Method::Get,
            ORDER_PATH,
            vec![None, order("accepted"), order("canceled")],
        )
        .on(Method::Delete, ORDER_PATH, vec![Some((204, Value::Null))]);
    let run = order_probe::run(&client(&server), &body(), PATIENCE)
        .await
        .unwrap();
    assert_eq!(run.verdict, Verdict::Accepted);
    assert_eq!(run.replies[1].status, 0, "the lost look is kept");
    assert!(
        server
            .calls()
            .contains(&(Method::Delete, ORDER_PATH.to_string()))
    );
}

#[tokio::test(start_paused = true)]
async fn m1_11_an_unconfirmed_cancel_is_left_open() {
    let server = Scripted::default()
        .on(Method::Post, "/v2/orders", vec![order("accepted")])
        .on(Method::Get, ORDER_PATH, vec![order("pending_cancel")])
        .on(Method::Delete, ORDER_PATH, vec![Some((204, Value::Null))]);
    let started = tokio::time::Instant::now();
    let run = order_probe::run(&client(&server), &body(), PATIENCE)
        .await
        .unwrap();
    assert_eq!(run.verdict, Verdict::LeftOpen);
    assert_eq!(
        started.elapsed(),
        Duration::from_secs(5),
        "five looks, a second apart"
    );
}

fn recorded() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/alpaca/recorded")
}

fn read_json(name: &str) -> Value {
    let path = recorded().join(name);
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("{}: {e}; run the M1-11 probe first", path.display()));
    assert_eq!(record::scan(&text).unwrap(), vec![], "{name}");
    serde_json::from_str(&text).unwrap()
}

#[test]
#[ignore = "needs the M1-11 order, submitted by the account owner"]
fn m1_11_the_recorded_order_is_saved_redacted_and_not_left_open() {
    let request = read_json("order_request.json");
    let replies = read_json("order_replies.json");
    let summary = read_json("order_summary.json");

    let mut expected = body();
    expected["limit_price"] = summary["limit_price"].clone();
    expected["client_order_id"] = json!(REDACTED);
    assert_eq!(request, expected, "the order sent was F4's");

    let verdict = summary["verdict"].as_str().unwrap();
    assert!(
        verdict == "accepted" || verdict == "rejected",
        "verdict {verdict}: the order filled or may still be open"
    );
    let replies = replies.as_array().unwrap();
    assert_eq!(replies[0]["step"], "submit");
    assert_eq!(replies[0]["http_status"], summary["submit_http_status"]);
    for reply in replies {
        let body = &reply["body"];
        if body.get("id").is_some() {
            assert_eq!(body["id"], ZERO_ID);
        }
    }
    if verdict == "accepted" {
        assert_eq!(
            summary["statuses"].as_array().unwrap().last().unwrap(),
            "canceled"
        );
    }
}

#[test]
#[ignore = "needs the M1-11 order, submitted by the account owner"]
fn m1_11_a_rejection_adds_sequenced_entry_to_the_board_before_m4() {
    let summary = read_json("order_summary.json");
    let plan =
        std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/PLAN.md"))
            .unwrap();
    let board_entry = plan
        .lines()
        .position(|l| l.contains("M4-11 Sequenced multi-order entry") && l.starts_with("- ["));
    if summary["verdict"] == "rejected" {
        let entry = board_entry.expect("M4-11 is on the board");
        let m4_starts = plan
            .lines()
            .position(|l| l.starts_with("- [") && l.contains("M4-01 "))
            .unwrap();
        assert!(entry < m4_starts, "M4-11 comes before M4-01 on the board");
    }
}
