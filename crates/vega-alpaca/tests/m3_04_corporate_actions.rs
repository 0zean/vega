//! Plan unit M3-04 check 3: a corporate-action payload maps to splits.
//! Checks 1 and 2 are `vega-analytics` tests.

use std::str::FromStr;

use vega_alpaca::mapping::{MappingError, Problem, corporate_action_splits};
use vega_domain::{Decimal, NaiveDate};

const ACTIONS: &str = include_str!("../../../fixtures/alpaca/corporate_actions.json");

fn date(text: &str) -> NaiveDate {
    NaiveDate::from_str(text).unwrap()
}

#[test]
fn m3_04_a_corporate_action_payload_maps_to_its_ratios_and_ex_dates() {
    let page = corporate_action_splits(ACTIONS).unwrap();
    assert_eq!(page.next_page_token, None);
    let got: Vec<(String, NaiveDate, Decimal, Decimal, Decimal)> = page
        .items
        .iter()
        .map(|s| {
            (
                s.symbol().to_string(),
                s.ex_date(),
                s.old_rate(),
                s.new_rate(),
                s.price_factor(),
            )
        })
        .collect();
    assert_eq!(
        got,
        [
            // In ex-date order; the cash dividend is not a split.
            (
                "SRE".to_string(),
                date("2023-08-22"),
                Decimal::from(1),
                Decimal::from(2),
                Decimal::from_str("0.5").unwrap()
            ),
            (
                "UVXY".to_string(),
                date("2024-04-11"),
                Decimal::from(10),
                Decimal::from(1),
                Decimal::from(10)
            ),
        ]
    );
}

#[test]
fn m3_04_a_split_missing_its_ex_date_names_the_field() {
    let broken = ACTIONS.replacen("\"ex_date\": \"2024-04-11\",", "", 1);
    assert_eq!(
        corporate_action_splits(&broken),
        Err(MappingError {
            field: "corporate_actions.reverse_splits[0].ex_date".into(),
            problem: Problem::Missing,
        })
    );
    let zero = ACTIONS.replacen("\"new_rate\": 1,", "\"new_rate\": 0,", 1);
    let refused = corporate_action_splits(&zero).unwrap_err();
    assert!(matches!(refused.problem, Problem::Invalid(_)), "{refused}");
    // A page with no splits at all is an empty page, not an error.
    let none =
        corporate_action_splits(r#"{"corporate_actions": {}, "next_page_token": "abc"}"#).unwrap();
    assert!(none.items.is_empty());
    assert_eq!(none.next_page_token.as_deref(), Some("abc"));
}
