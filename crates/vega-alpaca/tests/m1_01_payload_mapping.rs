//! Plan unit M1-01: Alpaca payload mapping. Check numbers refer to
//! docs/PLAN.md. The payloads are the hand-written files under
//! `fixtures/alpaca/`; tests that need a variant start from one of them and
//! change a single field, so every other field stays realistic.

use std::str::FromStr;

use proptest::prelude::*;
use proptest::test_runner::{Config, TestRunner};
use serde_json::{Value, json};
use vega_alpaca::mapping::{self, ListedContract, MappingError, OptionSnapshot, Page, Problem};
use vega_domain::{
    Decimal, Deliverable, ExerciseStyle, Expiry, Money, OccSymbol, QuoteQuality, Right, Strike,
    Symbol, TimeDelta, Timestamp,
};

const SNAPSHOTS: &str = include_str!("../../../fixtures/alpaca/snapshots_page.json");
const EDGE_CASES: &str = include_str!("../../../fixtures/alpaca/snapshots_edge_cases.json");
const CONTRACTS: &str = include_str!("../../../fixtures/alpaca/contracts_page.json");
const ACCOUNT: &str = include_str!("../../../fixtures/alpaca/account.json");

fn dec(text: &str) -> Decimal {
    Decimal::from_str(text).unwrap()
}

fn time(text: &str) -> Timestamp {
    Timestamp::from_str(text).unwrap()
}

fn occ(text: &str) -> OccSymbol {
    OccSymbol::parse(text).unwrap()
}

fn parse(text: &str) -> Value {
    serde_json::from_str(text).unwrap()
}

fn snapshots(value: &Value) -> Result<Page<OptionSnapshot>, MappingError> {
    mapping::snapshots_page(&value.to_string())
}

fn contracts(value: &Value) -> Result<Page<ListedContract>, MappingError> {
    mapping::contracts_page(&value.to_string())
}

fn snapshot<'a>(page: &'a Page<OptionSnapshot>, symbol: &str) -> &'a OptionSnapshot {
    let symbol = occ(symbol);
    page.items
        .iter()
        .find(|s| s.symbol == symbol)
        .unwrap_or_else(|| panic!("{symbol} is not on the page"))
}

/// Removes the member a JSON pointer names, panicking if it is not there,
/// so a typo in a test cannot pass by removing nothing.
fn remove(value: &mut Value, pointer: &str) {
    let (parent, key) = pointer.rsplit_once('/').unwrap();
    let parent = value
        .pointer_mut(parent)
        .unwrap_or_else(|| panic!("no parent at {parent}"));
    let removed = match parent {
        Value::Object(map) => map.remove(key),
        Value::Array(items) => Some(items.remove(key.parse().unwrap())),
        _ => None,
    };
    assert!(removed.is_some(), "nothing at {pointer}");
}

fn set(value: &mut Value, pointer: &str, new: Value) {
    *value
        .pointer_mut(pointer)
        .unwrap_or_else(|| panic!("nothing at {pointer}")) = new;
}

// Check 1

#[test]
fn m1_01_snapshots_page_with_three_contracts_maps_to_three_exact_quotes() {
    let page = mapping::snapshots_page(SNAPSHOTS).unwrap();

    assert_eq!(page.items.len(), 3);
    assert_eq!(page.report.skipped, 0);
    assert_eq!(
        page.next_page_token.as_deref(),
        Some("VVZYWTI3MDExNUMwMDAzMDAwMA==")
    );

    let expected = [
        (
            "UVXY261218C00025000",
            "2.15",
            "2.25",
            "2026-11-27T20:59:58.123456789Z",
        ),
        (
            "UVXY261218P00025000",
            "1.85",
            "1.95",
            "2026-11-27T20:59:59.5Z",
        ),
        ("UVXY270115C00030000", "1.4", "1.55", "2026-11-27T20:59:57Z"),
    ];
    for (item, (symbol, bid, ask, at)) in page.items.iter().zip(expected) {
        assert_eq!(item.symbol, occ(symbol));
        let quote = item.quote;
        // Equal as decimals, and written the same: no float residue.
        assert_eq!(quote.bid().value(), dec(bid), "{symbol} bid");
        assert_eq!(quote.ask().value(), dec(ask), "{symbol} ask");
        assert_eq!(quote.bid().value().to_string(), bid, "{symbol} bid");
        assert_eq!(quote.ask().value().to_string(), ask, "{symbol} ask");
        assert_eq!(quote.at(), time(at), "{symbol} time");
    }

    let first = &page.items[0];
    assert_eq!(first.implied_volatility, Some(1.0213));
    let greeks = first.greeks.unwrap();
    assert_eq!(
        (
            greeks.delta,
            greeks.gamma,
            greeks.theta,
            greeks.vega,
            greeks.rho
        ),
        (0.4719, 0.0791, -0.0592, 0.0284, 0.0047)
    );
}

