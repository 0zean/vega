//! Plan unit M0-07: synthetic fixtures load and hold the values the plan
//! quotes. Check numbers refer to docs/PLAN.md. Checks 1 and 2 (byte
//! stability of the generator) live in `xtask`.

use vega_domain::{
    Expiry, NaiveDate, Price, QuoteQuality, Right, Strike, Symbol, TimeDelta, Timestamp,
};
use vega_testkit::fixtures::{anchors, test_chain, uvxy_chain};

fn price(text: &str) -> Price {
    Price::parse(text).unwrap()
}

fn strike(text: &str) -> Strike {
    Strike::parse(text).unwrap()
}

fn dec() -> Expiry {
    Expiry::from_ymd(2026, 12, 18).unwrap()
}

fn jan() -> Expiry {
    Expiry::from_ymd(2027, 1, 15).unwrap()
}

/// 16:00 in New York on a late-November day is 21:00 UTC.
fn four_pm_eastern(year: i32, month: u32, day: u32) -> Timestamp {
    NaiveDate::from_ymd_opt(year, month, day)
        .unwrap()
        .and_hms_opt(21, 0, 0)
        .unwrap()
        .and_utc()
}

// Check 3

#[test]
fn m0_07_f3_loads_as_a_164_contract_snapshot_at_the_close() {
    let chain = uvxy_chain();
    let snapshot = &chain.snapshot;
    assert_eq!(snapshot.len(), 164);
    assert_eq!(snapshot.underlying(), &Symbol::parse("UVXY").unwrap());
    assert_eq!(snapshot.as_of(), four_pm_eastern(2026, 11, 27));
    assert_eq!(snapshot.spot(), price("23.41"));
    assert_eq!(snapshot.expiries().collect::<Vec<_>>(), [dec(), jan()]);
    for slice in snapshot.slices() {
        assert_eq!(slice.calls().len(), 41);
        assert_eq!(slice.puts().len(), 41);
        assert_eq!(slice.calls().strikes().next(), Some(strike("10")));
        assert_eq!(slice.calls().strikes().last(), Some(strike("50")));
    }
}

#[test]
fn m0_07_f3_records_the_model_it_was_priced_with() {
    let model = uvxy_chain().model;
    assert_eq!(model.kind, "black_scholes_european");
    assert_eq!(model.rate, 0.04);
    assert_eq!(model.carry_yield, 0.0);
    assert_eq!(model.volatility, 1.0);
    assert_eq!(model.day_count, "act_365_fixed");
}

#[test]
fn m0_07_the_test_chain_behind_f1_and_f2_loads() {
    let chain = test_chain();
    let snapshot = &chain.snapshot;
    assert_eq!(snapshot.len(), 82);
    assert_eq!(snapshot.as_of(), four_pm_eastern(2026, 11, 18));
    assert_eq!(snapshot.spot(), price("100"));
    assert_eq!(snapshot.expiries().collect::<Vec<_>>(), [dec()]);
    assert_eq!(dec().days_from(snapshot.as_of().date_naive()), 30);
    assert_eq!(chain.model.volatility, 0.2);
    for k in ["90", "95", "100", "105", "110"] {
        assert!(snapshot.get(dec(), strike(k), Right::Call).is_some());
        assert!(snapshot.get(dec(), strike(k), Right::Put).is_some());
    }
}

// Check 4

#[test]
fn m0_07_f3_table_quotes_are_exact() {
    let chain = uvxy_chain();
    let cases = [
        (dec(), "25", "1.621428", "1.588999", "1.653857"),
        (jan(), "30", "1.460465", "1.431256", "1.489674"),
    ];
    for (expiry, k, mid, bid, ask) in cases {
        let row = chain.snapshot.get(expiry, strike(k), Right::Call).unwrap();
        assert_eq!(row.quote.bid(), price(bid));
        assert_eq!(row.quote.ask(), price(ask));
        assert_eq!(row.quote.mid(), price(mid));
        assert_eq!(
            chain.model_mid(expiry, strike(k), Right::Call),
            Some(price(mid))
        );
    }
}

