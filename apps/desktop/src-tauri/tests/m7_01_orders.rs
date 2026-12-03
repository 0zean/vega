//! Plan unit M7-01, the shell's side: orders only on a live chain, against
//! what the account holds. Check numbers refer to docs/PLAN.md. Check 2 is
//! `crates/vega-alpaca/tests/m7_01_positions.rs`; the UI's side of checks 1
//! and 6 is in `apps/desktop/ui/tests/`.

use vega_app::ports::PositionLeg;
use vega_desktop::codegen::{
    FixedBroker, LIVE_F4_LEGS, StoppedClock, f3_listing, f3_shell, f4_held_hedge_request,
    f4_holdings, f4_ticket_request, fixture_account, fixture_request, holding, live_request,
};
use vega_desktop::commands::{self, Shell};
use vega_desktop::dto::{ChainRequest, IpcError, TicketRequest, TradeRequest};
use vega_desktop::hedging::hedge;
use vega_desktop::trading::{
    Holdings, TradeError, check_held, free_shares, refresh_holdings, review_order, submit_order,
    ticket,
};
use vega_domain::{Environment, Symbol, TimeDelta};

type LiveShell = Shell<StoppedClock, FixedBroker>;

fn shell(positions: Vec<PositionLeg>) -> LiveShell {
    f3_shell(Environment::Paper, positions)
}

fn block<T>(future: impl Future<Output = T>) -> T {
    tauri::async_runtime::block_on(future)
}

/// A ticket for `trades` against F4 on screen.
fn adjustment(trades: &[(&str, i32)]) -> TicketRequest {
    TicketRequest {
        trades: Some(
            trades
                .iter()
                .map(|&(symbol, quantity)| TradeRequest {
                    symbol: symbol.into(),
                    quantity,
                })
                .collect(),
        ),
        ..f4_ticket_request(None)
    }
}

/// A ticket opening `legs` on the live chain.
fn opening(legs: &[(&str, i32)]) -> TicketRequest {
    TicketRequest {
        source: live_request(legs).source,
        limit: None,
        trades: None,
        position: None,
    }
}

fn refusal(result: Result<impl std::fmt::Debug, IpcError>) -> String {
    match result {
        Err(IpcError::Refused { code, .. }) => code,
        other => panic!("expected a refusal, got {other:?}"),
    }
}

const CLOSE_HALF: &[(&str, i32)] = &[("UVXY261218C00025000", 1), ("UVXY270115C00030000", -1)];

// Check 1

#[test]
fn m7_01_a_fixture_source_is_refused_a_ticket_and_a_review() {
    let fixture = TicketRequest {
        source: fixture_request("uvxy", "calendar_back_ratio").source,
        limit: None,
        trades: None,
        position: None,
    };
    // On a shell with a broker and a live chain loaded, and on one without.
    let live = shell(f4_holdings());
    assert_eq!(refusal(ticket(&live, &fixture)), "offline_source");
    assert_eq!(refusal(review_order(&live, &fixture)), "offline_source");
    let offline = Shell::new(StoppedClock(f3_listing().as_of));
    assert_eq!(refusal(ticket(&offline, &fixture)), "offline_source");
    assert_eq!(refusal(review_order(&offline, &fixture)), "offline_source");

    // An adjustment to a fixture is refused the same way.
    let adjust = TicketRequest {
        trades: adjustment(CLOSE_HALF).trades,
        ..fixture
    };
    assert_eq!(refusal(ticket(&live, &adjust)), "offline_source");
    assert_eq!(
        live.account()
            .unwrap()
            .sent
            .load(std::sync::atomic::Ordering::SeqCst),
        0
    );
}

// Check 3

#[test]
fn m7_01_close_half_of_f4_held_is_two_closing_legs() {
    let shell = shell(f4_holdings());
    let view = ticket(&shell, &adjustment(CLOSE_HALF)).unwrap();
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
    assert_eq!(view.problem, None);
    assert!(review_order(&shell, &adjustment(CLOSE_HALF)).is_ok());
}