#[test]
fn m1_01_prices_sent_as_json_numbers_map_to_the_exact_decimal_written() {
    let mut runner = TestRunner::new_with_rng(
        Config {
            cases: 512,
            ..Config::default()
        },
        TestRunner::deterministic().new_rng(),
    );
    let price = (0i64..10_000_000_000, 0u32..=6).prop_map(|(m, scale)| Decimal::new(m, scale));
    runner
        .run(&(price.clone(), price), |(bid, ask)| {
            let body = format!(
                r#"{{"snapshots":{{"UVXY261218C00025000":{{"latestQuote":{{"bp":{bid},"ap":{ask},"t":"2026-11-27T20:59:59Z"}}}}}}}}"#
            );
            let page = mapping::snapshots_page(&body).unwrap();
            let quote = page.items[0].quote;
            prop_assert_eq!(quote.bid().value(), bid);
            prop_assert_eq!(quote.ask().value(), ask);
            Ok(())
        })
        .unwrap();
}

// Check 2

#[test]
fn m1_01_snapshot_lacking_greeks_and_implied_volatility_maps_both_to_none() {
    let page = mapping::snapshots_page(EDGE_CASES).unwrap();
    let zero_dte = snapshot(&page, "UVXY261127C00030000");

    assert_eq!(zero_dte.implied_volatility, None);
    assert_eq!(zero_dte.greeks, None);
    assert_eq!(zero_dte.quote.bid().value(), dec("0.05"));
    assert_eq!(zero_dte.quote.ask().value(), dec("0.1"));
}

#[test]
fn m1_01_greeks_and_implied_volatility_sent_as_null_map_to_none() {
    let mut value = parse(SNAPSHOTS);
    let base = "/snapshots/UVXY261218C00025000";
    set(&mut value, &format!("{base}/greeks"), Value::Null);
    set(
        &mut value,
        &format!("{base}/impliedVolatility"),
        Value::Null,
    );

    let page = snapshots(&value).unwrap();
    let item = snapshot(&page, "UVXY261218C00025000");
    assert_eq!((item.implied_volatility, item.greeks), (None, None));
}

// Check 3

#[test]
fn m1_01_zero_bid_is_one_sided_and_bid_above_ask_is_crossed() {
    let page = mapping::snapshots_page(EDGE_CASES).unwrap();
    let as_of = time("2026-11-27T21:00:00Z");
    let quality = |symbol| {
        snapshot(&page, symbol)
            .quote
            .quality(as_of, TimeDelta::minutes(5))
    };

    assert_eq!(quality("UVXY261218C00060000"), QuoteQuality::OneSided);
    assert_eq!(quality("UVXY261218P00020000"), QuoteQuality::Crossed);
    assert_eq!(quality("UVXY261127C00030000"), QuoteQuality::TwoSided);
}

// Check 4

#[test]
fn m1_01_deliverable_other_than_100_shares_maps_to_non_standard() {
    let page = mapping::contracts_page(CONTRACTS).unwrap();
    let adjusted = page
        .items
        .iter()
        .find(|c| c.symbol == occ("UVXY1261218C00025000"))
        .unwrap();

    assert_eq!(adjusted.contract.deliverable, Deliverable::NonStandard);
    assert!(adjusted.symbol.is_adjusted_root());
    assert_eq!(adjusted.contract.underlying, Symbol::parse("UVXY").unwrap());
    assert_eq!(adjusted.contract.multiplier.get(), 100);

    let standard = &page.items[0];
    assert_eq!(standard.symbol, occ("UVXY261218C00025000"));
    assert_eq!(standard.contract.deliverable, Deliverable::Standard);
    assert_eq!(
        (
            standard.contract.expiry,
            standard.contract.strike,
            standard.contract.right,
            standard.contract.style,
        ),
        (
            Expiry::from_ymd(2026, 12, 18).unwrap(),
            Strike::parse("25").unwrap(),
            Right::Call,
            ExerciseStyle::American,
        )
    );
}

