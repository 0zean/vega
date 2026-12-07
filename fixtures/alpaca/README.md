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
- `asset.json` (plan unit M8-04): `GET /v2/assets/UVXY`, from the documented
  schema, shortable but not easy to borrow. The M10-07 probe recorded a real
  one into `recorded/`.
- `positions.json` (plan unit M7-01): `GET /v2/positions`, from the documented
  schema. F4 as held (short 2 Dec 25 calls, long 3 Jan 30 calls) and 100 UVXY
  shares, with placeholder asset ids. The M7-07 probe records a real one.
- `corporate_actions.json` (plan unit M3-04): `GET /v1/corporate-actions`, as
  the API reference documents it on 27 May 2026. A 1-for-10 reverse split of
  UVXY (old rate 10, new rate 1), a 2-for-1 forward split of SRE, and a cash
  dividend the split mapper ignores. Ids and CUSIPs are placeholders (CUSIPs
  spelled out, so the M1-10 secret scan does not read them as account
  numbers), and the
  dates are illustrative, not UVXY's actual split history.
- `bars_page_1.json` and `bars_page_2.json` (plan unit M10-02): two linked
  pages of `GET /v2/stocks/UVXY/bars` at `timeframe=1Day`, from the
  documented schema. Five days as traded around the reverse split in
  `corporate_actions.json`: closes near 2 before 2024-04-11 and near 21 from
  it, the prices of M3-04's first check. Each bar is stamped midnight in New
  York as a UTC time. The M10-07 probe recorded real ones into `recorded/`.
- `chain_snapshots.json`, `chain_contracts.json` and `stock_snapshot.json`
  (plan unit M1-07): one consistent UVXY chain. It has two expiries and
  strikes 20, 25 and 30, calls and puts, plus an adjusted `UVXY1` call that
  shares the standard Dec 25 call's terms. It also has a quoted contract
  with no listing (Jan 35 call) and a listed contract with no quote (Dec 35
  put). The stock's latest trade, 23.41, is after the options close. The
  shell's code generator turns these into `fixtures/ipc/chain.json`.

`recorded/` holds real payloads, written only by the M1-10 probe
(`cargo run -p vega-alpaca --example record -- UVXY`, run by the account
owner). Each underlying has `<SYMBOL>_snapshots_<n>.json` and
`<SYMBOL>_contracts_<n>.json` for each page as sent,
`<SYMBOL>_stock_snapshot.json`, and `<SYMBOL>_summary.json` with the counts
the change log records. `account.json` has `id` and `account_number`
replaced. A rerun replaces that underlying's files. The recorder refuses to
write a body that contains either key or anything the scan in
`vega_alpaca::record` flags, and the M1-10 tests scan every file again.

The M10-07 probe (`cargo run -p vega-alpaca --example record_history --
UVXY`, run by the account owner) adds `history_<SYMBOL>_bars_raw_<n>.json`
(daily bars asked for with `adjustment=raw`),
`history_<SYMBOL>_bars_unasked_<n>.json` (the same days with no `adjustment`
parameter), `history_<SYMBOL>_corporate_actions_<n>.json` (the splits),
`history_<SYMBOL>_asset.json` and `history_<SYMBOL>_summary.json`. Each page
is as sent, except that a CUSIP made only of digits would be replaced. The
files recorded on 2026-12-06 are UVXY's bars for 2024 from the IEX feed. A
rerun replaces that symbol's history files and nothing else.

The M1-11 probe (`cargo run -p vega-alpaca --example calendar_order --
--submit`, run by the account owner) adds `order_request.json` (the F4
order sent), `order_replies.json` (every reply: submit, each look, the
cancel) and `order_summary.json` (the verdict, the statuses seen, the quotes
and the limit). Order ids and client order ids are replaced at every depth.

The M4-10 probe (`cargo run -p vega-desktop --example round_trip --
--submit`, run by the account owner) sends F4 through the desktop shell's
own order path and adds `round_trip_request.json` (the body sent),
`round_trip_replies.json` (every call to the order endpoints, request and
reply), `round_trip_events.json` (every trading-stream message) and
`round_trip_summary.json` (the verdict, the events seen, the ticket, its
buying-power estimate and the account's options buying power before and
after). Order ids are replaced as above. Recorded file names that are not
an upper-case ticker are never read as market-data recordings by M1-10.

The M7-07 probe (`cargo run -p vega-alpaca --example paper_fill --
--submit`, run by the account owner in the regular session) buys one call
and a one-wide call spread in the paper account, tries a short call against
the long held, and sells everything again. It adds `paper_fill_calls.json`
(every call to the order, positions, fill-activity and contracts endpoints,
request and reply, by step), `paper_fill_events.json` (every trading-stream
message) and `paper_fill_summary.json` (what each order came to, and each
fill as the stream reported it). Identifiers are replaced by numbered
stand-ins (`id-1`, `exec-1`, `client-1`, `event-1`), the same stand-in for
the same value across all three files, so a leg's order can still be matched
to the update that reports it.

`order_f4.json` (plan unit M4-03) is the `POST /v2/orders` body for F4
reviewed at a 1.14 debit under review id 1, written from Alpaca's documented
order fields and the M1-11 probe's body. M4-10 confirms the names against
recorded replies.

Every identifier in the hand-written files is a placeholder. Never paste a real account
number, key or order id here.
