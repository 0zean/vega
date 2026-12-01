//! Plan unit M5-07, the shell's side: the `hedge` command that feeds the
//! strip and explorer, and tickets pre-filled with an adjustment's trades.
//! The UI's checks are in `apps/desktop/ui/tests/hedge.test.tsx`.

//!
//! Since M7-01 the explorer and adjustment tickets act only on a position
//! the account holds on a live chain, so those parts run on a broker that
//! lists F3 and holds F4. The strip's measures are still F4's on the
//! fixture.

use vega_desktop::codegen::{
    FixedBroker, StoppedClock, f3_shell, f4_hedge, f4_hedge_request, f4_held_hedge,
    f4_held_hedge_request, f4_holdings, f4_ticket_request,
};
use vega_desktop::commands::Shell;
use vega_desktop::dto::{MaxLossView, TradeRequest};
use vega_desktop::trading::{review_order, ticket};
use vega_domain::Environment;

fn shell() -> Shell<StoppedClock, FixedBroker> {
    f3_shell(Environment::Paper, f4_holdings())
}

#[test]
fn m5_07_the_hedge_view_carries_the_band_and_triggers() {
    let view = f4_hedge();
    // M5-02's deltas and M5-03's band for the same inputs.
    assert!((view.delta - 6.2642).abs() < 1e-4, "{}", view.delta);
    assert!((view.adjusted_delta - 9.9884).abs() < 1e-4);
    assert!((view.half_width - 5.6902).abs() < 1e-4);
    let below = view.trigger_below.expect("a trigger below spot");
    assert!(below > 11.7 && below < 14.0, "{below}");
    assert_eq!(view.trigger_above, None);
    assert_eq!(view.prompts, ["hedgeDelta"]);
}

#[test]
fn m5_07_the_hedge_view_carries_ranked_candidates_for_a_position_held() {
    let view = f4_held_hedge();
    assert_eq!(view.explorer_note, None);
    // M5-04's ranking, best first.
    let kinds: Vec<&str> = view.candidates.iter().map(|c| c.kind.as_str()).collect();
    assert_eq!(
        kinds,
        [
            "closeAll",
            "closeHalf",
            "rollUp",
            "rollDown",
            "addLong",
            "removeLong",
            "shares"
        ]
    );
    // Each change is on the request's grid.
    let grid = f4_held_hedge_request(&shell()).grid;
    assert_eq!(grid.len(), f4_hedge_request().grid.len());
    for c in &view.candidates {
        assert_eq!(c.change.len(), grid.len(), "{}", c.kind);
    }
}

#[test]
fn m5_07_an_adjustment_ticket_trades_against_the_position_held() {
    let shell = shell();
    let with = |trades: Vec<(&str, i32)>| {
        let mut request = f4_ticket_request(None);
        request.trades = Some(
            trades
                .into_iter()
                .map(|(symbol, quantity)| TradeRequest {
                    symbol: symbol.into(),
                    quantity,
                })
                .collect(),
        );
        request
    };

    // Close half: buy 1 Dec 25 call and sell 1 Jan 30 call, both closing.
    let half = with(vec![
        ("UVXY261218C00025000", 1),
        ("UVXY270115C00030000", -1),
    ]);
    let view = ticket(&shell, &half).unwrap();
    let legs: Vec<_> = view
        .legs
        .iter()
        .map(|l| (l.symbol.as_str(), l.side.as_str(), l.intent.as_str()))
        .collect();
    assert_eq!(
        legs,
        [
            ("UVXY261218C00025000", "buy", "close"),
            ("UVXY270115C00030000", "sell", "close")
        ]
    );
    assert_eq!(view.max_loss, MaxLossView::NotShown);
    assert_eq!(view.problem, None);

    // Roll the short down: closes the 25s, opens the 24s, covered by the
    // Jan longs held.
    let roll = with(vec![
        ("UVXY261218C00025000", 2),
        ("UVXY261218C00024000", -2),
    ]);
    let view = ticket(&shell, &roll).unwrap();
    assert_eq!(view.legs[1].intent, "open");
    assert_eq!(view.problem, None);
    assert!(review_order(&shell, &roll).is_ok());

    // Selling the Jan longs down to one would leave a short bare.
    let bare = with(vec![("UVXY270115C00030000", -2)]);
    assert!(ticket(&shell, &bare).unwrap().problem.is_some());

    // Shares alone are priced at spot.
    let shares = with(vec![("UVXY", -10)]);
    let view = ticket(&shell, &shares).unwrap();
    assert_eq!(
        (
            view.natural.as_str(),
            view.mid.as_str(),
            view.opposite.as_str()
        ),
        ("-23.41", "-23.41", "-23.41")
    );
    assert_eq!(view.quantity, 10);
}