#[test]
fn m1_01_only_exactly_one_lot_of_100_underlying_shares_is_standard() {
    let equity = |symbol: &str, amount: &str| json!({ "type": "equity", "symbol": symbol, "amount": amount });
    let cases = [
        (json!([equity("UVXY", "100")]), Deliverable::Standard),
        (json!([equity("UVXY", "100.000")]), Deliverable::Standard),
        (json!([equity("UVXY", "10")]), Deliverable::NonStandard),
        (json!([equity("UVXY", "150")]), Deliverable::NonStandard),
        (json!([equity("SVXY", "100")]), Deliverable::NonStandard),
        (
            json!([{ "type": "cash", "symbol": "UVXY", "amount": "100" }]),
            Deliverable::NonStandard,
        ),
        (
            json!([equity("UVXY", "100"), { "type": "cash", "symbol": "USD", "amount": "5" }]),
            Deliverable::NonStandard,
        ),
        (
            json!([equity("UVXY", "50"), equity("UVXY", "50")]),
            Deliverable::NonStandard,
        ),
        (
            json!([{ "type": "equity", "symbol": "UVXY" }]),
            Deliverable::NonStandard,
        ),
        (json!([]), Deliverable::NonStandard),
    ];
    for (deliverables, expected) in cases {
        let mut value = parse(CONTRACTS);
        set(
            &mut value,
            "/option_contracts/0/deliverables",
            deliverables.clone(),
        );
        let page = contracts(&value).unwrap();
        assert_eq!(
            page.items[0].contract.deliverable, expected,
            "{deliverables}"
        );
    }
}

#[test]
fn m1_01_size_is_never_read_as_the_multiplier() {
    let mapped = |size: &str, multiplier: &str| {
        let mut value = parse(CONTRACTS);
        set(&mut value, "/option_contracts/0/size", json!(size));
        set(
            &mut value,
            "/option_contracts/0/multiplier",
            json!(multiplier),
        );
        set(&mut value, "/option_contracts/2/size", json!(size));
        let page = contracts(&value).unwrap();
        (
            page.items[0].contract.multiplier.get(),
            page.items[0].contract.deliverable,
            page.items[2].contract.deliverable,
        )
    };

    assert_eq!(
        mapped("100", "100"),
        (100, Deliverable::Standard, Deliverable::NonStandard)
    );
    assert_eq!(
        mapped("10", "100"),
        (100, Deliverable::Standard, Deliverable::NonStandard)
    );
    assert_eq!(
        mapped("1000", "10"),
        (10, Deliverable::Standard, Deliverable::NonStandard)
    );

    let mut without_size = parse(CONTRACTS);
    remove(&mut without_size, "/option_contracts/0/size");
    assert_eq!(
        contracts(&without_size).unwrap().items[0]
            .contract
            .multiplier
            .get(),
        100
    );
}

// Check 5

/// Adds an unknown member, holding nested values of every JSON kind, to
/// every object in the payload, except the snapshots map, whose keys are
/// symbols rather than field names.
fn add_unknown_fields(value: &mut Value, is_symbol_map: bool) {
    match value {
        Value::Object(map) => {
            for (key, member) in map.iter_mut() {
                add_unknown_fields(member, key == "snapshots");
            }
            if !is_symbol_map {
                map.insert(
                    "vegaUnknownField".to_string(),
                    json!({ "n": 1.5, "s": "x", "a": [null, true, {}], "o": { "deep": [] } }),
                );
            }
        }
        Value::Array(items) => items.iter_mut().for_each(|v| add_unknown_fields(v, false)),
        _ => {}
    }
}

#[test]
fn m1_01_unknown_fields_are_ignored() {
    for fixture in [SNAPSHOTS, EDGE_CASES] {
        let mut value = parse(fixture);
        add_unknown_fields(&mut value, false);
        assert_eq!(
            snapshots(&value).unwrap(),
            mapping::snapshots_page(fixture).unwrap()
        );
    }

    let mut value = parse(CONTRACTS);
    add_unknown_fields(&mut value, false);
    assert_eq!(
        contracts(&value).unwrap(),
        mapping::contracts_page(CONTRACTS).unwrap()
    );

    let mut value = parse(ACCOUNT);
    add_unknown_fields(&mut value, false);
    assert_eq!(
        mapping::account(&value.to_string()).unwrap(),
        mapping::account(ACCOUNT).unwrap()
    );
}

