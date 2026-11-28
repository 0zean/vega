# Alpaca payloads

Hand-written from Alpaca's documented response schemas (plan unit M1-01). They
are not generated, so `cargo xtask goldens` neither writes nor checks them.
They feed the mapping tests in `crates/vega-alpaca/tests/m1_01_payload_mapping.rs`.
Unit M1-10 records real payloads into `recorded/`, with identifiers redacted,
and the same tests then run against those.

- `snapshots_page.json`: `GET /v1beta1/options/snapshots/UVXY`. Three contracts
  with quotes, vendor IV and greeks, plus fields the mapper ignores.
- `snapshots_edge_cases.json`: a 0DTE contract without IV or greeks, a zero bid,
  a crossed quote and an unparseable symbol.
- `contracts_page.json`: `GET /v2/options/contracts?show_deliverables=true`. Two
  standard contracts, an adjusted `UVXY1` series delivering 10 shares plus cash,
  and an unparseable symbol.
- `account.json`: `GET /v2/account` with every identifier blanked.

Every identifier in these files is a placeholder. Never paste a real account
number, key or order id here.
