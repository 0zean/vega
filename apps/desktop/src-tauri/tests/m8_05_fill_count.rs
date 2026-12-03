//! Plan unit M8-05, the shell's side of check 5: the open orders say how
//! many fills the session knows of, so the screen can tell when to read the
//! balances again. The rest of the unit is in
//! `apps/desktop/ui/tests/refresh.test.tsx`.

use std::str::FromStr;

use vega_desktop::codegen::f3_shell;
use vega_desktop::trading::{apply_update, open_orders};
use vega_domain::{Decimal, Environment, Execution, OrderUpdate, Timestamp, TradeEvent};

fn update(event: TradeEvent) -> OrderUpdate {
    OrderUpdate {
        broker_id: "broker-1".into(),
        client_order_id: "client-1".into(),
        event,
    }
}

fn execution(id: &str) -> Execution {
    Execution {
        id: id.into(),
        qty: Decimal::ONE,
        price: Decimal::from_str("1.14").unwrap(),
        at: Timestamp::from_str("2026-11-30T15:00:01Z").unwrap(),
        legs: Vec::new(),
    }
}

// Check 5

#[test]
fn m8_05_the_fill_count_moves_once_for_each_new_fill_and_for_nothing_else() {
    let shell = f3_shell(Environment::Paper, Vec::new());
    let fills = || open_orders(&shell).unwrap().fills;
    assert_eq!(fills(), 0);

    // Accepted, nothing filled yet.
    apply_update(&shell, &update(TradeEvent::Working));
    assert_eq!(fills(), 0);

    apply_update(
        &shell,
        &update(TradeEvent::PartialFill {
            execution: execution("exec-1"),
        }),
    );
    assert_eq!(fills(), 1);

    // The stream repeating itself is not another fill.
    apply_update(
        &shell,
        &update(TradeEvent::PartialFill {
            execution: execution("exec-1"),
        }),
    );
    assert_eq!(fills(), 1);

    apply_update(
        &shell,
        &update(TradeEvent::Fill {
            execution: execution("exec-2"),
        }),
    );
    assert_eq!(fills(), 2);

    // A fill on another order counts too, and a cancel does not.
    apply_update(
        &shell,
        &OrderUpdate {
            broker_id: "broker-2".into(),
            client_order_id: "client-2".into(),
            event: TradeEvent::Fill {
                execution: execution("exec-3"),
            },
        },
    );
    assert_eq!(fills(), 3);
    apply_update(&shell, &update(TradeEvent::Canceled));
    assert_eq!(fills(), 3);
}