#[test]
fn m1_01_missing_required_field_yields_mapping_error_naming_it() {
    let call = "UVXY261218C00025000";
    let snapshot_cases = [
        ("/snapshots".to_string(), "snapshots".to_string()),
        (
            format!("/snapshots/{call}/latestQuote"),
            format!("snapshots.{call}.latestQuote"),
        ),
        (
            format!("/snapshots/{call}/latestQuote/bp"),
            format!("snapshots.{call}.latestQuote.bp"),
        ),
        (
            format!("/snapshots/{call}/latestQuote/ap"),
            format!("snapshots.{call}.latestQuote.ap"),
        ),
        (
            format!("/snapshots/{call}/latestQuote/t"),
            format!("snapshots.{call}.latestQuote.t"),
        ),
        (
            format!("/snapshots/{call}/greeks/delta"),
            format!("snapshots.{call}.greeks.delta"),
        ),
        (
            format!("/snapshots/{call}/greeks/gamma"),
            format!("snapshots.{call}.greeks.gamma"),
        ),
        (
            format!("/snapshots/{call}/greeks/theta"),
            format!("snapshots.{call}.greeks.theta"),
        ),
        (
            format!("/snapshots/{call}/greeks/vega"),
            format!("snapshots.{call}.greeks.vega"),
        ),
        (
            format!("/snapshots/{call}/greeks/rho"),
            format!("snapshots.{call}.greeks.rho"),
        ),
    ];
    for (pointer, field) in snapshot_cases {
        let mut value = parse(SNAPSHOTS);
        remove(&mut value, &pointer);
        assert_eq!(
            snapshots(&value),
            Err(MappingError {
                field,
                problem: Problem::Missing
            }),
            "removed {pointer}"
        );
    }

    let mut contract_cases = vec![(
        "/option_contracts".to_string(),
        "option_contracts".to_string(),
    )];
    for name in [
        "symbol",
        "underlying_symbol",
        "expiration_date",
        "type",
        "style",
        "strike_price",
        "multiplier",
        "deliverables",
    ] {
        contract_cases.push((
            format!("/option_contracts/2/{name}"),
            format!("option_contracts[2].{name}"),
        ));
    }
    for (pointer, field) in contract_cases {
        let mut value = parse(CONTRACTS);
        remove(&mut value, &pointer);
        assert_eq!(
            contracts(&value),
            Err(MappingError {
                field,
                problem: Problem::Missing
            }),
            "removed {pointer}"
        );
    }

    for name in ["cash", "equity", "last_equity", "buying_power"] {
        let mut value = parse(ACCOUNT);
        remove(&mut value, &format!("/{name}"));
        assert_eq!(
            mapping::account(&value.to_string()),
            Err(MappingError {
                field: name.to_string(),
                problem: Problem::Missing
            }),
            "removed {name}"
        );
    }
}

#[test]
fn m1_01_optional_fields_may_be_missing() {
    let call = "/snapshots/UVXY261218C00025000";
    for pointer in [
        "/next_page_token".to_string(),
        format!("{call}/greeks"),
        format!("{call}/impliedVolatility"),
        format!("{call}/latestTrade"),
        format!("{call}/latestQuote/bs"),
    ] {
        let mut value = parse(SNAPSHOTS);
        remove(&mut value, &pointer);
        assert!(snapshots(&value).is_ok(), "removed {pointer}");
    }

    let mut value = parse(CONTRACTS);
    remove(&mut value, "/next_page_token");
    assert_eq!(contracts(&value).unwrap().next_page_token, None);

    let mut value = parse(ACCOUNT);
    remove(&mut value, "/options_buying_power");
    assert_eq!(
        mapping::account(&value.to_string())
            .unwrap()
            .options_buying_power,
        None
    );
}

fn invalid_field<T: std::fmt::Debug>(result: Result<T, MappingError>) -> String {
    match result {
        Err(MappingError {
            field,
            problem: Problem::Invalid(_),
        }) => field,
        other => panic!("expected an invalid field, got {other:?}"),
    }
}

