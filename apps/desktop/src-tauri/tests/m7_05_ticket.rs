//! Plan unit M7-05, the ticket's side: check 5, and checks 1 and 3 as the
//! ticket states them. Check numbers refer to docs/PLAN.md; the estimate
//! itself is `crates/vega-analytics/tests/m7_05_buying_power_by_expiry.rs`.

use std::str::FromStr;

use vega_desktop::codegen::{f3_shell, f4_ticket_request, live_request};
use vega_desktop::dto::{MaxLossView, TicketRequest, TicketView};
use vega_desktop::trading::{review_order, ticket};
use vega_domain::{Decimal, Environment};

fn priced(legs: &[(&str, i32)]) -> TicketView {
    let shell = f3_shell(Environment::Paper, Vec::new());
    ticket(&shell, &request(legs)).unwrap()
}

fn request(legs: &[(&str, i32)]) -> TicketRequest {
    TicketRequest {
        source: live_request(legs).source,
        limit: None,
        trades: None,
        position: None,
    }
}

/// `at_risk` dollars plus the ticket's net limit over one unit.
fn with_cash(view: &TicketView, at_risk: i64) -> String {
    let limit = Decimal::from_str(&view.limit).unwrap();
    (Decimal::from(at_risk) + limit * Decimal::ONE_HUNDRED)
        .round_dp(2)
        .to_string()
}

// Check 5

#[test]
fn m7_05_a_multi_expiry_ticket_labels_its_figure_a_bound() {
    // A December call spread and a January put spread, each 5 wide: $500
    // at risk in each expiry, summed.
    let view = priced(&[
        ("UVXY261218C00025000", -1),
        ("UVXY261218C00030000", 1),
        ("UVXY270115P00020000", -1),
        ("UVXY270115P00015000", 1),
    ]);
    assert_eq!(view.problem, None);
    let expected = with_cash(&view, 1000);
    assert_eq!(view.buying_power.as_deref(), Some(expected.as_str()));
    assert_eq!(view.max_loss, MaxLossView::Bound { amount: expected });

    // F4, the other multi-expiry ticket, is a bound as before.
    let shell = f3_shell(Environment::Paper, Vec::new());
    let f4 = ticket(&shell, &f4_ticket_request(None)).unwrap();
    assert_eq!(
        f4.max_loss,
        MaxLossView::Bound {
            amount: "1114.00".into()
        }
    );
}

#[test]
fn m7_05_the_same_spreads_in_one_expiry_are_exact_and_cost_one_wing() {
    let view = priced(&[
        ("UVXY261218C00025000", -1),
        ("UVXY261218C00030000", 1),
        ("UVXY261218P00020000", -1),
        ("UVXY261218P00015000", 1),
    ]);
    assert_eq!(view.problem, None);
    let expected = with_cash(&view, 500);
    assert_eq!(view.buying_power.as_deref(), Some(expected.as_str()));
    assert_eq!(view.max_loss, MaxLossView::Exact { amount: expected });
}

#[test]
fn m7_05_a_refused_order_shows_no_figure() {
    // A short put with nothing behind it beside a long call: refused as an
    // uncovered short, though at expiry its loss would have a number.
    let legs = [("UVXY261218P00020000", -1), ("UVXY261218C00030000", 1)];
    let view = priced(&legs);
    let problem = view.problem.clone().expect("validation refuses it");
    assert!(
        problem.contains("nothing in the order to cover it"),
        "{problem}"
    );
    assert_eq!(view.buying_power, None);
    assert_eq!(view.max_loss, MaxLossView::NotShown);
    // The market is still shown; it is the risk that is not.
    assert!(!view.mid.is_empty());
    let shell = f3_shell(Environment::Paper, Vec::new());
    assert!(review_order(&shell, &request(&legs)).is_err());

    // Five legs, refused for their number: a plan, and no figure.
    let view = priced(&[
        ("UVXY261218C00025000", -1),
        ("UVXY261218C00026000", 1),
        ("UVXY261218P00025000", -1),
        ("UVXY261218P00024000", 1),
        ("UVXY270115C00030000", 1),
    ]);
    assert!(view.plan.is_some());
    assert_eq!(view.buying_power, None);
    assert_eq!(view.max_loss, MaxLossView::NotShown);
}