#[test]
fn m0_07_anchor_file_holds_the_values_the_plan_quotes() {
    let a = anchors();
    let close = |path: &str, expected: f64, tolerance: f64| {
        let actual = a.number(path);
        assert!(
            (actual - expected).abs() <= tolerance,
            "{path}: {actual} is not within {tolerance} of {expected}"
        );
    };
    close("black_scholes.call", 10.450583572186, 1e-11);
    close("black_scholes.put", 5.573526022257, 1e-11);
    close("f1.pop_l0", 0.743703, 1e-6);
    close("f1.pnl_today_at_spot", 47.9424, 1e-4);
    close("f2.pop_l0", 0.162204, 1e-6);
    close("f3.forward_dec", 23.463937, 1e-6);
    close("f3.forward_jan", 23.536047, 1e-6);
    close("f3.expected_move", 3.991924, 1e-6);
    close("f4.net_debit", 113.853769, 1e-6);
    close("f4.max_loss_base", -148.2773, 1e-4);
    close("f4.max_loss_low", -294.7306, 1e-4);
    close("f4.max_loss_high", -113.8538, 1e-4);
    close("f4.pop_l0_at_front_expiry", 0.417330, 1e-6);
    close("f4.greeks_today.delta_shares", 6.2642, 1e-4);
    close("f4.greeks_today.tenor_weighted_vega", 1.8621, 1e-4);

    let breakevens = a.numbers("f4.breakevens.vol_1_00");
    for (actual, expected) in breakevens.iter().zip([21.3700, 27.7409, 37.7674]) {
        assert!((actual - expected).abs() <= 1e-4, "{actual} vs {expected}");
    }
    assert_eq!(breakevens.len(), 3);
    assert_eq!(a.numbers("f4.pnl_at_front_expiry.vol_1_00").len(), 8);
}

#[test]
fn m0_07_chain_mids_agree_with_the_anchor_entry_prices() {
    // The chain rounds to six decimals; the anchors keep twelve.
    let chain = uvxy_chain();
    let a = anchors();
    let dec_call = chain.model_mid(dec(), strike("25"), Right::Call).unwrap();
    let jan_call = chain.model_mid(jan(), strike("30"), Right::Call).unwrap();
    assert!((dec_call.as_f64() - a.number("f4.entry_dec_25_call")).abs() < 5e-7);
    assert!((jan_call.as_f64() - a.number("f4.entry_jan_30_call")).abs() < 5e-7);
}

// Check 5

#[test]
fn m0_07_contracts_worth_a_cent_or_less_have_no_bid_and_load_one_sided() {
    let cent = price("0.01");
    for chain in [uvxy_chain(), test_chain()] {
        let as_of = chain.snapshot.as_of();
        let mut cheap = 0;
        let mut dear = 0;
        for ((expiry, k, right), model_mid) in chain.model_mids() {
            let quote = chain.snapshot.get(expiry, k, right).unwrap().quote;
            let quality = quote.quality(as_of, TimeDelta::seconds(30));
            if model_mid <= cent {
                cheap += 1;
                assert_eq!(quote.bid(), Price::ZERO, "{expiry} {k} {right:?}");
                assert_eq!(quality, QuoteQuality::OneSided, "{expiry} {k} {right:?}");
            } else {
                dear += 1;
                assert!(quote.bid() > Price::ZERO, "{expiry} {k} {right:?}");
                assert_eq!(quality, QuoteQuality::TwoSided, "{expiry} {k} {right:?}");
            }
        }
        assert!(
            cheap > 0,
            "the fixture should include near-worthless contracts"
        );
        assert!(dear > cheap, "and mostly priced ones");
    }
}

#[test]
fn m0_07_every_quote_is_centred_on_its_model_value_unless_floored() {
    let chain = uvxy_chain();
    for ((expiry, k, right), model_mid) in chain.model_mids() {
        let quote = chain.snapshot.get(expiry, k, right).unwrap().quote;
        if quote.bid() > Price::ZERO {
            assert_eq!(quote.mid(), model_mid, "{expiry} {k} {right:?}");
        }
        assert!(quote.ask() > quote.bid());
    }
}