#[test]
fn m1_01_invalid_values_yield_mapping_error_naming_the_field() {
    let quote = "/snapshots/UVXY261218C00025000/latestQuote";
    let quote_field = "snapshots.UVXY261218C00025000.latestQuote";
    for (pointer, new, field) in [
        (
            format!("{quote}/bp"),
            json!(-0.05),
            format!("{quote_field}.bp"),
        ),
        (
            format!("{quote}/ap"),
            json!(-1),
            format!("{quote_field}.ap"),
        ),
        (
            format!("{quote}/t"),
            json!("yesterday"),
            format!("{quote_field}.t"),
        ),
    ] {
        let mut value = parse(SNAPSHOTS);
        set(&mut value, &pointer, new);
        assert_eq!(invalid_field(snapshots(&value)), field, "{pointer}");
    }

    for (name, new) in [
        ("underlying_symbol", json!("not a symbol")),
        ("expiration_date", json!("18/12/2026")),
        ("type", json!("Call")),
        ("style", json!("bermudan")),
        ("strike_price", json!("0")),
        ("multiplier", json!("0")),
        ("multiplier", json!("100.5")),
        // The symbol says 18 Dec 2026, 25, call; the fields now disagree.
        ("expiration_date", json!("2026-12-19")),
    ] {
        let mut value = parse(CONTRACTS);
        set(
            &mut value,
            &format!("/option_contracts/0/{name}"),
            new.clone(),
        );
        let field = invalid_field(contracts(&value));
        let expected = if name == "expiration_date" && new == json!("2026-12-19") {
            "option_contracts[0].symbol".to_string()
        } else {
            format!("option_contracts[0].{name}")
        };
        assert_eq!(field, expected, "{name} = {new}");
    }
    for (name, new) in [("strike_price", json!("30")), ("type", json!("put"))] {
        let mut value = parse(CONTRACTS);
        set(&mut value, &format!("/option_contracts/0/{name}"), new);
        assert_eq!(
            invalid_field(contracts(&value)),
            "option_contracts[0].symbol"
        );
    }
}

#[test]
fn m1_01_malformed_payload_is_a_mapping_error_on_the_payload() {
    for body in [
        "",
        "{",
        "[]",
        r#"{"snapshots": {"UVXY261218C00025000": {"latestQuote": {"bp": "abc"}}}}"#,
    ] {
        match mapping::snapshots_page(body) {
            Err(MappingError {
                field,
                problem: Problem::Malformed(_),
            }) => assert_eq!(field, "payload"),
            other => panic!("{body:?} gave {other:?}"),
        }
    }
}

#[test]
fn m1_01_account_maps_to_exact_money() {
    let account = mapping::account(ACCOUNT).unwrap();
    let money = |text| Money::parse(text).unwrap();

    assert_eq!(account.cash, money("21310.55"));
    assert_eq!(account.equity, money("48210.55"));
    assert_eq!(account.last_equity, money("48026.30"));
    assert_eq!(account.buying_power, money("96421.10"));
    assert_eq!(account.options_buying_power, Some(money("18210.40")));
}

// Check 6

#[test]
fn m1_01_unparseable_option_symbol_is_skipped_and_counted() {
    let page = mapping::snapshots_page(EDGE_CASES).unwrap();
    assert_eq!(page.report.skipped, 1);
    assert_eq!(page.items.len(), 3);
    assert!(
        page.items
            .iter()
            .all(|s| s.symbol.to_string() != "UVXY261218X00025000")
    );

    let page = mapping::contracts_page(CONTRACTS).unwrap();
    assert_eq!(page.report.skipped, 1);
    let symbols: Vec<String> = page.items.iter().map(|c| c.symbol.to_string()).collect();
    assert_eq!(
        symbols,
        [
            "UVXY261218C00025000",
            "UVXY261218P00025000",
            "UVXY1261218C00025000"
        ]
    );
}

#[test]
fn m1_01_a_skipped_record_is_not_validated() {
    // The record with the unparseable symbol has no quote at all now; it is
    // still only skipped, since it cannot be named as a contract.
    let mut value = parse(EDGE_CASES);
    remove(&mut value, "/snapshots/UVXY261218X00025000/latestQuote");
    let page = snapshots(&value).unwrap();
    assert_eq!((page.items.len(), page.report.skipped), (3, 1));

    let mut value = parse(CONTRACTS);
    remove(&mut value, "/option_contracts/3/strike_price");
    let page = contracts(&value).unwrap();
    assert_eq!((page.items.len(), page.report.skipped), (3, 1));
}
