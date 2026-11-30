//! Plan unit M4-06 check 4, at the adapter: an activities page with both
//! spellings of option exercise that Alpaca's documentation uses. The
//! payload follows the documented examples, with placeholder ids.

use vega_alpaca::mapping::activities_page;
use vega_app::reconcile::ActivityKind;
use vega_domain::Decimal;

const PAGE: &str = r#"[
  {"id": "20261218000000000::00000000-0000-0000-0000-000000000001", "activity_type": "OPASN",
   "date": "2026-12-18", "net_amount": "0", "description": "Option Assignment",
   "symbol": "UVXY261218C00025000", "qty": "2", "status": "executed"},
  {"id": "20261218000000000::00000000-0000-0000-0000-000000000002", "activity_type": "OPTRD",
   "date": "2026-12-18", "net_amount": "5000", "description": "Option Trade",
   "symbol": "UVXY", "qty": "-200", "price": "25", "status": "executed"},
  {"id": "20270115000000000::00000000-0000-0000-0000-000000000003", "activity_type": "OPEXC",
   "date": "2027-01-15", "net_amount": "0", "description": "Option Exercise",
   "symbol": "UVXY270115C00030000", "qty": "-1", "status": "executed"},
  {"id": "20270115000000000::00000000-0000-0000-0000-000000000004", "activity_type": "OPXRC",
   "date": "2027-01-15", "net_amount": "0", "description": "Option exercise",
   "symbol": "UVXY270115C00030000", "qty": "-2", "status": "executed"},
  {"id": "20270115000000000::00000000-0000-0000-0000-000000000005", "activity_type": "OPEXP",
   "date": "2027-01-15", "net_amount": "0", "description": "Option Expiry",
   "symbol": "UVXY270115P00020000", "qty": "-1", "status": "executed"},
  {"id": "20270115000000000::00000000-0000-0000-0000-000000000006", "activity_type": "FILL",
   "transaction_time": "2027-01-15T15:00:00Z", "type": "fill", "price": "1.14",
   "qty": "1", "side": "buy", "symbol": "UVXY270115C00030000"}
]"#;

#[test]
fn m4_06_both_exercise_codes_map_to_an_exercise() {
    let page = activities_page(PAGE).unwrap();
    let kinds: Vec<_> = page.items.iter().map(|a| a.kind).collect();
    assert_eq!(
        kinds,
        [
            ActivityKind::Assignment,
            ActivityKind::ShareTrade,
            ActivityKind::Exercise,
            ActivityKind::Exercise,
            ActivityKind::Expiry,
        ]
    );
    assert_eq!(page.other, 1);
    assert_eq!(
        page.last_id.as_deref(),
        Some("20270115000000000::00000000-0000-0000-0000-000000000006")
    );
    assert_eq!(page.items[1].qty, Decimal::from(-200));
    assert_eq!(page.items[0].symbol, "UVXY261218C00025000");
}

#[test]
fn m4_06_an_option_event_without_a_symbol_names_the_field() {
    let page = r#"[{"id": "1", "activity_type": "OPEXP", "date": "2026-12-18", "qty": "-1"}]"#;
    let error = activities_page(page).unwrap_err();
    assert_eq!(error.field, "[0].symbol");
}