#[test]
fn m7_01_an_adjustment_to_a_position_not_held_is_refused_and_no_review_is_issued() {
    let shell = shell(Vec::new());
    assert_eq!(refusal(ticket(&shell, &adjustment(CLOSE_HALF))), "not_held");
    let refused = review_order(&shell, &adjustment(CLOSE_HALF));
    assert_eq!(
        refused.unwrap_err(),
        IpcError::from(TradeError::NotHeld { leg: 0 })
    );
    // No id was issued, so there is nothing to submit.
    let first_id = format!("{:032x}", 1u128);
    assert!(block(submit_order(&shell, &first_id)).is_err());
    assert_eq!(
        shell
            .account()
            .unwrap()
            .sent
            .load(std::sync::atomic::Ordering::SeqCst),
        0
    );
}

#[test]
fn m7_01_not_held_names_the_first_leg_the_account_lacks() {
    let shell = shell(Vec::new());
    let strategy = commands::resolve(&shell, &live_request(LIVE_F4_LEGS))
        .unwrap()
        .request
        .strategy;
    let dec = holding("UVXY261218C00025000", -2, "1.62");
    let cases: [(Vec<PositionLeg>, Result<(), TradeError>); 6] = [
        (f4_holdings(), Ok(())),
        (Vec::new(), Err(TradeError::NotHeld { leg: 0 })),
        // The short only: the long is the one missing.
        (vec![dec.clone()], Err(TradeError::NotHeld { leg: 1 })),
        // Too few of the long.
        (
            vec![dec.clone(), holding("UVXY270115C00030000", 2, "1.46")],
            Err(TradeError::NotHeld { leg: 1 }),
        ),
        // The right contract on the wrong side.
        (
            vec![
                holding("UVXY261218C00025000", 2, "1.62"),
                holding("UVXY270115C00030000", 3, "1.46"),
            ],
            Err(TradeError::NotHeld { leg: 0 }),
        ),
        // More than the position on screen is still held.
        (
            vec![
                holding("UVXY261218C00025000", -4, "1.62"),
                holding("UVXY270115C00030000", 6, "1.46"),
            ],
            Ok(()),
        ),
    ];
    for (holdings, expected) in cases {
        assert_eq!(check_held(&strategy, &holdings), expected, "{holdings:?}");
    }
}

#[test]
fn m7_01_holdings_never_read_refuse_an_adjustment() {
    // A broker and a chain, but nobody has read the positions.
    let chain = f3_listing();
    let shell = Shell::with_account(
        StoppedClock(chain.as_of),
        Environment::Paper,
        Some(FixedBroker {
            balances: fixture_account().0,
            positions: f4_holdings(),
            chain,
            sent: Default::default(),
            asset: None,
        }),
    );
    block(commands::load_chain(
        &shell,
        &ChainRequest {
            underlying: "UVXY".into(),
            include_nonstandard: false,
        },
    ))
    .unwrap();
    assert_eq!(shell.trading().holdings(), Holdings::NotRead);
    assert_eq!(
        refusal(ticket(&shell, &adjustment(CLOSE_HALF))),
        "holdings_not_read"
    );
    // Opening a new position needs no holdings.
    assert!(ticket(&shell, &f4_ticket_request(None)).is_ok());

    // Read, they are kept until they are older than asked for.
    block(refresh_holdings(&shell, TimeDelta::zero()));
    let read = shell.trading().holdings();
    assert_eq!(read.legs().unwrap(), f4_holdings());
    block(refresh_holdings(&shell, TimeDelta::seconds(5)));
    assert_eq!(shell.trading().holdings(), read);
    assert!(ticket(&shell, &adjustment(CLOSE_HALF)).is_ok());
}

// Check 4

#[test]
fn m7_01_closing_more_than_is_held_is_refused_never_sent_as_an_opening_sale() {
    let shell = shell(f4_holdings());
    let oversold = adjustment(&[("UVXY270115C00030000", -5)]);
    let expected = IpcError::from(TradeError::ExceedsHolding { held: 3, asked: 5 });
    assert_eq!(ticket(&shell, &oversold).unwrap_err(), expected);
    assert_eq!(review_order(&shell, &oversold).unwrap_err(), expected);
    assert_eq!(refusal(ticket(&shell, &oversold)), "exceeds_holding");

    // Buying back more shorts than are held is the same refusal.
    let overbought = adjustment(&[("UVXY261218C00025000", 3)]);
    assert_eq!(
        ticket(&shell, &overbought).unwrap_err(),
        IpcError::from(TradeError::ExceedsHolding { held: 2, asked: 3 })
    );

    // Exactly what is held closes it.
    let all = adjustment(&[("UVXY261218C00025000", 2), ("UVXY270115C00030000", -3)]);
    let view = ticket(&shell, &all).unwrap();
    assert!(view.legs.iter().all(|l| l.intent == "close"));
    assert_eq!(view.problem, None);
}

// Check 5

#[test]
fn m7_01_shares_held_in_the_account_cover_a_short_call() {
    let short_call = opening(&[("UVXY261218C00025000", -1)]);

    let with_shares = shell(vec![holding("UVXY", 100, "22.905")]);
    assert_eq!(ticket(&with_shares, &short_call).unwrap().problem, None);
    assert!(review_order(&with_shares, &short_call).is_ok());

    let without = shell(Vec::new());
    let problem = ticket(&without, &short_call).unwrap().problem;
    assert_eq!(
        problem.as_deref(),
        Some("leg 0 is a short option with nothing in the order to cover it")
    );
    assert!(review_order(&without, &short_call).is_err());

    // 99 shares cover nothing, and shares of another name are not these.
    for held in [holding("UVXY", 99, "22.905"), holding("SPY", 100, "600")] {
        let shell = shell(vec![held]);
        assert!(ticket(&shell, &short_call).unwrap().problem.is_some());
    }
}

#[test]
fn m7_01_shares_already_covering_a_short_call_are_not_counted_twice() {
    let uvxy = Symbol::parse("UVXY").unwrap();
    let shares = holding("UVXY", 100, "22.905");
    let short = holding("UVXY261218C00030000", -1, "0.80");
    assert_eq!(free_shares(std::slice::from_ref(&shares), &uvxy), 100);
    assert_eq!(free_shares(&[shares.clone(), short.clone()], &uvxy), 0);
    // A short put, a long call and a short position in the shares free none.
    assert_eq!(
        free_shares(
            &[
                holding("UVXY", 300, "22.905"),
                holding("UVXY261218P00020000", -5, "0.50"),
                holding("UVXY270115C00030000", 2, "1.46"),
                short.clone(),
            ],
            &uvxy
        ),
        200
    );
    assert_eq!(free_shares(&[holding("UVXY", -100, "22.905")], &uvxy), 0);

    let shell = shell(vec![shares, short]);
    let another = opening(&[("UVXY261218C00025000", -1)]);
    assert!(ticket(&shell, &another).unwrap().problem.is_some());
}

// Check 6

#[test]
fn m7_01_the_explorer_has_candidates_only_for_a_position_the_account_holds() {
    let held = shell(f4_holdings());
    let request = f4_held_hedge_request(&held);
    let view = hedge(&held, &request).unwrap();
    assert_eq!(view.explorer_note, None);
    assert_eq!(view.candidates.len(), 7);

    // The same strategy, proposed: the strip's measures, and no candidates.
    let proposed = shell(Vec::new());
    let bare = hedge(&proposed, &request).unwrap();
    assert!(bare.candidates.is_empty());
    assert_eq!(
        bare.explorer_note.as_deref(),
        Some("Adjustments are for positions the account holds; this one is proposed, not held.")
    );
    assert_eq!(
        (bare.delta, bare.adjusted_delta, bare.half_width),
        (view.delta, view.adjusted_delta, view.half_width)
    );
    assert_eq!(
        (bare.trigger_below, bare.trigger_above, &bare.prompts),
        (view.trigger_below, view.trigger_above, &view.prompts)
    );
    assert_eq!(bare.cvar_before, view.cvar_before);

    // Part of it held is not held.
    let partly = shell(vec![holding("UVXY270115C00030000", 3, "1.46")]);
    assert!(hedge(&partly, &request).unwrap().candidates.is_empty());

    // A fixture is never held.
    let fixture = vega_desktop::codegen::f4_hedge();
    assert!(fixture.candidates.is_empty());
    assert_eq!(
        fixture.explorer_note.as_deref(),
        Some("Adjustments are for positions the account holds; this is an offline fixture.")
    );
}
