# Vega — engineering plan

The single source of truth for what is built, what is next, and how each piece is proven. [DESIGN.md](DESIGN.md) says what and why; this file says in what order and how it is verified.

## How to use this file

1. **Start of a session:** read the status board. Take the first unticked unit whose `Needs` are all ticked.
2. **One unit at a time.** A unit is done when every numbered check under it passes inside `cargo xtask verify`. Then tick it on the board with the date.
3. **Checks are the contract.** If a check turns out to be wrong or impossible, change it here in the same commit as the code and add a line to the change log saying why. Never tick a unit with a failing, skipped or weakened check.
4. **New work gets a new unit** (next free ID in its milestone), not a quiet addition to an existing one.
5. **Probes** need credentials, the OS or a human. They record a fact in the change log and never gate another unit's checks.

## Status board

Status lives only here. Order is a valid build order.

**M0 — Skeleton (offline)**
- [x] M0-01 Workspace, toolchain, verify gate — 2026-11-27
- [x] M0-02 Dependency-direction check — 2026-11-27
- [x] M0-03 Domain primitives — 2026-11-27
- [x] M0-04 OCC option symbols — 2026-11-27
- [x] M0-05 Contracts, legs and strategies — 2026-11-27
- [x] M0-06 Quotes and chain snapshots — 2026-11-27
- [x] M0-07 Synthetic fixtures and golden generator — 2026-11-27
- [x] M0-08 Normal distribution, Black-76, Greeks — 2026-11-27
- [x] M0-09 Implied vol (European) — 2026-11-27
- [x] M0-10 Expiry payoff, extrema, breakevens — 2026-11-27
- [x] M0-11 Spot grid and single-expiry risk profile — 2026-11-27
- [x] M0-12 Baseline statistics (L0) — 2026-11-27
- [x] M0-13 Strategy templates — 2026-11-27
- [x] M0-14 `analyze_strategy` use case with fakes — 2026-11-27
- [x] M0-15 Tauri shell and typed IPC — 2026-11-27
- [x] M0-16 Chart renderer — 2026-11-27
- [x] M0-17 Main screen wired to the fixture — 2026-11-27

**M1 — Live data**
- [x] M1-01 Alpaca payload mapping — 2026-11-27
- [x] M1-02 REST client: auth, paging, limits, retries — 2026-11-27
- [x] M1-03 Option quote stream — 2026-11-27
- [x] M1-04 Market state and coalescing — 2026-11-27
- [x] M1-05 Secrets and settings — 2026-11-27
- [x] M1-06 Account balances — 2026-11-27
- [x] M1-07 Live chain and chain drawer — 2026-11-27
- [x] M1-09 Live baseline statistics — 2026-11-27
- [x] M1-08 Snapshot archive — 2026-11-27
- [x] M1-10 Probe: record real payloads — 2026-11-27
- [x] M1-11 Probe: 2:3 calendar order in paper — 2026-11-30
- [x] M1-12 Analyse legs on the live chain — 2026-11-28

**M2 — Multi-expiry**
- [x] M2-01 Rate curve — 2026-11-28
- [x] M2-02 American pricer — 2026-11-28
- [x] M2-03 American implied vol — 2026-11-28
- [x] M2-04 Implied forward and borrow — 2026-11-28
- [x] M2-05 Arbitrage detection and repair — 2026-11-28
- [x] M2-06 eSSVI slice calibration — 2026-11-28
- [x] M2-07 Vol surface and quality gate — 2026-11-28
- [x] M2-08 Vol dynamics — 2026-11-28
- [x] M2-09 Multi-expiry risk profile and IV band — 2026-11-28
- [x] M2-10 Greeks by expiry — 2026-11-28
- [x] M2-11 UI: model controls, band, ghost curve — 2026-11-29
- [x] M2-12 Live analysis on the market's own forwards, surface and American pricer — 2026-11-29

**M3 — Distributions**
- [x] M3-01 Deterministic path engine — 2026-11-29
- [x] M3-02 Distribution interface and L0 — 2026-11-29
- [x] M3-03 L1 market-implied density — 2026-11-29
- [x] M3-04 Split-adjusted underlying history — 2026-11-29
- [x] M3-05 HAR realised-vol forecast — 2026-11-29
- [x] M3-06 L2 filtered historical simulation — 2026-11-29
- [x] M3-07 Price-grid cache — 2026-11-29
- [x] M3-08 Path statistics: POP, EV, CVaR, touch — 2026-11-29
- [x] M3-09 P50 and managed exits — 2026-11-29
- [x] M3-10 Terminal-matched path weights — 2026-11-29
- [x] M3-11 IV history, rank and percentile — 2026-11-29
- [x] M3-12 Scoreboard — 2026-11-29
- [x] M3-13 UI: distribution overlay, comparison, scoreboard — 2026-11-29

**M4 — Trading**
- [x] M4-01 Order typestate and validation — 2026-11-29
- [x] M4-02 Buying-power estimate — 2026-11-29
- [x] M4-03 Alpaca order mapping — 2026-11-29
- [x] M4-04 Order gateway and trade stream — 2026-11-29
- [x] M4-05 Journal and strategy grouping — 2026-11-29
- [x] M4-06 Activity reconciliation — 2026-11-29
- [x] M4-07 P&L — 2026-11-29
- [x] M4-08 Close and roll tickets — 2026-11-29
- [x] M4-09 Review ticket UI and environment guard — 2026-11-29
- [x] M4-10 Probe: paper round trip — 2026-11-30

**M5 — Hedging**
- [x] M5-01 Scenario grid — 2026-11-29
- [x] M5-02 Adjusted delta — 2026-11-29
- [x] M5-03 No-trade band and triggers — 2026-11-29
- [x] M5-04 Adjustment candidates and ranking — 2026-11-29
- [x] M5-05 Policy simulation — 2026-11-29
- [x] M5-06 Lifecycle prompts — 2026-11-29
- [x] M5-07 UI: hedge strip and explorer — 2026-11-29

**M6 — History and reach**
- [x] M6-01 Backtest engine — 2026-11-30
- [x] M6-02 Model-replay source — 2026-11-30
- [x] M6-03 Bar-reconstructed source — 2026-11-30
- [x] M6-04 Journal analytics — 2026-11-30
- [x] M6-05 L3 calibrated and pooled — 2026-11-30
- [x] M6-06 L4 volatility-ETP model — 2026-11-30
- [x] M6-07 Python bindings — 2026-11-30
- [x] M6-08 Probe: macOS build and signing — 2026-11-30

M7 to M11 were drafted on 2026-11-30 from the review of that date (see the change log) and approved by the account owner the same day. Work not yet drafted is listed under "Deferred, to draft later".

**M7 — Trading safety**
- [x] M7-01 Orders only on a live chain, against what the account holds — 2026-11-30
- [x] M7-02 No fill is lost — 2026-11-30
- [x] M7-03 Fresh prices on every ticket — 2026-11-30
- [x] M7-04 One review, one order — 2026-12-01
- [x] M7-05 Loss bound and buying power by expiry — 2026-12-01
- [x] M7-06 Reconciliation arithmetic — 2026-12-01
- [x] M7-07 Probe: a real paper fill — 2026-12-02

**M8 — One live market model**
- [x] M8-01 Rate table — 2026-12-02
- [x] M8-02 ATM IV, IV30 and the L0 vol from the market model — 2026-12-02
- [x] M8-03 Time to expiry to the minute — 2026-12-02
- [x] M8-04 Hedge strip on the market model — 2026-12-02
- [x] M8-05 Refresh and re-analysis — 2026-12-02

**M9 — Strategy builder**
- [x] M9-01 Symbol entry in the symbol bar — 2026-12-02
- [x] M9-02 Templates on any chain — 2026-12-02
- [x] M9-03 Editable legs — 2026-12-02

**M10 — Statistics, positions and settings in the app**
- [x] M10-01 Path statistics in the analysis — 2026-12-02
- [x] M10-02 History port and Alpaca bars — 2026-12-02
- [x] M10-03 Positions, P&L, close and roll — 2026-12-02
- [x] M10-04 Activity polling and expiry-day warnings — 2026-12-02
- [ ] M10-05 Hedge controls
- [x] M10-06 Settings: keys and environment — 2026-12-02
- [ ] M10-07 Probe: bars, corporate actions and asset payloads

**M11 — Model fixes and history**
- [ ] M11-01 eSSVI calendar condition
- [ ] M11-02 American pricer edges and gamma
- [ ] M11-03 Spot-vol response in relative terms
- [ ] M11-04 L2: drift, variance feedback and a guarded HAR
- [ ] M11-05 L4 fit guards and slope drift
- [ ] M11-06 Scoreboard on shared origins, gate with a test
- [ ] M11-07 Backtest exits and settlement
- [ ] M11-08 History view
- [ ] M11-09 L3 and L4 selectable

Parallel tracks: M9 needs only M7-01 and can be pulled ahead of M8. M10-05 waits for M11-03, which needs only M5-02 and can be pulled ahead. Inside M11, units 01 to 07 are independent of each other.

Parallel tracks (M0 to M6): inside M0 the numerics (M0-08, M0-09) are independent of the domain chain (M0-03 → M0-07). M4-01 and M4-02 need only M0 and can be pulled forward.

## Ground rules

### What "deterministic" means

1. **No network.** Adapters are tested against payload files and local mock servers.
2. **No wall clock.** Time enters through the `Clock` port; tests use `FixedClock`. Async timing runs on Tokio's paused clock.
3. **No scheduling dependence.** Random draws are keyed by (seed, path, step), so results are bitwise identical for any thread count.
4. **No judgement.** Every check is an assertion with a stated value and tolerance, a property over generated inputs with a fixed seed and case count, or a byte-for-byte snapshot.
5. **Statistical checks are still deterministic.** They fix the seed and sample size and assert the estimate lies within 4 standard errors of a closed form ("4 SE").

### The gate

| Command | Runs |
|---|---|
| `cargo xtask verify` | `fmt --check`, `clippy -D warnings`, `cargo test --workspace`, `check-deps`, bindings-current check, UI typecheck and Vitest |
| `cargo xtask verify --full` | The above, plus golden regeneration diff and performance budgets |
| `cargo xtask unit M0-08` | Only the checks of one unit |

Every check is a test whose name starts with its unit ID (`m0_08_…` in Rust, `M0-16 …` in Vitest), which is what makes `xtask unit` possible and keeps this file and the test suite traceable to each other.

### Conventions

- **Time:** ACT/365 fixed. Expiry is 16:00 America/New_York. Year fraction = whole minutes from the chain's as-of instant to that moment, on New York's wall clock, / 525,600 (M8-03). From 16:00 New York that is exactly calendar days / 365, which is what every fixture measures. A horizon on a later date is that date's close; today's is the as-of instant.
- **Units:** delta in shares; gamma in shares per $1; vega in $ per vol point; theta in $ per calendar day; contract multiplier 100.
- **Money:** `Decimal` at the boundaries, `f64` inside numerics.
- **Tolerances:** written as (±x) absolute unless stated. "Exact" means `Decimal` equality or bitwise `f64` equality.
- **Anchors:** numbers quoted in this file were computed independently of the Rust code (stdlib Python, 27 Nov 2026) and rounded. Full-precision values live in `fixtures/goldens/`. A check passes only if both agree.
- **Goldens:** produced by `tools/goldens` with pinned dependencies. American-option goldens come from QuantLib, so the Rust pricer is checked against an implementation it shares no code with.

### Repository layout

```
Cargo.toml                  workspace
rust-toolchain.toml         pinned
crates/
  vega-domain/              types and invariants
  vega-quant/               pure numerics
  vega-analytics/           position-level analysis
  vega-app/                 use cases and ports
  vega-alpaca/              Alpaca adapter
  vega-testkit/             fixture loaders and fakes (dev-dependency only)
apps/desktop/
  src-tauri/                vega-desktop: shell, IPC, store
  ui/                       React + TypeScript
fixtures/
  chains/                   synthetic and recorded chains
  goldens/                  generated reference values
  alpaca/                   payload files
tools/goldens/              Python generator
xtask/                      verify, unit, check-deps, goldens
docs/                       DESIGN.md, PLAN.md
```

### Working defaults for open decisions

DESIGN.md §14 lists six decisions. The stack is confirmed. The rest proceed on these defaults until changed here:

| Decision | Default | First unit affected |
|---|---|---|
| Option history | Alpaca only, behind the `History` port | M3-11 |
| VIX term structure | ETF price-ratio proxy | M6-06 |
| Risk-free curve | Hand-maintained config table | M2-01 |
| Default stats panel | POP, P50, EV, CVaR, max profit and loss, breakevens, debit, buying power, Greeks; the rest behind a details toggle | M0-17 |
| More than four legs | Sequenced orders with a warning | M4-01 |

## Shared fixtures

Units refer to these by name.

### F1 — iron condor

Underlying `TEST`, spot 100, r = 0, q = 0, flat σ = 0.20. As-of 2026-11-18, expiry 2026-12-18 (30 days). Chain strikes 80 to 120 step 1.

Legs: +1 put 90, −1 put 95, −1 call 105, +1 call 110. Entry credit set to 1.50 per share.

| Quantity | Value |
|---|---|
| Max profit / max loss | +$150.00 / −$350.00 |
| Breakevens | 93.50, 106.50 |
| POP (L0) | 0.743703 |
| 15.87th / 50th / 84.13th percentile | 94.2724 / 99.8358 / 105.7275 |
| Model credit per share | 1.020576 |
| P&L today at spot | +$47.9424 |
| Delta / gamma / vega / theta | −0.7360 sh / −6.4534 sh per $ / −$10.6084 per pt / +$3.5361 per day |

### F2 — long straddle

Same market as F1. Legs: +1 call 100, +1 put 100. Entry debit set to 8.00 per share (model value is 4.574301).

| Quantity | Value |
|---|---|
| Max profit / max loss | Unbounded / −$800.00 |
| Breakevens | 92.00, 108.00 |
| POP (L0) | 0.162204 |

### F3 — synthetic UVXY chain

Spot 23.41, r = 0.04, q = 0, flat σ = 1.00. As-of 2026-11-27 16:00 ET. Expiries 2026-12-18 (21 days) and 2027-01-15 (49 days). Strikes 10 to 50 step 1, calls and puts: 164 contracts.

Mids are European Black-Scholes values. Bid and ask are mid ∓ max(0.01, 2% of mid), with bid floored at 0. All prices rounded to 6 decimals.

| Quantity | Value |
|---|---|
| Forward, Dec / Jan | 23.463937 / 23.536047 |
| Dec 25 call mid / bid / ask | 1.621428 / 1.588999 / 1.653857 |
| Jan 30 call mid / bid / ask | 1.460465 / 1.431256 / 1.489674 |
| Dec ATM strike | 23 |
| ATM straddle / first strangle / second strangle | 4.440626 / 3.514855 / 2.730923 |
| Expected move (0.6 / 0.3 / 0.1 weights) | 3.991924 |
| 15.87th / 84.13th percentile at Dec expiry | 17.9364 / 28.9787 |

### F4 — UVXY calendar back ratio

On F3: −2 × Dec-18 25 call, +3 × Jan-15 30 call. Entry is the unrounded model value on F3's parameters (Dec 25 call 1.6214279467, Jan 30 call 1.4604645261), so the net debit is $113.853769. Every anchor below uses that debit and Black-76 pricing.

P&L at the front expiry (Jan leg has 28 days left), sticky strike:

| Spot | σ = 1.00 | σ = 0.85 | σ = 1.15 |
|---|---|---|---|
| 15 | −110.2617 | −113.1307 | −103.0906 |
| 20 | −48.0498 | −83.1290 | +0.1159 |
| 23.41 | +111.9963 | +29.5577 | +204.6315 |
| 25 | +238.9385 | +133.5114 | +351.0241 |
| 30 | −110.2394 | −257.9487 | +37.0484 |
| 33 | −146.3314 | −290.1824 | −0.0915 |
| 40 | +129.9830 | +40.6176 | +235.3944 |
| 50 | +953.2761 | +927.6558 | +996.1487 |

| Quantity | Value |
|---|---|
| Breakevens, σ = 1.00 | 21.3700, 27.7409, 37.7674 |
| Breakevens, σ = 0.85 | 22.8101, 26.1927, 39.4366 |
| Breakevens, σ = 1.15 | 19.9971, 32.2006, 33.0220 |
| Valley, σ = 1.00 | −148.2773 at 32.4296 |
| Valley, σ = 0.85 | −294.7306 at 32.1953 |
| Valley, σ = 1.15 | −0.8857 at 32.6093 |
| P&L as spot → 0 | −113.8538 (the debit) |
| Max profit | Unbounded (net call quantity +1) |
| Max loss | Base −148.28; `ModelDependent { low: −294.73, high: −113.85 }` |
| POP (L0) at front expiry | 0.417330 |
| P&L today at 23.41 / 30 / 40 | 0 / +37.9578 / +361.0939 |
| Delta / gamma / theta today | +6.2642 sh / −1.6215 sh per $ / +$1.2137 per day |
| Vega per pt, Dec / Jan / net | −4.4338 / +9.1525 / +4.7187 |
| Tenor-weighted vega, √(30/days) | +1.8621 |

Note on max loss at σ = 1.15: the valley barely dips below zero, so the worst outcome is the debit lost as spot → 0. The check on `ModelDependent.high` exists to catch code that only looks at the valley.

Because q = 0, an American call equals its European value, so every F4 anchor holds for both pricers.

---

## M0 — Skeleton (offline)

Ends with: the app opens offline, loads a fixture chain, and draws a correct risk profile with baseline statistics for any single-expiry strategy.

### M0-01 Workspace, toolchain, verify gate
`workspace` · Needs: —

Build: Cargo workspace with the six crates and `xtask`; pinned toolchain; `.gitignore` covering `target/`, `node_modules/`, `.env`, `*.sqlite`; `xtask verify` and `xtask unit`; `CLAUDE.md` holding the commands and a pointer to this file; CI running `verify` on Windows and macOS.

1. `cargo xtask verify` exits 0 on a clean checkout.
2. `git check-ignore .env` exits 0.
3. `cargo xtask unit M0-01` runs at least one test and exits 0; `cargo xtask unit M9-99` exits non-zero with "no checks found".

### M0-02 Dependency-direction check
`xtask` · Needs: M0-01

Build: `xtask check-deps` compares workspace edges from `cargo metadata` with the allow-list in DESIGN.md §4, and bans `tokio`, `reqwest`, `tauri` and `rusqlite` in `vega-domain`, `vega-quant` and `vega-analytics`.

1. The real workspace passes.
2. Synthetic metadata with `vega-domain → vega-alpaca` fails and the message names that edge.
3. Synthetic metadata with `vega-quant → tokio` fails.
4. Synthetic metadata containing every allowed edge passes.
5. `vega-testkit` as a normal (non-dev) dependency of any crate fails.

### M0-03 Domain primitives
`vega-domain` · Needs: M0-01

Build: `Symbol`, `Expiry`, `Strike`, `Right`, `ExerciseStyle`, `Quantity`, `Price`, `Money`, `Multiplier`, `Stat<T>`.

1. `Symbol::parse` accepts `UVXY`, `BRK.B`, `UVXY1`; normalises `uvxy` to `UVXY`; rejects `""`, `TOOLONG7`, `UV XY`, `1ABC` with `InvalidSymbol`.
2. `Quantity::new(0)` is `Err(ZeroQuantity)`. `new(-2)` is short with `abs() == 2`. `new(3)` is long.
3. `Strike::parse("25") == Strike::parse("25.000")`. `"0"`, `"-1"`, `"25.0001"` are rejected.
4. `Money`: 0.10 + 0.20 == 0.30 exactly. Price 1.15 × multiplier 100 × quantity 2 == 230.00.
5. Expiry 2026-12-18 is 21 days from 2026-11-27; 2027-01-15 is 49. Year fraction is exactly `21.0 / 365.0`.
6. `Stat::Unavailable(reason)` serialises with its reason and never as a number.

### M0-04 OCC option symbols
`vega-domain` · Needs: M0-03

Build: parse and format, reading from the right (last 15 characters are date, right and strike).

1. `UVXY261218C00025000` ↔ root `UVXY`, 2026-12-18, call, 25.000. Round-trips.
2. `SPY270115P00412500` → put, 2027-01-15, strike 412.500.
3. `UVXY1261218C00025000` → root `UVXY1`, `is_adjusted_root() == true`.
4. Errors: `UVXY261218X00025000` → `BadRight`; `UVXY261318C00025000` → `BadDate`; `UVXY261218C0002500` → `BadLength`; `UVXY261218C00000000` → `ZeroStrike`.
5. Property: `parse(format(x)) == x` for generated roots, dates 2000–2099, both rights, strikes on a 0.001 grid below 100,000.

### M0-05 Contracts, legs and strategies
`vega-domain` · Needs: M0-04

Build: `Contract` (with `Deliverable`), `Instrument`, `Leg`, `Strategy`.

1. F4's legs build; `units() == 1`; `ratio() == [−2, +3]`.
2. Quantities [−4, +6] give `units() == 2` and the same ratio.
3. [+1 Dec 25 call, −1 Dec 25 call] → `Err(Empty)`. An empty list → `Err(Empty)`.
4. [+1 Dec 25 call, +2 Dec 25 call] → one leg of +3.
5. Legs on `UVXY` and `TEST` → `Err(MixedUnderlying)`.
6. Upside slope in $ per $1: F4 = +100, F1 = 0, covered call (+100 shares, −1 call) = 0, F2 = +100.
7. A contract with a non-standard deliverable reports `is_standard() == false`.
8. Property: every strategy that constructs has at least one leg, one underlying, unique contracts and no zero quantity.

### M0-06 Quotes and chain snapshots
`vega-domain` · Needs: M0-05

Build: `Quote`, `QuoteQuality`, `ChainSnapshot` (struct-of-arrays per expiry, immutable, timestamped).

1. Quote (1.50, 1.70) is `TwoSided` with `mid() == 1.60` exactly.
2. (1.00, 0.90) → `Crossed`; (0, 0.05) → `OneSided`; (0, 0) → `Empty`; a negative price → `Err`.
3. With a 30-second threshold, a quote stamped 16:00:00 is `TwoSided` at as-of 16:00:30 and `Stale` at 16:00:31.
4. `mark()` is `Stat::Value(mid)` only for `TwoSided`; otherwise `Unavailable` with the quality as reason.
5. Construction rejects duplicate (expiry, strike, right) and stores strikes ascending whatever the input order.
6. Lookup finds each of F3's 164 contracts; a missing one returns `None`.

### M0-07 Synthetic fixtures and golden generator
`tools/goldens`, `vega-testkit`, `xtask` · Needs: M0-06

Build: generator for the F1/F2 chain, F3, and closed-form goldens; `xtask goldens --check`; Rust loaders in `vega-testkit`.

1. Running the generator twice produces byte-identical files.
2. `goldens --check` passes on the committed files and fails when one digit of a copy is altered.
3. F3 loads into a `ChainSnapshot` with 164 contracts and as-of 2026-11-27 16:00 ET.
4. Dec 25 call mid/bid/ask and Jan 30 call mid/bid/ask equal the F3 table exactly.
5. Every contract with mid ≤ 0.01 has bid 0 and loads as `OneSided`.

### M0-08 Normal distribution, Black-76, Greeks
`vega-quant` · Needs: M0-01

1. `norm_cdf(0) == 0.5`; `norm_cdf(1.96) = 0.9750021048517796`; `norm_cdf(−1) = 0.15865525393145713`; `norm_pdf(0) = 0.3989422804014327` (±1e-14).
2. `norm_inv_cdf(norm_cdf(x)) = x` (±1e-9) for x from −5 to 5 in steps of 0.25.
3. S 100, K 100, r 0.05, q 0, σ 0.2, T 1 (±1e-10): call 10.450583572186; put 5.573526022257; call delta 0.636830651176; put delta −0.363169348824; gamma 0.018762017346; vega 37.524034691694 per 1.00 vol; call theta −6.414027546438 per year; put theta −1.657880423935; call rho 53.232481545376; put rho −41.890460904695.
4. Property, put-call parity: |C − P − DF·(F − K)| < 1e-10·max(1, F) for σ in [0.01, 5], T in [1/365, 3], K/F in [0.2, 5].
5. Property, bounds and shape: max(DF·(F − K), 0) ≤ C ≤ DF·F; C is non-increasing and convex across a strike ladder.
6. Analytic Greeks match central finite differences: delta, vega, theta within 1e-6 relative; gamma within 1e-5.
7. Edges: T = 0 returns intrinsic; σ = 0 returns discounted intrinsic on the forward; K/F of 0.001 and 1000 return finite values.

### M0-09 Implied vol (European)
`vega-quant` · Needs: M0-08, M0-07

1. Round trip over σ ∈ {0.05, 0.2, 1, 3} × K/F ∈ {0.5, 0.8, 1, 1.25, 2} × T ∈ {1/365, 30/365, 1}: repriced value within 1e-12·F of the input wherever time value ≥ 1e-10·F; recovered σ within 1e-8 wherever vega ≥ 1e-4·F.
2. Price below intrinsic → `Err(BelowIntrinsic)`. Call price ≥ DF·F → `Err(AboveUpperBound)`.
3. No solve uses more than 64 pricer evaluations (counted in the test).
4. Every `TwoSided` F3 quote with vega ≥ 0.05 inverts to 1.00 (±1e-4).

### M0-10 Expiry payoff, extrema, breakevens
`vega-analytics` · Needs: M0-05

Build: exact piecewise-linear payoff for single-expiry strategies, in `Decimal`. Extrema come from the payoff at 0, at each strike, and the upside slope.

1. F1 → max profit `Bounded(150.00)`, max loss `Bounded(−350.00)`, breakevens [93.50, 106.50].
2. F2 → max profit `Unbounded`, max loss `Bounded(−800.00)`, breakevens [92.00, 108.00].
3. Short straddle (−1 call 100, −1 put 100, credit 8.00) → max profit `Bounded(800.00)`, max loss `Unbounded`.
4. Call back ratio in one expiry (−1 call 100, +2 call 110, credit 0.50) → max loss `Bounded(−950.00)` at 110, max profit `Unbounded`, breakevens [100.50, 119.50].
5. Long put (strike 50, debit 2.00) → max profit `Bounded(4800.00)` at 0, max loss `Bounded(−200.00)`, breakeven [48.00].
6. Covered call (+100 shares at 50.00, −1 call 55, credit 1.00) → max profit `Bounded(600.00)`, max loss `Bounded(−4900.00)`, breakeven [49.00].
7. F4 → `Err(MultipleExpiries)`. This function refuses rather than guesses.
8. Property: over generated strategies, a dense grid never exceeds the reported bounds and the payoff at each reported breakeven is 0.

### M0-11 Spot grid and single-expiry risk profile
`vega-analytics` · Needs: M0-08, M0-10

Build: log-spaced grid with strikes inserted; P&L curves at any horizon up to expiry with a flat vol and the `Pricer` trait.

1. Grid for spot 100, σ 0.20, T 30/365, 301 points, ±3.5σ: first 81.8171, last 122.2238 (±1e-4); middle point exactly 100; strictly increasing.
2. F1's grid has 305 points and contains 90, 95, 105 and 110 exactly. F2's has 301 (its strike is the middle point).
3. At horizon = expiry the curve equals M0-10's payoff at every grid point (±1e-9).
4. F1 at horizon 0 gives +47.9424 at spot (±1e-4). With entry set to the model price it gives 0 (±1e-9).
5. F2 curves at horizons 0, 15, 29 and 30 days equal the goldens (±1e-9), and their maximum distance from the expiry payoff shrinks at each step.
6. Breakevens located on the horizon = expiry curve agree with M0-10 (±1e-6).

### M0-12 Baseline statistics (L0)
`vega-analytics` · Needs: M0-11, M0-07

Build: closed-form lognormal POP from breakevens, percentile lines, expected move, position Greeks.

1. POP: F1 = 0.743703, F2 = 0.162204 (±1e-6).
2. F1 percentile lines 94.2724 and 105.7275; median 99.8358 (±1e-4).
3. F1 Greeks equal the F1 table (±1e-4).
4. F3 Dec expected move = 3.991924 (±1e-5) with ATM strike 23; percentile lines 17.9364 and 28.9787 (±1e-4).
5. POP uses no sampling: two calls return bitwise-equal results.
6. A chain with no `TwoSided` quote at the ATM strike gives expected move `Unavailable(NoAtmQuote)`.

### M0-13 Strategy templates
`vega-analytics` · Needs: M0-06, M0-07

Build: `IronCondor`, `Straddle`, `Strangle`, `Vertical`, `Calendar`, `CalendarBackRatio`, each a pure function of chain and parameters.

1. `IronCondor { 90, 95, 105, 110 }` on the TEST chain equals F1's legs.
2. `Straddle { 100 }` equals F2's legs.
3. `CalendarBackRatio { short: (Dec-18, 25, ×2), long: (Jan-15, 30, ×3) }` on F3 equals F4's legs.
4. A strike not in the chain → `Err(NoSuchContract { expiry, strike, right })`.
5. Long put strike ≥ short put strike → `Err(InvalidWings)`.
6. Back ratio with long expiry ≤ short expiry → `Err(ExpiryOrder)`.
7. Property: every template output satisfies the `Strategy` invariants.

### M0-14 `analyze_strategy` use case with fakes
`vega-app`, `vega-testkit` · Needs: M0-12, M0-13

Build: port traits, `FakeChainSource`, `FixedClock`, the `Analysis` DTO with `ModelAssumptions`, request generations.

1. `analyze_strategy(F1)` through the fakes returns the M0-10, M0-11 and M0-12 values unchanged.
2. Assumptions are { distribution L0, vol dynamics sticky strike, pricer Black-76, as-of = fixture timestamp }.
3. Two runs serialise to identical bytes.
4. Request A is held on a test barrier, request B is issued, A is released: A resolves `Superseded`, B resolves `Ok`, exactly one result is published.
5. A failing chain source yields `AppError::Data` carrying the port's message; nothing panics.

### M0-15 Tauri shell and typed IPC
`vega-desktop`, `apps/desktop/ui` · Needs: M0-14

Build: Tauri app, commands `load_fixture` and `analyze`, generated TypeScript bindings, binary curve payloads, Vite + React scaffold.

1. Command handlers called directly (no window) return M0-14's results.
2. Regenerating `bindings.ts` produces no diff.
3. Rust encodes F1's curves to a committed `.bin`; a Vitest test decodes it into `Float64Array`s equal element for element to the JSON golden.
4. `cargo build -p vega-desktop` and the UI typecheck succeed inside `verify`.

### M0-16 Chart renderer
`apps/desktop/ui` · Needs: M0-15

Build: pure `renderChart(ctx, model, viewport)` with layers for grid, zero line, distribution, expected move, percentile lines, spot, band, horizon curve, today curve, breakevens and crosshair.

1. X scale, domain [10, 50] to range [40, 440]: 25 ↦ 190 and 190 ↦ 25 exactly.
2. Y scale, domain [−500, 1000] to range [280, 40]: 0 ↦ 200 exactly.
3. Rendering F1's `Analysis` at 880 × 560, device pixel ratio 1, into a recording context yields a draw-call list identical to the committed snapshot.
4. Breakeven markers are drawn at x = scale(93.50) and scale(106.50), y = scale(0).
5. Hit test at x = scale(100) returns the grid index of spot and both curves' values there.
6. Device pixel ratio 2 doubles the backing store and leaves the logical draw calls unchanged.
7. Over 200 seeded synthetic analyses, including unbounded ones, every numeric draw argument is finite.

### M0-17 Main screen wired to the fixture
`apps/desktop/ui` · Needs: M0-15, M0-16

Build: symbol bar, strategy bar with template picker and leg chips, chart, stats column, date control. IPC mocked with fixture results in tests.

1. Choosing the iron condor template renders four leg chips; the stats column reads "74.4%", "+$150.00", "−$350.00" and "93.50 · 106.50".
2. F2 shows max profit as "Unlimited".
3. Moving the date control from 0 to 30 issues `analyze` calls with those horizons; a stale response that resolves late is not rendered.
4. Hovering a statistic shows its definition, and the text equals the string in the generated bindings.
5. `verify --full`: `analyze(F1)` median under 2 ms and an 8-leg single-expiry strategy under 16 ms, release build, reference machine.
6. Probe: the packaged dev app opens and shows F1.

---

## M1 — Live data

Ends with: a live chain from Alpaca on screen, streaming quotes for the legs in view, balances in the top bar, and the snapshot archive recording.

### M1-01 Alpaca payload mapping
`vega-alpaca` · Needs: M0-06

Build: DTOs for option snapshots, contracts with deliverables, and account; mapping into domain types. Payload files are hand-written from the documented schema until M1-10 replaces them.

1. A snapshots page with three contracts maps to three quotes with exact decimals.
2. A snapshot lacking `greeks` and `impliedVolatility` maps with both `None`.
3. Bid price 0 → `OneSided`; bid above ask → `Crossed`.
4. A contract whose deliverable is not 100 shares of the underlying maps to `Deliverable::NonStandard`. `size` is never read as the multiplier.
5. Unknown fields are ignored. A missing required field yields `MappingError { field }` naming it.
6. An unparseable option symbol is skipped and counted in `MappingReport.skipped`.

### M1-02 REST client: auth, paging, limits, retries
`vega-alpaca` · Needs: M1-01

Checks run against a local mock server on Tokio's paused clock.

1. Three pages linked by `next_page_token` → exactly three requests, results in order, each later request carrying the previous token.
2. Both auth headers are on every request.
3. `429` then `200` → one retry after the backoff interval, two requests in total. Five `500`s → `Err(Upstream)` and no sixth request.
4. Limiter at 200 per minute: 250 calls queued at t = 0 → 200 complete in the first virtual minute, 50 in the second.
5. `Debug` output of the client and all captured logs contain neither test key.
6. The chain request carries `feed=opra` and `limit=1000`.

### M1-03 Option quote stream
`vega-alpaca` · Needs: M1-01

Checks run against a local mock websocket server.

1. The client authenticates, then subscribes, sending msgpack frames only.
2. Three scripted quote frames → three `QuoteUpdate`s with exact values, in order.
3. Server drops the socket → the client reconnects after the backoff and resubscribes to the same symbol set.
4. Asked for 1,001 contracts, the policy keeps all strategy legs plus the strikes nearest the forward up to 1,000; the selection is identical on every run.
5. An authentication error surfaces as a typed error and stops reconnecting.
6. A malformed frame is counted and skipped; the stream continues.

### M1-04 Market state and coalescing
`vega-app` · Needs: M0-14

1. 1,000 updates over 50 contracts inside 100 ms of virtual time → exactly one snapshot, holding the last update for each contract.
2. No updates → no snapshot.
3. Updates for contracts outside the chain are dropped and counted.
4. A snapshot already handed out does not change when later updates arrive.
5. An update older than the stored one is ignored.

### M1-05 Secrets and settings
`vega-app`, `vega-desktop` · Needs: M0-15

1. `SecretStore` fake: set, get and delete round-trip; a missing key returns `None`.
2. `Credentials` prints as `***` under `Debug` and `Display`, and cannot be serialised (compile-fail test).
3. Default environment is `Paper`. Trading host is `paper-api.alpaca.markets` for paper and `api.alpaca.markets` for live.
4. `.env` loading exists only in debug builds.
5. Probe: the keyring adapter stores and reads a dummy value on Windows.

### M1-06 Account balances
`vega-alpaca`, `apps/desktop/ui` · Needs: M1-02

1. Equity "48210.55" and last equity "48026.30" map to day P&L 184.25 exactly, with cash and buying power as given.
2. Missing `options_buying_power` → `Stat::Unavailable`.
3. The top bar renders "Net liq $48,210.55", "Day +$184.25" and the badge "Paper".

### M1-07 Live chain and chain drawer
`vega-app`, `vega-alpaca`, `apps/desktop/ui` · Needs: M1-02, M1-04, M0-17

1. `load_chain` returns expiries ascending and strikes ascending within each.
2. Non-standard contracts are excluded by default and returned flagged when asked for.
3. A refresh merges a new snapshot without reordering and removes contracts that have disappeared.
4. A 2,000-row chain renders fewer than 100 row elements.
5. Clicking an ask adds a long leg; clicking a bid adds a short leg.
6. Spot is the latest trade from `GET /v2/stocks/{symbol}/snapshot`. Option snapshots join listed contracts on the OCC symbol, and the contracts request covers exactly the expiries the snapshots returned.

### M1-08 Snapshot archive
`vega-desktop` · Needs: M0-15, M0-07, M1-09

Checks run on a temporary SQLite file.

1. Migrations on an empty file reach the current schema version; a second run changes nothing.
2. Archive F3 and read it back: decimals equal, floats bitwise equal.
3. Archiving the same (underlying, as-of) twice leaves row counts unchanged.
4. `atm_iv_series` returns one value per archived day, ascending.
5. With `FixedClock` stepped across Friday to Tuesday, archive jobs run on Friday, Monday and Tuesday only.
6. A write that fails midway leaves the database as it was.

### M1-09 Live baseline statistics
`vega-analytics` · Needs: M0-12, M1-07

1. F3 Dec ATM IV, interpolated in strike at the forward, is 1.0000 (±1e-5).
2. 30-day constant-maturity IV, interpolated in total variance: F3 gives 1.0000; Dec 1.00 with Jan 0.80 gives 0.900555 (±1e-6).
3. Expected move through the live path equals M0-12's value for F3.
4. No `TwoSided` ATM quote → `Unavailable(NoAtmQuote)`.

### M1-10 Probe: record real payloads
`vega-alpaca` example · Needs: M1-02, M1-05

Build: `cargo run -p vega-alpaca --example record -- UVXY`, run by the account owner with keys in the environment. Saves chain, contracts and account payloads under `fixtures/alpaca/recorded/` with identifiers redacted.

1. M1-01's mapping tests pass against the recorded files.
2. A test scans recorded files for key and account-number patterns and finds none.
3. Change log records: contracts returned, how many lacked vendor greeks, how many were non-standard.

### M1-11 Probe: 2:3 calendar order in paper
`vega-alpaca` example · Needs: M1-10

Build: example that submits an F4-shaped multi-leg limit order far from the market in the paper account, records the response, and cancels it. Run by the account owner.

1. Change log records accepted or rejected, with the payload saved to `fixtures/alpaca/recorded/`.
2. If rejected, a unit "M4-11 Sequenced multi-order entry" is added to the board before M4 starts.

### M1-12 Analyse legs on the live chain
`vega-desktop`, `apps/desktop/ui` · Needs: M1-07, M1-09

Build: `analyze` takes explicit legs and a source (a fixture, or a live underlying) in place of a fixture preset, so legs added from the chain drawer are analysed on the held live chain. A live analysis takes its vol from M1-09's ATM IV.

1. Legs added in the chain drawer reach `analyze` as OCC symbols with signed quantities, entered at mid, and the result is analysed on the chain last loaded for that underlying.
2. A live analysis's assumptions carry the chain's as-of time and the vol M1-09 derives from it.
3. A leg on an adjusted series, or on a contract missing from the held chain, is refused with its reason before any analysis.
4. M0-17's checks still pass for the fixture presets.

---

## M2 — Multi-expiry

Ends with: F4 drawn correctly, with an American pricer, implied forwards, our own vol surface, switchable vol dynamics and the IV band.

### M2-01 Rate curve
`vega-quant` · Needs: M0-08

Build: `RateCurve` from a table of (tenor days, continuously compounded rate); linear in rate, flat beyond the ends.

1. Table {30: 0.040, 90: 0.042}: rate(30) = 0.040, rate(60) = 0.041, rate(10) = 0.040, rate(365) = 0.042 (±1e-15).
2. discount(60) = 0.993282934988 (±1e-12).
3. An empty table and a duplicate tenor are errors; unsorted input is sorted.

### M2-02 American pricer
`vega-quant` · Needs: M0-08, M0-07

Build: Leisen–Reimer binomial tree with continuous carry, behind `Pricer`. QuantLib goldens on a 60-case grid.

1. Put, S 100, K 100, r 0.05, q 0, σ 0.2, T 1: 6.0905 (±0.002) at 201 steps.
2. Calls with q = 0 equal Black-Scholes: Dec 25 call 1.621428 and Jan 30 call 1.460465 on F3 (±5e-4).
3. Call with borrow, S 23.41, K 20, r 0.04, q 0.30, σ 1.0, T 49/365: 4.7101 (±0.003), above the European 4.5450.
4. Properties: American ≥ European; American ≥ intrinsic; puts non-decreasing and calls non-increasing in strike; value non-decreasing in σ.
5. Against the QuantLib grid: maximum error below 2e-3 at 201 steps and below 5e-4 at 801, per 100 of spot.
6. `verify --full`: 1,200 valuations at 201 steps in under 16 ms.

### M2-03 American implied vol
`vega-quant` · Needs: M2-02

1. Round trip on the QuantLib grid: recovered σ within 1e-5 wherever vega ≥ 0.05.
2. A put priced at intrinsic → `Err(NoTimeValue)`.
3. F3's `TwoSided` calls with vega ≥ 0.5 invert to 1.00 (±1e-3): with q = 0 an American call is European. F3's put mids are European values, so each inverts below 1.00: at the implied σ the American value equals the mid, and the shortfall grows with strike as the early-exercise premium does. A put mid below intrinsic is `Err(BelowIntrinsic)`.

### M2-04 Implied forward and borrow
`vega-analytics` · Needs: M2-03, M2-01

Build: per expiry, solve the carry from near-the-money put-call pairs with the American pricer; robust to outliers.

1. Synthetic American chain built with r 0.04, q 0.30, σ 1.0 → recovered q within 0.005 and forward within 0.1%.
2. F3 → q within 0.005 of 0; forwards 23.4639 and 23.5360 (±0.01).
3. One pair corrupted by +0.50 → the same tolerances still hold.
4. Fewer than three usable pairs → `Unavailable(TooFewPairs)`, and the fallback forward spot·e^(rT) is flagged `assumed`.

### M2-05 Arbitrage detection and repair
`vega-quant` · Needs: M0-06

Build: detector for vertical, butterfly and calendar violations; linear-programming repair constrained to each quote's bid-ask.

1. F3 mids: no violations, and repair changes nothing (maximum change below 1e-12).
2. Raise the Dec 30 call mid by 0.20 with its band widened to ±0.25: every reported violation involves strike 30 and none involves any other strike alone.
3. After repair all constraints hold (±1e-9), every price lies inside its band, and total absolute adjustment equals the LP optimum in the golden (±1e-6).
4. Bands too tight for any feasible point → `Infeasible` listing the constraints, inputs returned untouched.
5. Jan total variance set below Dec at one moneyness → reported as a calendar violation.

### M2-06 eSSVI slice calibration
`vega-quant` · Needs: M2-04, M2-05

Build: anchored slice-by-slice calibration after Corbetta et al. (2019), fitting to bid-ask bands.

1. Noise-free data from known parameters for two expiries → parameters recovered (±1e-6).
2. Fitted slices pass the butterfly condition on log-moneyness −1.5 to 1.5 in steps of 0.01, and do not cross.
3. Seeded noise inside the bands → fitted vol inside the band at 95% of strikes or more, and RMSE under the golden threshold.
4. F3 → fitted vol 1.00 (±1e-4) at every strike with vega ≥ 0.5.
5. Each slice uses one-dimensional bracketed solves only, with at most 200 objective evaluations.
6. A W-shaped fixture (two-lognormal mixture) → `FitQuality::Rejected { rmse, threshold }`.

### M2-07 Vol surface and quality gate
`vega-quant` · Needs: M2-06

1. At calibrated nodes the surface equals the slice formula (±1e-12).
2. Between expiries, total variance is linear at fixed log-moneyness: the M1-09 case returns 0.900555.
3. A rejected slice uses interpolated quotes, and `quality(expiry) == Fallback`.
4. Outside the quoted strike range the result is flagged `extrapolated`.
5. F3 → 1.00 everywhere (±1e-4).

### M2-08 Vol dynamics
`vega-analytics` · Needs: M2-07

Test surface A: ATM 1.00 at spot 23.41 for all tenors, skew σ(K) = 1.00 + 0.20·ln(K / spot).
Test surface B: ATM 1.10 at 21 days, 0.95 at 49 days.

1. Sticky strike on A: vol of strike 30 is 1.049607 at any spot and date (±1e-6).
2. Sticky moneyness on A: at spot 26, vol of strike 30 is 1.028620 (±1e-6).
3. Spot-vol beta with β(τ) = 0.9·√(30/τ) on A: at spot 26 the ATM shift is +0.097755 for 28 days and +0.073896 for 49 days (±1e-6).
4. Term roll on B: at a 21-day horizon the Jan leg (28 days left) takes vol 1.037048 (±1e-6).
5. Manual +5 points on Jan: Jan vols rise by 0.05, Dec unchanged.
6. Every implementation returns a finite vol ≥ 0.01 for spot from 1 to 200; values floored at 0.01 are flagged.

### M2-09 Multi-expiry risk profile and IV band
`vega-analytics` · Needs: M2-08, M0-11

1. F4 front-expiry P&L at the eight spots, σ = 1.00 column (±1e-4 with Black-76). The tree pricer agrees within $0.05 on P&L and 0.005 on breakevens.
2. Breakevens 21.3700, 27.7409, 37.7674 (±1e-3).
3. Max profit `Unbounded`. Changing the long quantity to +2 makes it bounded.
4. Max loss: base −148.2773 at 32.4296; `ModelDependent { low: −294.7306, high: −113.8538 }` for a ±15 point band (±1e-3).
5. Band columns at every table spot (±1e-4 with Black-76).
6. Band breakevens equal the F4 table (±1e-3).
7. Today curve: 0 at spot, +37.9578 at 30, +361.0939 at 40 (±1e-4).
8. A horizon after the first expiry → `Err(HorizonPastFirstExpiry)`.
9. `roll_forward` at Dec-18: spot 27 leaves +3 Jan 30 calls and −200 shares with $5,000 received; spot 24 leaves the calls only.

### M2-10 Greeks by expiry
`vega-analytics` · Needs: M2-09

1. F4 delta, gamma, theta, per-expiry vega, net vega and tenor-weighted vega equal the F4 table (±1e-4).
2. Bucket values sum to the net (±1e-12).
3. Net delta equals the slope of the today curve at spot by central difference (±1e-4).

### M2-11 UI: model controls, band, ghost curve
`apps/desktop/ui` · Needs: M2-09, M2-10, M0-17

1. Changing the vol-dynamics control issues `analyze` with that model.
2. The band layer's draw calls for F4 equal the committed snapshot.
3. Max loss reads "−$148.28" with the sub-line "−$294.73 to −$113.85 across IV scenarios".
4. The Greeks table has rows for Dec, Jan and net.
5. The ghost curve is drawn while a what-if is active and absent otherwise.

### M2-12 Live analysis on the market's own forwards, surface and American pricer
`vega-app`, `vega-desktop`, `apps/desktop/ui` · Needs: M2-03, M2-04, M2-07, M2-11

Build: a market model built once per loaded chain: each expiry's implied forward and carry (M2-04); our own implied vols from fresh two-sided out-of-the-money quotes with the American solver (M2-03); the gated eSSVI surface over them (M2-07). Live analyses, single- or multi-expiry, read today's vols from that surface through `SurfaceVols`, take each expiry's carry, and price with Leisen–Reimer. Offline fixtures keep their stated parameters and Black-76, so their anchors stand. Arbitrage repair (M2-05) stays out of this path: its conditions are on European prices, and turning American quotes into European ones is a unit of its own.

1. On M2-04's synthetic American chain (σ = 1.00, q = 0.30): the market model reports each expiry's carry within 0.005 of 0.30, not assumed; both slices are `Fitted` and read 1.00 (±0.01) at every quoted strike; and F4-shaped legs on it give front-expiry P&L within $2.00 at the eight F4 spots, and breakevens within 0.05, of M2-09's profile on (q = 0.30, flat 1.00, Leisen–Reimer) directly.
2. A put calendar (−1 Dec-18 20 put, +1 Jan-15 20 put) on the same synthetic chain at q = 0 is valued with early exercise: at the front expiry the Jan put's value exceeds its Black-76 value at every grid spot below 20, and the assumptions name Leisen–Reimer.
3. F4-shaped live legs (−2 `UVXY261218C00025000`, +3 `UVXY270115C00030000`) on the recorded fixture chain analyse instead of being refused, with a band and a max-loss range.
4. An expiry with too few put-call pairs takes zero carry flagged assumed, and a slice eSSVI rejects falls back to its quotes; the analysis still runs and reports both.
5. Offline analyses are unchanged: F1's curve payload is byte-identical and F4's fixture figures (M2-11 check 3) stand.
6. The market model is built once per loaded chain, not per analysis. `verify --full`: analysing the check 3 legs on a built model takes under 100 ms median, release build.
7. On a live analysis the assumptions tooltip names the pricer, the surface with each expiry's quality, and each expiry's carry, marking assumed ones.

---

## M3 — Distributions

Ends with: probabilities under several models side by side, path-dependent statistics, IV rank and percentile, and the scoreboard.

Units from here on are specified to acceptance-criteria level. Where a check says "golden", the value is generated when the unit starts and committed with it.

### M3-01 Deterministic path engine
`vega-quant` · Needs: M0-08

1. One seed with 1 thread and with 8 threads → bitwise-identical paths and statistics.
2. Two seeds → different paths.
3. GBM terminal mean and variance within 4 SE of closed form at 200,000 paths.
4. Antithetic pairs of normal draws sum to exactly 0.

### M3-02 Distribution interface and L0
`vega-analytics` · Needs: M0-12

1. `cdf(quantile(p)) = p` (±1e-12) for p from 0.001 to 0.999.
2. Density integrates to 1 (±1e-8); mean equals the forward (±1e-10).
3. F1 quantiles at 0.158655 and 0.841345 are 94.2724 and 105.7275 (±1e-4).
4. Sampler: Kolmogorov–Smirnov distance to the cdf below 0.005 at 100,000 seeded draws.

### M3-03 L1 market-implied density
`vega-analytics` · Needs: M2-07, M3-02

1. Flat surface → density equals the lognormal on ±3σ (relative error below 1e-4).
2. Integrates to 1 (±1e-4); mean equals the forward (±0.01%); never negative.
3. F1 POP under L1 on a flat surface is 0.743703 (±1e-4).
4. A surface with negative skew gives a 5th percentile below the lognormal's.
5. Mass beyond the quoted strikes comes from the fitted wings, and check 2 still holds.

### M3-04 Split-adjusted underlying history
`vega-alpaca`, `vega-analytics` · Needs: M1-01

1. Bars with a 1-for-10 reverse split: pre-split closes are multiplied by 10 and the return across the split date equals the true return.
2. Adjusting twice changes nothing.
3. A corporate-action payload maps to the right ratio and ex-date.

### M3-05 HAR realised-vol forecast
`vega-quant` · Needs: M3-04

1. On a small hand dataset, OLS coefficients equal the golden (±1e-10).
2. Averaged over 20 seeded synthetic HAR series of 2,000 days each, coefficients are recovered within 0.05.
3. The h-day forecast is the sum of daily variance forecasts.
4. Changing data after day t leaves the forecast at t bitwise unchanged.

### M3-06 L2 filtered historical simulation
`vega-analytics` · Needs: M3-05, M3-01

1. With a fixed seed, terminal quantiles equal the golden bitwise.
2. Standardised residuals have mean 0 and variance 1 (±1e-12).
3. With iid normal residuals the terminal distribution matches the lognormal (KS distance below 0.01 at 100,000 paths).
4. Variance of the h-day log return equals the sum of forecast variances (4 SE).

### M3-07 Price-grid cache
`vega-analytics` · Needs: M2-09

1. Values at grid nodes equal the pricer (±1e-12).
2. At 1,000 seeded off-node points, F4 leg values are within $0.001 per share.
3. Queries outside the grid are clamped and flagged.
4. Computed size per leg is under 1 MB.
5. `verify --full`: grids for four legs build in under 30 ms.

### M3-08 Path statistics: POP, EV, CVaR, touch
`vega-analytics` · Needs: M3-01, M3-02, M3-07

1. F1 POP by simulation under L0 is within 4 SE of 0.743703 at 200,000 paths.
2. F4 POP at front expiry under L0 is within 4 SE of 0.417330.
3. Expected value equals quadrature of payoff against the density (4 SE); with entry at the model price under a driftless forward it is 0 (4 SE).
4. CVaR 95% equals the quadrature golden (4 SE).
5. Touch, spot 100, barrier 110, σ 0.2, 30 days, r 0: closed form 0.091948; daily monitoring with continuity correction within 4 SE + 0.002. P(S_T > 110) = 0.045427 (4 SE).

### M3-09 P50 and managed exits
`vega-analytics` · Needs: M3-08

1. Comparable mode on a short put spread fixture equals the seeded golden bitwise.
2. P(target x) does not increase as x goes 25%, 50%, 75%, 100% of max profit.
3. P50 ≥ P(P&L at expiry ≥ 50% of max profit).
4. Managed mode with GBM, constant IV, no stop and no time exit equals comparable mode bitwise.
5. Unbounded max profit → P50 is `Unavailable(UnboundedProfit)` and P(target) needs an explicit target.
6. Adding an exit spread cost never raises P(target).

### M3-10 Terminal-matched path weights
`vega-analytics` · Needs: M3-08

1. Target equal to the base distribution → every weight is 1/N (±1e-12).
2. Weights are non-negative and sum to 1 (±1e-12).
3. Weighted terminal quantiles at 5%, 25%, 50%, 75%, 95% match the target (4 SE).
4. Effective sample size below 10% of N raises `LowEffectiveSample`.

### M3-11 IV history, rank and percentile
`vega-analytics`, `vega-desktop` · Needs: M1-08, M2-04

1. Low 0.60, high 1.60, current 1.04 → rank 0.44 exactly.
2. 179 of 252 days below current → percentile 0.710317 (±1e-6). Ties count as not below.
3. Fewer than 252 days → uses what exists and reports `lookback_days`.
4. Synthetic option bars at a known vol → daily ATM IV recovered (±1e-4).
5. Bars under the volume threshold, or with last trade before 15:00 ET, are excluded (table-driven).

### M3-12 Scoreboard
`vega-analytics` · Needs: M3-02, M3-06

1. CRPS of N(0, 1) at 0.5 is 0.331404 (±1e-6); the sample estimator agrees (4 SE).
2. Log score of N(0, 1) at 0.5 is −1.043939 (±1e-6).
3. PIT values of draws from the forecast itself pass a KS test at p > 0.01 with a fixed seed.
4. Origins for a 21-day horizon over 100 days are {0, 21, 42, 63}.
5. A forecast with doubled variance scores worse than the true model on both CRPS and log score.

### M3-13 UI: distribution overlay, comparison, scoreboard
`apps/desktop/ui` · Needs: M3-08 to M3-12, M2-11

1. Distribution layer draw calls equal the committed snapshot.
2. The comparison row shows one probability per model, each labelled.
3. Percentile lines sit at 17.94 and 28.98 for L0 on F3 and move when the model changes.
4. The scoreboard lists models by CRPS, and implied-based models carry "scored from 2024".

---

## M4 — Trading

Ends with: a reviewed order placed in paper, tracked as a strategy, with P&L, and closed or rolled from the same screen.

### M4-01 Order typestate and validation
`vega-domain`, `vega-app` · Needs: M0-05

1. Passing an `OrderDraft` to `submit` does not compile.
2. F4 → quantity 1 with legs (Dec 25 call, sell, ratio 2) and (Jan 30 call, buy, ratio 3). Quantities [−4, +6] → quantity 2, same ratios.
3. Five legs → `TooManyLegs`, with the sequenced-order plan attached.
4. A short call with no cover → `UncoveredShort { leg }`. Covered by a long call of the same or later expiry → accepted. "Covered" by an earlier-expiring long → `UncoveredShort`.
5. A spread at approval level 2 → `LevelTooLow { required: 3 }`.
6. Opening a non-standard contract → `CloseOnly`.

### M4-02 Buying-power estimate
`vega-analytics` · Needs: M4-01

Every result is typed `Estimate`.

1. Long call, debit 1.46 → $146.00.
2. Debit vertical (+call 100, −call 105, debit 2.00) → $200.00.
3. Credit vertical (−put 95, +put 90, credit 1.00) → $400.00.
4. F1 → $350.00. F2 → $800.00.
5. Same-strike calendar (−Dec 25 call, +Jan 25 call, debit 0.90) → $90.00.
6. F4 at debit 1.14 → 2 × (30 − 25) × 100 + 114.00 = $1,114.00.

### M4-03 Alpaca order mapping
`vega-alpaca` · Needs: M4-01, M1-01

Field names are confirmed against recorded payloads in M4-10.

1. F4 at limit 1.14 → body equals the golden: class `mleg`, quantity 1, type limit, limit price 1.14, day order, legs `UVXY261218C00025000` (sell to open, ratio 2) and `UVXY270115C00030000` (buy to open, ratio 3).
2. A net credit order has a negative limit price.
3. A closing order uses the closing intents.
4. One `ReviewedOrder` always maps to the same client order ID; a different review maps to a different one.

### M4-04 Order gateway and trade stream
`vega-alpaca` · Needs: M4-03, M1-02

Checks run against mock HTTP and websocket servers.

1. Accepted, then partial fill, then fill → states `Working`, `PartiallyFilled`, `Filled`.
2. A rejection payload → `Rejected { reason }`.
3. A duplicated fill event is applied once.
4. Timeout on submit followed by a retry → the server sees one client order ID and holds one order.
5. Cancel → `Canceled`. Replace → a new order ID linked to the old one.

### M4-05 Journal and strategy grouping
`vega-desktop` · Needs: M4-04, M1-08

1. Fills from one multi-leg order form one strategy equal to F4.
2. Two unrelated single-leg fills stay ungrouped; manual grouping and ungrouping persist.
3. The `Analysis` stored at entry is returned byte-identical.
4. Reopening the database preserves all of the above.

### M4-06 Activity reconciliation
`vega-app` · Needs: M4-05

1. Assignment of F4's two short calls → −200 shares at 25.00 linked to the strategy, calls removed.
2. Worthless expiry → legs removed with realised P&L recorded.
3. Processing the same activities twice changes nothing.
4. Both exercise codes that appear in Alpaca's docs are accepted.

### M4-07 P&L
`vega-analytics` · Needs: M4-05

1. F4 filled at 1.62 and 1.46 → cost $114.00.
2. Marks 1.20 (Dec) and 1.60 (Jan) → unrealised +$126.00.
3. Closing at those prices → realised +$126.00, unrealised 0.
4. A one-sided mark on a leg → that leg is `Unavailable` and the strategy total is flagged partial.

### M4-08 Close and roll tickets
`vega-app` · Needs: M4-01, M4-05

1. Close F4 → buy 2 Dec 25 calls to close, sell 3 Jan 30 calls to close.
2. Roll the short leg to Jan 25 → buy 2 Dec 25 calls to close, sell 2 Jan 25 calls to open; validation passes because the Jan 30 longs cover them.
3. A roll that would leave a short uncovered is refused with `UncoveredShort`.

### M4-09 Review ticket UI and environment guard
`apps/desktop/ui`, `vega-desktop` · Needs: M4-02, M4-04, M2-11

1. For F4 priced from F3's rounded quotes, the ticket shows net mid 1.138539, natural debit 1.291024 and the opposite side 0.986054 (exact).
2. Submit is reachable only from the reviewed state.
3. Live trading needs an explicit per-session enable, and the indicator is visible whenever it is on.
4. A limit beyond the natural price raises a warning before review.

### M4-10 Probe: paper round trip
Needs: M4-09, M1-11

Run by the account owner in the paper account.

1. A far-from-market F4 order reaches `new`, is cancelled, and reaches `canceled`.
2. Recorded payloads confirm or correct M4-03's field names.
3. Change log records the buying-power estimate against the account's actual change.

---

## M5 — Hedging

Ends with: the hedge strip live, with adjusted delta, the no-trade band, trigger prices, ranked adjustments and prompts.

### M5-01 Scenario grid
`vega-analytics` · Needs: M2-09

1. The zero-shock cell equals the current value.
2. F4 grid over spot ±20% and IV −15, 0, +15 points at 30 days (scaled by √(30/τ)) equals the golden (±1e-6).
3. The (0, +15) cell is within 15% of 15 × tenor-weighted vega.

### M5-02 Adjusted delta
`vega-analytics` · Needs: M2-10, M3-04

1. Single call: adjusted delta = Black-Scholes delta + vega × c (±1e-12).
2. Regression on noise-free synthetic data recovers c (±1e-8).
3. Shrinkage n / (n + 60): at n = 60 the factor is exactly 0.5.
4. F4 with uniform c = 0.02 per $ → 15.7016 shares; with c scaled by √(30/τ) → 9.9884 shares (±1e-4).

### M5-03 No-trade band and triggers
`vega-analytics` · Needs: M5-02

1. F4 with k = 0.002, γ = 0.001, 21 days → half-width 5.6902 shares (±1e-4).
2. Half-width rises with k, falls with γ, and doubling gamma multiplies it by 1.587401 (±1e-6).
3. Zero gamma → zero half-width.
4. At each reported trigger price, adjusted delta equals ±half-width (±1e-6).
5. Delta never leaving the band inside the grid → `None` on that side.

### M5-04 Adjustment candidates and ranking
`vega-analytics` · Needs: M3-08, M4-01, M5-01

1. For F4 the generator returns the golden list, in order: shares, roll short strike one step each way, add or remove one long unit, close half, close all.
2. With hard-to-borrow status, no candidate shorts shares.
3. Each candidate's cost is the sum of its legs at mid ± 0.5 × half-spread on F3, exactly.
4. "Close all" leaves CVaR and variance at 0.
5. Ranking by CVaR reduction per dollar equals the golden order for a fixed seed.
6. Candidates failing M4-01 validation are excluded.

### M5-05 Policy simulation
`vega-analytics` · Needs: M5-03, M3-01

1. Infinite band → hedged results bitwise equal to unhedged.
2. Zero cost and daily rehedging of one long call under GBM → hedged variance below 10% of unhedged (seeded).
3. On a scripted three-step path, total cost equals Σ |shares traded| × price × k by hand.
4. A wider band never produces more trades.
5. Results are identical for 1 and 8 threads.

### M5-06 Lifecycle prompts
`vega-app` · Needs: M5-03, M4-07

Table-driven; each state maps to an exact set.

1. Delta outside the band → `HedgeDelta`.
2. P&L at or above target → `TargetReached`.
3. Front expiry within 5 days and a short strike within one expected move → `ExpiryRisk`; add hard-to-borrow → also `AssignmentShortStock`.
4. Surviving-leg IV outside the entry band → `VolOutsideBand`.
5. No condition → empty set. The same state twice raises nothing new.

### M5-07 UI: hedge strip and explorer
`apps/desktop/ui` · Needs: M5-04, M5-05, M5-06, M4-09

1. The strip shows delta, band and trigger prices from the DTO.
2. The explorer lists candidates in ranked order.
3. Selecting a candidate draws the ghost and candidate curves and pre-fills a ticket in the draft state, never the reviewed state.

---

## M6 — History and reach

Ends with: strategy backtests at three labelled fidelities, journal calibration, the calibrated and volatility-ETP models, Python bindings and a macOS build.

### M6-01 Backtest engine
`vega-analytics` · Needs: M3-09, M1-08

1. On a scripted three-snapshot history, a rule entering at 1 and exiting at 3 yields the exact trade list and P&L.
2. Altering snapshot 3 leaves decisions at snapshots 1 and 2 bitwise unchanged.
3. Fills are taken at the full half-spread by default, exactly.
4. "Exit at 50% of max profit or 21 DTE" fires on the right snapshot of a scripted path.
5. Two runs give byte-identical reports.

### M6-02 Model-replay source
`vega-analytics` · Needs: M6-01, M3-05

1. A constant IV-to-realised ratio reproduces known option prices.
2. Every result is labelled `fidelity: Synthetic`.

### M6-03 Bar-reconstructed source
`vega-analytics` · Needs: M6-01, M3-11

1. Synthetic option bars → the IV series is recovered.
2. Days with missing bars are skipped and counted.
3. Every result is labelled `fidelity: TradeBased`.

### M6-04 Journal analytics
`vega-analytics` · Needs: M4-05, M3-12

1. Ten entries with predicted POP 0.6 and six wins → calibration row (0.6, 0.6, 10).
2. Brier score equals the golden.
3. An empty journal gives an empty report.

### M6-05 L3 calibrated and pooled
`vega-analytics` · Needs: M3-12

1. Variance rescale: implied vol 1.00 with forecast realised vol 0.80 → variance multiplied by 0.64 (±1e-6).
2. Pool weights sum to 1; a pool of two identical densities equals the input.
3. Beta calibration with parameters (1, 1) is the identity.
4. Default gating is table-driven: L3 becomes default only when it beats the incumbent on CRPS by the margin over the required number of origins.

### M6-06 L4 volatility-ETP model
`vega-analytics` · Needs: M3-06, M3-12

1. With jumps off and no mean reversion, path statistics equal GBM's for the same seed.
2. With decay drift d, the mean log-return over T is d·T (4 SE).
3. With jumps on, terminal skewness is positive.
4. Parameters fitted to seeded synthetic data are recovered within the golden tolerance.
5. The term-structure proxy from two price series equals their ratio exactly.

### M6-07 Python bindings
`vega-py` · Needs: M3-08

1. `vega.analyze(F1)` from Python equals the Rust goldens (±1e-12).
2. The wheel builds on Windows.

### M6-08 Probe: macOS build and signing
Needs: M4-09

1. Chart draw-call snapshots pass on macOS.
2. Change log records the oldest macOS version tested.

---

## M7 — Trading safety

Ends with: every order the app can send is priced on fresh quotes from a live chain, checked against what the account holds, sent once, and its fills recorded whatever the timing.

Drafted and approved 2026-11-30. Until M10-06 the app stays on paper.

### M7-01 Orders only on a live chain, against what the account holds
`vega-app`, `vega-alpaca`, `vega-desktop`, `apps/desktop/ui` · Needs: M4-09

Build: `ticket`, `review_order` and the explorer's tickets refuse a fixture source. `AccountSource::positions` (`GET /v2/positions`) mapped to holdings. An adjustment's closing intents, its cover, and `Permissions.shares_held` come from those holdings, not from the strategy on screen.

1. A ticket or review for a fixture source is refused with `offline_source`; the Review button is disabled on a fixture, with the reason in its title.
2. A positions payload holding −2 `UVXY261218C00025000`, +3 `UVXY270115C00030000` and 100 `UVXY` maps to those three holdings with their signs and average entry prices.
3. "Close half" of F4 with the account holding F4 gives two closing legs. With the account holding nothing it is refused with `NotHeld { leg }`, and no review id is issued.
4. Selling 5 of a contract the account is long 3 of is refused with `ExceedsHolding { held: 3, asked: 5 }`, never sent as an opening sale.
5. With 100 shares held, −1 call passes validation as covered; with none it is `UncoveredShort`.
6. Explorer candidates are generated only for a strategy the account holds; for a proposed one the strip shows the measures and the explorer says why it is empty.

### M7-02 No fill is lost
`vega-desktop`, `vega-alpaca`, `vega-domain` · Needs: M7-01

Build: the journal records an order under its client order id before it is sent, and takes the broker id when the reply arrives. A fill for an order the journal does not know yet is parked and applied when it does. At startup, and whenever `StreamStats::reconnects` moves, every journal order not in a final state is reread (`GET /v2/orders`) and any filled quantity the journal lacks is recorded.

1. A fill delivered before `submit` returns is recorded once, with the right strategy.
2. On the timeout-then-lookup path of M4-04 check 4, a fill during the wait is recorded once.
3. An order filled while the stream was down is complete in the journal after the reconnect; rereading twice changes nothing.
4. A journal reopened with a working order the broker now reports filled holds the fill after startup.
5. A journal write that fails returns an error to the UI and the ticket shows it; nothing is only printed.
6. A partial fill arriving after the order's final state still counts: `filled()` is the sum of distinct executions.
7. An order sent in an earlier session can be seen and cancelled.

### M7-03 Fresh prices on every ticket
`vega-app`, `vega-alpaca`, `vega-desktop`, `apps/desktop/ui` · Needs: M7-01

Build: a live chain's as-of is the clock time it was fetched, so a quote's age is its age on the clock. Opening a ticket and pressing Review each reload the chain first. A ticket is refused on a chain older than 60 seconds or with a leg whose quote is crossed, one-sided or stale.

1. With the newest quote stamped 10:00:00 and the clock at 10:00:31, that quote is `Stale` (30-second threshold); at 10:00:30 it is `TwoSided`.
2. A chain fetched at 10:00 with the clock at 14:00 gives a ticket with `problem: stale_chain`, and review is refused.
3. Opening the ticket calls `loadChain` once and prices from the reply; Review does the same before the checks.
4. A crossed leg gives `problem` naming that leg and its quality.
5. The ticket shows "Quotes as of HH:MM:SS ET".
6. M4-09 check 1's figures are unchanged on a fresh chain.

### M7-04 One review, one order
`vega-desktop`, `vega-alpaca`, `apps/desktop/ui` · Needs: M7-02

Build: a review reply is applied only if the limit on screen is still the one it reviewed, and the limit is not editable while a review is in flight. A submit left `Unanswered` is kept as unresolved under its client order id; no new review of that source is issued until a lookup resolves it. Problems that can be known before sending are raised at review.

1. Reducer: a `reviewed` action for limit 1.14 arriving with 1.20 on screen leaves the state `draft`.
2. After `Unanswered`, a second review of the same source is refused with `unresolved_order`, naming the client order id.
3. Resolving finds the order at the broker: it is tracked, journalled and cancellable. Resolving finds nothing: the hold is cleared and review is allowed.
4. `WrongWay`, `SharesInMultiLeg` and `AdjustedSymbolUnknown` are returned by review, and no review id is issued.
5. A structure of more than four legs shows its sequenced plan, not only "too many legs".

### M7-05 Loss bound and buying power by expiry
`vega-analytics`, `vega-desktop` · Needs: M4-02

Build: shorts are grouped with the longs that cover them, as validation matches them. Groups in one expiry are worst-cased at one price, as now; groups in different expiries are summed, since each expiry settles at its own price. No estimate is made for an order validation refuses.

1. −Dec 105 call, +Dec 110 call, −Jan 95 put, +Jan 90 put at a 1.50 credit → $850.00.
2. Every M4-02 figure is unchanged: $146, $200, $400, F1 $350, F2 $800, calendar $90, F4 $1,114.
3. The same four strikes in one expiry (an iron condor) → $350.00.
4. Property, 256 seeded validated orders: the estimate is at least the worst loss over a grid of one price per expiry, with expired legs at intrinsic and surviving longs at no less than intrinsic.
5. A multi-expiry ticket labels the figure "bound"; a refused order shows no figure.

### M7-06 Reconciliation arithmetic
`vega-app` · Needs: M4-06

Build: shares delivered against shares of the opposite sign close them and realise the difference. An expiry removes the quantity the activity states.

1. 100 shares costing $5,000 with a short 55 call assigned → no shares, realised +$500.00.
2. F4 assigned (−200 at 25.00), then the three Jan 30 calls exercised → +100 shares costing $3,000.00 and realised −$1,000.00.
3. Short 2 calls, one assigned and one expired on the same day, in either id order → −100 shares, one contract expired, nothing unmatched.
4. M4-06's four checks stand.

### M7-07 Probe: a real paper fill
Needs: M7-02

Run by the account owner in the paper account.

1. A marketable single-leg order and a marketable two-leg order fill. The recorded `trade_updates` payloads confirm or correct `execution_id`, `qty` (parent-order units or leg units), `price`, `timestamp`, and whether per-leg prices are present.
2. Recorded `/v2/positions` and `FILL` activity payloads confirm or correct M7-01's mapping.
3. The change log records whether Alpaca counts longs already held as cover for a new short (M4-08's open point), and the option root of a dotted underlying such as BRK.B.

---

## M8 — One live market model

Ends with: every live number — header IV, IV30, the distribution, the Greeks, the hedge strip — comes from the chain's own forwards, carry and surface, at the time of day it was read, and follows the chain as it refreshes.

Drafted and approved 2026-11-30.

### M8-01 Rate table
`vega-desktop`, `vega-quant` · Needs: M2-01

Build: a hand-maintained table of (tenor days, rate) in the app's config directory, with a committed default, read into `RateCurve` for the live market model. `LIVE_RATES` goes.

1. The committed default loads and gives `rate(30)` and `rate(365)` as the file states (±1e-15).
2. A missing or invalid file falls back to the built-in table, and the assumptions mark the rate `assumed`.
3. The live assumptions tooltip shows the rate at each expiry's tenor and the table's date.
4. A table dated more than 90 days before the clock is flagged `stale_rates`.

### M8-02 ATM IV, IV30 and the L0 vol from the market model
`vega-analytics`, `vega-desktop` · Needs: M2-12, M8-01

Build: on a live chain each expiry's ATM IV is the model's surface at its implied forward. IV30, the archive, the L0 vol and the grid use it. Archive rows record which method produced them.

1. On M2-04's synthetic American chain (σ = 1.00, q = 0.30), each expiry's ATM IV is 1.00 (±0.01) at spots 23.05, 23.41, 23.60 and 23.95. The present method, recomputed in Python on European prices at those spots, read 0.925 to 1.102.
2. IV30 on that chain is 1.00 (±0.01).
3. An expiry `Missing` from the surface takes M1-09's method on that expiry's implied carry, and is flagged.
4. New archive rows carry `iv_method = 2`; `iv_standing` ranks only rows of one method and reports the lookback it used.
5. Offline fixtures are unchanged: F1's and F4's payloads are byte-identical.

### M8-03 Time to expiry to the minute
`vega-domain`, `vega-analytics`, `vega-app` · Needs: M8-02

Build: time to expiry runs from the chain's as-of instant to 16:00 New York on the expiry date, in minutes on the New York wall clock (so a daylight-saving change adds or removes nothing) over 525,600. This replaces "calendar days / 365" in Conventions. Fixtures are stamped 16:00, so their times and anchors do not move.

1. As-of 2026-12-18 10:00 ET, expiry 2026-12-18 → 6 / 8,760 years (±1e-15).
2. As-of 16:00 ET n days before expiry → exactly `n / 365.0`, bitwise, for n from 1 to 400, across both daylight-saving changes.
3. F1 to F4 anchors and every `fixtures/ipc` payload are unchanged.
4. F4-shaped legs at 10:00 ET on the front expiry's date analyse, and the strip and ticket work.
5. After 16:00 ET that day the analysis is refused with `front_expired`, and a closing ticket for the surviving legs still prices.
6. A ticket prices when the first expiry has no ATM IV.

### M8-04 Hedge strip on the market model
`vega-desktop`, `vega-analytics`, `vega-alpaca` · Needs: M8-02

Build: the strip and explorer value the position as the analysis does: the surface, each expiry's carry and Leisen–Reimer on a live chain, the fixture's stated parameters offline. The explorer's terminal prices drift at the rate less the carry. The expiry prompt uses M0-12's expected move. Hard-to-borrow comes from the broker's asset record.

1. On live F4-shaped legs the strip's Black-Scholes delta equals the analysis's net delta (±1e-9).
2. The F4 fixture's strip is unchanged: +6.26, band ±5.69.
3. An asset payload with `easy_to_borrow: false` gives no candidate that sells shares short, and `AssignmentShortStock` can fire.
4. With q = 0.30 the explorer's terminal mean is spot · e^((r − q)T) (4 SE).
5. On F3 the expiry prompt's expected move is 3.99, not 5.61.

### M8-05 Refresh and re-analysis
`vega-desktop`, `apps/desktop/ui` · Needs: M8-03

Build: while a live strategy is on screen its chain is reloaded every 30 seconds whether or not the drawer is open. A new chain re-runs the analysis and the strip. The screen shows the data's age. The quote stream stays deferred.

1. A new chain as-of issues `analyze` once and `hedge` once after it.
2. A hedge reply for an older chain than the analysis on screen is dropped.
3. With the drawer closed and fake timers, `loadChain` is called at 30 and 60 seconds.
4. The symbol bar shows the chain's age; past 60 seconds it reads "stale".
5. Balances reload after a fill.

---

## M9 — Strategy builder

Ends with: any symbol typed into the symbol bar, any template applied to its chain, and every leg editable in place. The fixtures remain as an offline mode, editable the same way.

Drafted and approved 2026-11-30. Today the template list is the fixture's own presets (four on TEST, one on UVXY), the leg chips are read-only, and live legs can only be added one at a time from the chain drawer.

### M9-01 Symbol entry in the symbol bar
`apps/desktop/ui`, `vega-desktop` · Needs: M7-01

1. Typing `SPY` and Enter in the symbol bar calls `loadChain` for SPY and shows the live chain's spot and as-of.
2. With no keys the symbol box says why, and the offline fixtures are offered under "Offline".
3. Changing symbol clears the legs, the ticket and the explorer.
4. An unknown symbol shows the broker's reason and leaves the previous chain on screen.

### M9-02 Templates on any chain
`vega-analytics`, `vega-desktop`, `apps/desktop/ui` · Needs: M9-01, M0-13

Build: the template list is M0-13's six templates, applied to the chain on screen with these defaults. Expiry: the first at least 21 days out; a calendar's back month is the next listed expiry. Strikes: ATM is the listed strike nearest spot; "σ lines" are L0's 15.87th and 84.13th percentiles at that expiry.

| Template | Default |
|---|---|
| Straddle | Long, ATM |
| Strangle | Short, the listed strikes nearest the σ lines |
| Vertical | Long ATM call, short the call nearest the upper σ line |
| Iron condor | Shorts nearest the σ lines; wings the listed strikes nearest 5% of spot beyond them |
| Calendar | Short front, long back, ATM call |
| Calendar back ratio | Short 2 front calls at the first strike at or above 1.05 × spot; long 3 back calls at the first at or above 1.25 × spot |

1. On TEST: straddle 100; strangle 94 put and 106 call; vertical 100 / 106; iron condor 89 / 94 / 106 / 111.
2. On F3: strangle Dec 18 put and 29 call; calendar Dec and Jan 23 call; calendar back ratio equals F4's legs.
3. A chain with one expiry disables both calendars, with the reason.
4. Picking a template on a live chain issues `analyze` with those legs at `Entry::Mid`.
5. The fixtures' presets with stated entries (F1, F2) stay available offline under their own names.

### M9-03 Editable legs
`apps/desktop/ui`, `vega-desktop` · Needs: M9-02

Build: each leg chip takes strike up and down (the next listed strike), expiry earlier and later (the next listed expiry), quantity up and down, flip side, and remove; "+ Leg" opens the chain drawer. The same keys work on a focused chip: ↑ ↓ strike, Shift+↑ ↓ expiry, + − quantity, Delete. An edit that would name an unlisted contract is disabled. A chip is flagged when its quote is one-sided, stale, or wider than 20% of its mid.

1. F4 on screen, strike up on the short leg → `analyze` with −2 Dec 26 call and +3 Jan 30 call.
2. Expiry later on the Dec leg → both legs in January, and the analysis has no band.
3. Quantity up on the long leg gives +4; quantity down from 1 removes the leg; no chip ever shows 0.
4. Two chips edited onto the same contract net into one; netting to nothing removes both.
5. The UVXY fixture's preset is editable offline in every way above.
6. At the chain's highest strike, strike up is disabled.
7. Each key above issues the same request as its button.
8. A leg with bid 0 carries the liquidity flag.

---

## M10 — Statistics, positions and settings in the app

Ends with: the default stats panel complete, L2 and the scoreboard on live underlyings, positions with P&L closed and rolled from the screen, and keys entered in the app.

Drafted and approved 2026-11-30. The engines exist from M3 to M5; these units reach them.

### M10-01 Path statistics in the analysis
`vega-analytics`, `vega-app`, `vega-desktop`, `apps/desktop/ui` · Needs: M3-08, M3-09, M3-10, M8-02

Build: a `statistics` command returning expected value, CVaR 95%, touch per short strike, P50 in comparable mode and P(target). Each leg is valued along a path at the vol the chosen `VolDynamics` gives it, not one vol for every leg. Paths are weighted to the chosen distribution. Curves return first; statistics follow off the UI thread.

1. F1 under L0: expected value +$47.94 (4 SE), which is the entry credit less the model credit; CVaR 95% equals the quadrature golden (4 SE).
2. F1's POP from the same paths is within 4 SE of 0.743703, and the headline POP stays the closed form.
3. F4 under each vol dynamics: the path P&L at the horizon equals the profile's `pnl_at` at the same spot (±$0.01) at 1,000 seeded terminals.
4. F2: P50 is `Unavailable(unbounded_profit)` and the panel offers a target.
5. Touch for F1's short strikes equals the golden (4 SE + 0.002).
6. Choosing L1 or L2 reweights the paths; an effective sample below a tenth shows `low_effective_sample` in place of the figures.
7. The stats column shows P50, expected value and CVaR; the curves are drawn before `statistics` replies.
8. `verify --full`: 20,000 daily-step paths for F4 in under 200 ms.

### M10-02 History port and Alpaca bars
`vega-app`, `vega-alpaca`, `vega-desktop` · Needs: M3-04, M3-06

Build: a `History` port for daily bars and splits; the Alpaca adapter; a SQLite cache. Live analyses carry the filtered history, so L2 and the scoreboard exist on live underlyings.

1. A bars payload of two pages maps to bars in date order.
2. A reverse-split payload adjusts earlier closes as M3-04 does.
3. A live analysis with a fake history lists L2 in the comparison with a value.
4. A second analysis of the same underlying on the same day fetches nothing.
5. No bars gives `no_history`; bars the filter cannot use give `history_unusable`.
6. The live scoreboard scores L0 and L2 on the underlying's own closes.

### M10-03 Positions, P&L, close and roll
`vega-desktop`, `vega-app`, `apps/desktop/ui` · Needs: M7-02, M4-07, M4-08

Build: a Positions drawer over the journal's strategies with M4-07's ledger on live marks; close and roll tickets from M4-08; a closing order joins the strategy it closes. Per-leg fill prices are kept. Selecting a position loads it into the strategy bar with its entry prices.

1. After F4 fills at 1.62 and 1.46 the drawer lists one strategy, cost $114.00; with marks 1.20 and 1.60, unrealised +$126.00.
2. Close gives buy 2 Dec 25 calls and sell 3 Jan 30 calls to close; once filled the same strategy is closed with realised +$126.00, and no second strategy exists.
3. Selecting the position issues `analyze` with `Entry::LegPrices`.
4. A one-sided mark shows that leg unavailable and the total partial.
5. Two unrelated fills list as ungrouped; grouping them persists.

### M10-04 Activity polling and expiry-day warnings
`vega-desktop`, `vega-app`, `vega-alpaca` · Needs: M7-06, M10-03

1. With a fixed clock, activities are polled at the open and at 21:15 ET on a day a held contract expires, and at no other time.
2. An assignment activity changes the Positions drawer as M7-06 check 2.
3. The same page applied twice changes nothing.
4. On an expiry day with a held expiring leg the strip raises its warnings at 15:00, 15:15 and 15:30 ET (table-driven).

### M10-05 Hedge controls
`vega-desktop`, `vega-analytics`, `apps/desktop/ui` · Needs: M8-04, M11-03

Build: the spot-vol response fitted per underlying from the archive's IV30 and the bar history; a tight ↔ loose control for risk aversion; the scenario grid; the policy simulation.

1. With a fitted response the strip's adjusted delta differs from its Black-Scholes delta, and shows the days fitted and the shrinkage.
2. The control maps its ends to γ = 1e-2 and 1e-4 on a log scale, and the band equals M5-03's formula at each of five stops (±1e-9).
3. The scenario grid DTO equals M5-01's golden for F4.
4. The policy table lists, for five band widths, mean cost and hedged variance; the widest equals unhedged.
5. The simulation runs off the UI thread and a newer request supersedes it.

### M10-06 Settings: keys and environment
`vega-desktop`, `vega-app`, `apps/desktop/ui` · Needs: M7-04, M1-05

1. Saving keys calls `Credentials::save` and starts the trade stream; nothing needs a restart.
2. No IPC reply, log line or error text contains a key (serialisation test over every DTO).
3. Live is offered only when live keys are saved; choosing it still needs M4-09's per-session enable.
4. When the account call fails the badge reads "Unknown", never "Paper".
5. A release build with no keys opens on the Settings drawer.

### M10-07 Probe: bars, corporate actions and asset payloads
Needs: M10-02

Run by the account owner.

1. Recorded bars, corporate-action and asset payloads for UVXY confirm or correct M10-02's and M8-04's mappings.
2. The change log records whether Alpaca's daily bars arrive split-adjusted by default.

---

## M11 — Model fixes and history

Ends with: the surface free of calendar arbitrage as claimed, L2 and L4 fit for real data, a scoreboard that compares like with like, backtests whose exits happen, and the history view.

Drafted and approved 2026-11-30.

### M11-01 eSSVI calendar condition
`vega-quant` · Needs: M2-06

Build: θ not falling and both wing slopes not falling are necessary for two slices not to cross, but not sufficient. Add the Hendriks–Martini condition, or failing that require ψ/θ not to rise, and check each accepted pair on a grid.

1. `crosses` reports the pair (θ 0.040, ρ 0, ψ 0.15) and (θ 0.041, ρ 0.5, ψ 0.32), which meets today's conditions and has w₂ − w₁ = −0.0124 at k = −0.204.
2. Over 2,000 seeded two-expiry quote sets, no accepted pair has w₂ − w₁ below −1e-12 on k from −1.5 to 1.5 in steps of 0.01.
3. M2-06's checks stand, with its recovery fixture inside the new condition.
4. A slice that cannot meet the condition beside its neighbour is `NoFeasibleSmile` and is reported `Missing`.

### M11-02 American pricer edges and gamma
`vega-quant` · Needs: M2-02

Build: the closed-form shortcut applies to a call only when the carry yield is not positive and the rate is not negative, and to a put only when the rate is not positive and the carry yield is not negative. Gamma is read from a method whose error does not swing with the exercise boundary.

1. Call, S 150, K 100, r −0.02, q 0, σ 0.2, T 1 → at least 50.00.
2. Property: American value at least intrinsic for r from −0.05 to 0.10 and q from −0.10 to 0.50.
3. Gamma against a QuantLib golden grid: maximum error below 2% of the grid's peak gamma at 201 steps. A Python port of the present method, against the same method at 601 steps, measured up to 18%.
4. M2-02's and M2-03's checks stand, and the M2-02 budget holds.

### M11-03 Spot-vol response in relative terms
`vega-analytics` · Needs: M5-02

Build: fit the change in IV on the relative change in spot, as Hull and White do; per dollar it is β / spot today. The same β is the default for the spot-vol beta dynamics.

1. Noise-free data with spot halving across the sample recovers β (±1e-8); the per-dollar fit on the same data is more than 30% from β / final spot.
2. β = 0.4682 at spot 23.41 reproduces M5-02 check 4: 15.7016 and 9.9884 shares (±1e-4).
3. Shrinkage is unchanged: 0.5 at 60 changes.

### M11-04 L2: drift, variance feedback and a guarded HAR
`vega-quant`, `vega-analytics` · Needs: M3-06

Build: each simulated day's shock feeds the next day's variance, as in Barone-Adesi, Engle and Mancini. The drift is a stated choice (see "Decisions these units wait on"). HAR is fitted to a range-based variance, its coefficients held to a stationary sum, and its forecasts positive.

1. On seeded synthetic HAR data, L2's 21-day excess kurtosis is within 4 SE of the generator's; the present method's is below it by more than 4 SE.
2. The variance of the h-day log return matches the generator's (4 SE).
3. With one return of 40% in the sample every fitted and forecast variance is positive, and the coefficients sum to less than 1.
4. With a drift d the mean log return over T is d·T (4 SE).
5. `m3_06`'s golden is regenerated and the change log says why.
6. Fewer than 250 returns gives `history_too_short`, not a fit.

### M11-05 L4 fit guards and slope drift
`vega-analytics` · Needs: M6-06

1. A seeded two-year random walk fits with `unit_root_not_rejected`, and the model takes κ = 0.
2. A fitted φ at or below 0 is an error, never a NaN in an `Ok`.
3. A mean jump size η at or above 1 is refused.
4. The slope proxy is built from relative returns: on two series decaying at different constant rates it is constant, where the price ratio trends.
5. A slope sensitivity fitted to seeded data is recovered within the golden tolerance.

### M11-06 Scoreboard on shared origins, gate with a test
`vega-analytics`, `vega-desktop` · Needs: M3-12, M6-05

1. Two identical models available over different periods show equal scores and tie; each row states the origins it shares with the best row.
2. The gate promotes only when the Diebold–Mariano statistic on CRPS differences exceeds 1.645 over at least the required origins (table-driven).
3. The scoreboard DTO carries each model's PIT histogram in tenths and its KS statistic.
4. Origins where a model could not be fitted are counted and shown.

### M11-07 Backtest exits and settlement
`vega-analytics` · Needs: M6-01, M6-02, M6-03

Build: a contract a trade holds stays in the replayed chain until it expires. A leg with no bid can be bought back at its ask and sold at zero. Expiry settles at the last spot on or before the expiry's close. Non-standard contracts are left out. Journal calibration scores a prediction against the event it predicted.

1. On a scripted path crossing 100, where the strike step changes, a "50% or 21 DTE" rule exits on the scripted day.
2. A long wing worth $0.01 closes at 0; a short leg with no bid closes at its ask.
3. With the expiry day's last snapshot at 15:59 and the next on Monday, settlement uses 15:59's spot and is flagged `approximate`.
4. A report with any `could_not_exit` says so in its summary, with the count.
5. POP is scored against P&L at the horizon, and P(target) against "target reached before any other exit".
6. M6-01's five checks stand.

### M11-08 History view
`vega-desktop`, `apps/desktop/ui` · Needs: M11-07, M10-02, M10-03

1. "Enter at 45 DTE, exit at 50% or 21 DTE" on model replay over a fake history equals the golden report, labelled `Synthetic`.
2. The view shows the fidelity label, win rate, average P&L, worst drawdown and the could-not-exit count.
3. Closed journal trades feed M6-04's calibration table and Brier score; ten at POP 0.6 with six wins show (0.6, 0.6, 10).
4. A run reports progress, can be cancelled, and never blocks the UI thread.

### M11-09 L3 and L4 selectable
`vega-app`, `vega-desktop`, `apps/desktop/ui` · Needs: M11-04, M11-05, M11-06

1. `Distribution` gains L3 and L4; the comparison row lists each with a value or a reason.
2. L4 is offered only for an underlying marked a volatility ETP.
3. L3 becomes the default for an underlying only when M11-06's gate says so; otherwise L0 is.
4. Both appear on the scoreboard on shared origins.

### Decisions these units wait on

| Decision | Options | Unit |
|---|---|---|
| Fixtures and orders | Fixtures are never tradable (drafted), or tradable on paper with a warning | M7-01 |
| Time convention | Decided with M8-03 as drafted: to the minute | M8-03 |
| Template defaults | The table in M9-02, or your own | M9-02 |
| L2's drift | Risk-neutral (today), the underlying's own shrunk historical mean, or zero | M11-04 |

### Deferred, to draft later

Agreed on 2026-11-30 as wanted but not yet written as units. Each needs a unit with numbered checks, in the milestone named, before any code.

| Item | What it is | Where it stands today | Likely home |
|---|---|---|---|
| Discrete dividends | Cash dividends on known ex-dates in the American tree and the implied forward, so a call's early exercise before an ex-date is priced | Carry is one continuous yield per expiry (M2-04), which is right for UVXY and approximate for dividend payers. Needs a dividend source: Alpaca's corporate actions give past dividends only | M11, after M11-02 |
| Draggable strikes | Strikes dragged along the chart's price axis, recalculating as they move (DESIGN.md §2) | Not built. M9-03's leg edits are the same change by button and key | M9, after M9-03 |
| Target and stop lines | The user's profit target and loss limit as horizontal lines; the today curve changes colour where it crosses them (DESIGN.md §2). They also feed the `TargetReached` prompt and managed P50's exit rules | Not built; M5-06's target prompt has no target to read | M10, after M10-01 |
| Packaging and signing | Bundling switched on, an app icon (and a macOS `.icns`), Developer ID signing and notarisation, Windows code signing, an installer | Bundling is off in `tauri.conf.json`; M6-08 recorded an ad-hoc signed `.app` built with a one-off override. Needs the account owner's certificates, so part of it is a probe | A release milestone after M10-06 |
| Quote stream | M1-03's option quote stream feeding M1-04's market state and coalesced snapshots to the screen at about 10 Hz, for the legs on screen and near-the-money strikes within the 1,000-subscription cap | The adapter and the coalescer are built and tested but have no caller; M8-05 polls every 30 seconds instead | M8, after M8-05 |
| Rates from FRED | The rate table brought up to date from FRED's Treasury series with the key already in `.env`: fetched on a schedule or on request, converted to continuously compounded rates by tenor, written with its date, and shown as the table's source. A failed fetch keeps the last table and says so; the hand-kept `rates.json` stays as an override | M8-01 reads `rates.json` by hand and falls back to a built-in 4.00% placeholder, marked `assumed`; nothing fetches, and the FRED key is unused. Needs a port and adapter (the key is read only by the app, never into logs or fixtures), recorded payloads for the mapping tests, and a decision on which series map to which tenors. Asked for by the account owner on 2026-12-02 | M8, after M8-01 |

---

## Change log

| Date | Unit | Note |
|---|---|---|
| 2026-11-27 | — | Plan created. Stack confirmed as Rust + Tauri 2 + React. Working defaults adopted for the other five open decisions (see Ground rules). |
| 2026-11-27 | M0-01 | Done. `verify` currently runs format, clippy and tests; the dependency check joins in M0-02, bindings and UI checks in M0-15, `--full` steps in M0-07. Checked on the local working tree on Windows; the CI workflow is written but has not run, since the repo has no remote yet. |
| 2026-11-27 | M0-02 | Done. `check-deps` is now a `verify` step. Beyond the five checks: the inward rule also applies to dev-dependencies, a crate missing from the table fails, and `vega-testkit` may depend on domain, quant, analytics and app. Bans cover direct dependencies only, not transitive ones. `xtask` gained `serde_json`. |
| 2026-11-27 | M0-03 | Done. Choices made here: strikes are capped below 100,000 (the OCC range); `Money` is signed, so a short position's value is negative; `Stat` serialises as `{"value": …}` or `{"unavailable": "<code>"}` with reasons as string codes; serde goes through the validating constructors. `chrono` is used without its clock feature. Added `.gitattributes` forcing LF line endings, needed for byte-identical goldens in M0-07. |
| 2026-11-27 | M0-04 | Done. Only the compact form is accepted (no space-padded roots). Error precedence: a strike field that is not eight digits, or a digit where the right belongs, is `BadLength`, since the fields are misaligned. Added `BadRoot` and `YearOutOfRange` beyond the four errors listed. The property test uses proptest's deterministic runner (fixed seed, 256 cases); this is the pattern for later property checks. |
| 2026-11-27 | M0-05 | Done. Choices made here: legs keep the order their instrument first appeared in; when duplicates are netted the entry price is the quantity-weighted average if every merged leg was priced and on the same side, otherwise it is dropped; a standard and a non-standard series with the same terms are different contracts and are not netted; `Deliverable` is `Standard` or `NonStandard` with no further detail yet (M1-01 may extend it). Added `StrategyError::QuantityOverflow` and `Strategy::expiries()`. |
| 2026-11-27 | M0-06 | Done. Choices made here: quote quality is computed against an as-of time and a staleness threshold passed by the caller, not stored on the quote; structural problems (crossed, one-sided, empty) win over staleness; a locked market (bid = ask) is two-sided; a quote with a bid but no ask is one-sided. Each side of an expiry holds contracts and quotes as parallel strike-ordered columns. A snapshot also carries spot, and rejects a contract on another underlying. Check 6 uses a chain of F3's shape built in the test, since the F3 file arrives in M0-07. Open point for M1-07: a standard and an adjusted series can share (expiry, strike, right), which this snapshot rejects as a duplicate. |
| 2026-11-27 | M0-07 | Done. Generates `chains/test_synthetic.json` (82 contracts), `chains/uvxy_synthetic.json` (F3, 164) and `goldens/anchors.json` (Black-Scholes anchor plus F1 to F4). `goldens --check` is now the first `verify --full` step. The generator is stdlib Python run with whatever `python` is on PATH, not pinned through uv; pinning arrives with QuantLib in M2-02. Reference values are rounded to 12 decimals before writing so platform math libraries cannot change a file. Generated values match every figure quoted in this plan. F2's horizon curves are not generated yet; M0-11 adds them. Byte stability is proven on Windows only. |
| 2026-11-27 | M0-08 | Done. Two entry points: `black76` on a forward and discount factor, and `black::price` / `black::greeks` in spot terms with a rate and carry yield. Greeks are in raw model units (vega per 1.00 vol, theta per year); screen units are applied in analytics. With no time or no vol left, delta is the slope of discounted intrinsic and the other Greeks are zero. The normal cdf uses `erfc` from the `libm` crate to keep tail precision; the inverse is Acklam's approximation plus two Halley steps. The Rust values agree with the Python anchors to 1e-10. `vega-quant` now depends on `vega-domain` for `Right`. |
| 2026-11-27 | M0-09 | Done. The solver works on the out-of-the-money option at the same strike (via parity), starts at the inflection point, and uses Newton on log-price below it and on price above it, bracketed with a bisection fallback. It stops when the price error falls below the pricer's own rounding noise. Worst case over 420 inputs is 24 evaluations against the budget of 64. A first version using Newton on price alone met the four checks but hit the 64 ceiling on deep out-of-the-money inputs and returned wrong vols for them; a test now pins that case. Errors beyond the two listed: `NoTimeValue`, `Expired`, `InvalidInput`, `NoConvergence`. |
| 2026-11-27 | M0-10 | Done. `ExpiryPayoff::new(strategy, cost)` takes the net entry cost as one amount (positive for a debit), so a fixture's stated credit or debit can be used directly; deriving it from per-leg entry prices comes with M0-11. `Extreme` is `Bounded { amount, at }`, `Unbounded` or `ModelDependent { low, high }`; `at` is the lowest price at which the extreme is reached. Where the payoff runs along zero for a whole segment, both ends are reported as breakevens. Breakevens off a strike come from a decimal division, so the property check allows 1e-18. Fixture strategies F1, F2 and F4 now live in `vega-testkit::strategies`. |
| 2026-11-27 | M0-11 | Done. The `Pricer` seam (`OptionTerms`, `MarketPoint`, `value`, `greeks`) lives in `vega-analytics::pricer`, with `BlackScholes` (closed form, every option treated as European) as its first implementation; `vega-analytics` now depends on `vega-quant`. `SpotGrid::log_spaced` needs an odd point count so spot is the middle point, and refuses a grid with no width (zero vol or zero time) rather than inventing one; the use case decides what to show on expiry day. Strikes are inserted only if they fall inside the grid, so a far wing cannot stretch the range. `RiskProfile::at(horizon)` validates the date once and returns a `HorizonProfile` with `pnl_at`, `curve` and `breakevens`; options expired by the horizon are valued at intrinsic without calling the pricer; entry cash earns nothing in between, matching the fixtures. It refuses multi-expiry strategies (`MultipleExpiries`) until M2-09 brings `VolDynamics`. Breakevens are sign changes on the grid refined by bisection, so a zero outside the grid is not reported. Added `Strategy::entry_cost()` (net cost from leg entry prices, `None` if any leg is unpriced) and `Money::as_f64()` to the domain. F2's curves at days 0, 15, 29 and 30 on the standard grid are now in `anchors.json` under `f2.curves`. One `verify --full` run failed `m0_07_generator_is_byte_stable_across_runs` because the generator process exited non-zero; it did not recur in nine later runs, and its stderr was not kept, so the cause is unknown. |
| 2026-11-27 | M0-12 | Done. The closed-form `Lognormal` (centred on the forward) lives in `vega-quant::lognormal`, since the design puts densities there; `vega-analytics::stats` re-exports it, and M3-02 puts it behind `DistributionModel`. The forward, vol and time come from the caller: deriving them from a live chain is M1-09's job. Percentile lines are the quantiles at z = ±1 exactly. `probability_of_profit` takes every breakeven plus the P&L function and decides each interval's sign at one test point, so it is exact; zero P&L is not profit. `pop_at_expiry` feeds it M0-10's exact breakevens. Position Greeks are `HorizonProfile::greeks_at(spot)` in screen units; an option expired by the horizon contributes only the slope of its intrinsic value to delta. `expected_move` works in `Decimal` from fresh two-sided mids, so it returns a `Price`. The ATM strike is the listed strike nearest spot on both rights (lower on a tie); the strangles use the next listed strikes outward. Reason codes are `no_atm_quote`, `no_strangle_quote` and `no_such_expiry`. |
| 2026-11-27 | M0-13 | Done. Templates are one `Template` enum (data, as the design asks) with `build(&chain) -> Result<Strategy, TemplateError>`. Every template names its expiry. Each builds one unit; scaling is left to leg editing. `IronCondor` is the sold condor (F1's legs, in F1's order), and equal short strikes are allowed (an iron butterfly). `Straddle` and `Strangle` take a `Direction`. `Vertical` takes long and short strikes, so their order decides bull or bear. `Calendar` is the bought calendar. `CalendarBackRatio` takes explicit contract counts per side. The shape is checked before the chain, so a malformed template reports its shape error even if its strikes are also unlisted. Beyond the three errors listed: `InvalidRatio` (a back ratio needs at least one short and more contracts long than short) and `Strategy` (passed through from `Strategy::new`, which these shapes cannot trigger). Legs carry the chain's own `Contract`, so a non-standard series in the chain would be used as is; M1-07 decides how adjusted series appear in chains. The property check compares every generated template on F3 against an independent validity oracle, and requires at least 50 of its 256 cases to build. |
| 2026-11-27 | M0-14 | Done. Ports `ChainSource`, `Clock` and a third, `AnalysisSink` (where results are published), live in `vega-app::ports`; async methods return `Send` futures. `vega-app` itself has no runtime dependency: Tokio 1.54.1 is a dev-dependency there and a dependency of `vega-testkit`, which now also depends on `vega-app`. `analysis::analyze(request, chain, computed_at)` is the pure central function; `service::Analyzer` wraps it with request generations and checks the generation again under the same lock it publishes under. `AppError` is `Data` (the port's message verbatim), `Invalid` and `Superseded`. Superseded is not a failure, but it is an error variant so callers handle every outcome in one match. Vol, rate and carry yield come in the request as `MarketParams` and are recorded in `ModelAssumptions`, until M1-09 and M2 derive them from the chain. The assumptions label the pricer `Black76`; the code path is the spot-form closed form, which is the same model. The analysis covers single-expiry strategies with horizon = expiry; others are `Invalid` until M2-09. Entry is `Cost(Money)` or `LegPrices`; entry at current mid is not built yet. `computed_at` comes from the `Clock`. Added `vega_domain::market_date`, the New York date of a timestamp, using `chrono-tz` 0.10.4 (new dependency of `vega-domain`). Day counts start from that date, since a UTC date is a day ahead every New York evening. `Extreme`, `PositionGreeks` and `ExpectedMove` now derive `Serialize` (`serde` added to `vega-analytics`). Fakes: `FixedClock`, `FakeChainSource` (with `hold_next()` returning a barrier the test releases), `RecordingSink`. |
| 2026-11-27 | M0-15 | Done. `vega-desktop` lives at `apps/desktop/src-tauri` (a workspace member) on Tauri 2.12.7. It has its own wire types (`dto.rs`, camelCase), so the engine's types never bend to the UI. `bindings.ts` is rendered by the `vega-codegen` binary from `ts-rs` 12 declarations plus generated constants: `STAT_DEFINITIONS` (M0-17's hover text), the payload layout and the command names. `cargo xtask bindings [--check]` writes or checks it and the IPC fixtures, and is a new `verify` step. `analyze` replies with one binary message: `VGA1`, the JSON header length, the header, padding to 8 bytes, then a `VGC1` curve block of grid, evaluated and horizon curves as little-endian `f64`. The IPC fixtures under `fixtures/ipc/` are generated by Rust, not the Python generator, and are byte-stable on Windows only so far. `serde_json`'s `float_roundtrip` feature is on, since its default float parsing is not exact. The shell embeds the synthetic chains and parses them itself, because `vega-testkit` is test-only. Presets on the `test` fixture: iron condor (F1, 1.50 credit), long straddle (F2, 8.00 debit), short strangle 95/105 and bull call 100/105, the last two at mid. For the date control, `vega-app` gained `Entry::Mid` and `AnalysisRequest::evaluate_on`, and `Analysis` renamed `today` to `evaluated` (likewise `breakevens_evaluated`, `pnl_at_spot`); M0-14's tests were updated to match. UI: Node 26, React 19.3, Vite 8.4, Vitest 5.1, TypeScript 7.0, versions saved exactly with a lockfile. `verify` gained `desktop-build`, `ui-typecheck` and `ui-test` steps, runs `npm ci` only when `node_modules` is missing, and runs Vitest with `CI=true` so a missing snapshot fails. `xtask unit` also runs Vitest tests whose names contain the unit ID. CI installs Node. A debug build does not need the UI built; a release build runs `npm run build` first through `beforeBuildCommand`. The app icon is a generated placeholder. |
| 2026-11-27 | M0-16 | Done. `renderChart(ctx, model, viewport)` in `apps/desktop/ui/src/chart/` draws through a `ChartContext` interface, which a real canvas context and the test's `RecordingContext` both satisfy. `layout` (scales and plot area) and `hitTest` are separate pure functions. Scales map with multiply-before-divide, so the plan's exact values hold bit for bit; `d3-scale` only chooses ticks. The y domain always includes zero and is padded by 8%; a flat curve gets a ±1 domain so nothing divides by zero. The distribution layer needs a density, and the UI holds no financial logic, so `Lognormal::density` was added in `vega-quant`. `Analysis.density` carries it on the grid, and the payload's curve block now holds a fourth curve (grid, evaluated, horizon, density); the M0-15 fixtures were regenerated. The band layer draws only when a model supplies one (multi-expiry, M2). Breakevens, percentile lines and spot are drawn only inside the x domain. The draw-call snapshot is `tests/__snapshots__/m0_16_f1_draw_calls.txt`, with numbers at full precision. Shared display formatting (`format.ts`) is fixed to en-US. |
| 2026-11-27 | M0-17 | Done. The screen (`apps/desktop/ui/src/App.tsx` and `src/screen/`) has a symbol bar, a strategy bar (template picker over the fixture's presets, leg chips, and a disabled Review order button until M4), the chart with a hover crosshair, a date control and a stats column. `App` takes an `Ipc` as a prop, so tests pass a fake built from the committed F1 and F2 payloads. It numbers requests and drops any answer that is not the latest, besides the shell's own supersession. The analysis header gained `daysToHorizon`, so the date control's range comes from Rust. Hovering or focusing a statistic shows its `STAT_DEFINITIONS` text and the model assumptions behind it. The stats shown are those that exist so far: POP, ±1σ, expected move, max profit and loss, breakevens, entry, P&L at spot and Greeks; P50, EV, CVaR and buying power arrive with M3 and M4. Check 5: `analyze` budgets are ignored tests named `…_budget_…`, which `verify --full` runs in release mode as a new `budgets` step. Measured medians on this Windows machine: F1 170 µs (budget 2 ms), eight legs 306 µs (budget 16 ms). Check 6, probe, run 27 Nov 2026 on Windows 11 with WebView2 158: `npm run tauri dev` opened the window titled Vega showing TEST 100.00, the four F1 chips, 74.4%, +$150.00, −$350.00 and 93.50 · 106.50, and every chart layer. `npm run tauri` now goes through `scripts/tauri.mjs`, which points the CLI at `../src-tauri`, since the CLI only searches below the current folder. Also fixed the intermittent M0-07 generator failure first seen at M0-11: the `python` on PATH here is a pyenv-win batch shim that occasionally fails when started many times in parallel. xtask now asks the shim once for the real interpreter and runs that directly, and a generator failure now reports its exit status and output. |
| 2026-11-27 | M1-01 | Done. `vega_alpaca::mapping` has `snapshots_page`, `contracts_page` and `account`. Each takes one response body and returns domain values (`OptionSnapshot`, `ListedContract`, `AccountFigures`, with paged results in `Page { items, report, next_page_token }`). The DTOs (`dto.rs`, private) declare only the fields used, each as optional; the mapper decides what is required and names a missing field by its path in the payload, in Alpaca's own names (`snapshots.<symbol>.latestQuote.bp`, `option_contracts[2].strike_price`). `MappingError` is `{ field, problem }`, where the problem is `Missing`, `Invalid(why)` or `Malformed(message)`. A body that is not JSON, or a value of the wrong JSON type, is reported on field `payload` because serde gives no path. One bad record fails its whole page; only a record whose symbol will not parse is skipped and counted. Required fields: `latestQuote` with `bp`, `ap` and `t`; `greeks` and `impliedVolatility` are optional, but when `greeks` is present all five are required; contracts need `symbol`, `underlying_symbol`, `expiration_date`, `type`, `style`, `strike_price`, `multiplier` and `deliverables`, so M1-02 must request them with `show_deliverables=true`; the account needs `cash`, `equity`, `last_equity` and `buying_power`, and `options_buying_power` is optional. A contract is `Standard` only with exactly one deliverable, of type `equity`, of 100 shares of the underlying; anything else, including an empty list, is `NonStandard`. `size` is not even declared, and the multiplier comes from `multiplier`. `Deliverable` was not extended. A contract's symbol is cross-checked against its expiry, type and strike fields, and a mismatch is `Invalid` on `symbol`. `Contract.underlying` is `underlying_symbol`, so a `UVXY1` series maps to underlying `UVXY` with root `UVXY1`. Prices arrive as JSON numbers; `rust_decimal` turns the parsed f64 into its shortest decimal, and `serde_json`'s `float_roundtrip` is on in this crate, so `1.4` maps to exactly 1.4 (a seeded property check of 512 cases covers up to six decimals). Vendor IV and greeks travel on `OptionSnapshot` in Alpaca's units, unconverted; how they reach chains is for M1-07. `AccountFigures` is an adapter type; M1-06 builds balances and day P&L on it. Account identifiers are not declared, so they are never held. Payload files are hand-written in `fixtures/alpaca/` (with a README); `goldens` neither writes nor checks them. Field names and types were checked against Alpaca's API reference on 27 Nov 2026: snapshot prices are numbers, contract and account figures are strings, `deliverables` is present only with `show_deliverables=true`, and a cash deliverable has no `asset_id`. Open for M1-10: whether a contract with no quote omits `latestQuote`, which would currently fail its page. New dependencies: `serde`, `serde_json`, `thiserror`; `proptest` for tests. |
| 2026-11-27 | M1-02 | Done. `vega_alpaca::rest::RestClient` has `option_chain`, `option_contracts` and `account`; paged calls follow `next_page_token` and return a `Listing { items, report }` in page order. The client builds every request in full, auth headers included, and sends it through a small `http::Transport` trait: `ReqwestTransport` in production, and in tests an in-memory server (`tests/support/`) that records each request with its virtual arrival time. So the "local mock server" is in-process, not a socket. Under Tokio's paused clock a real socket is not deterministic: the clock auto-advances while bytes are in flight, so a pending limiter or connection-pool timer can fire mid-request. One extra test sends through `ReqwestTransport` to a loopback socket on the real clock and proves the request line, query and both headers reach the wire. The limiter is a sliding window (at most N grants in any 60 s), not a token bucket, which would let the 50 extra calls of check 4 through within the first minute. Waiters are served in arrival order, and dropping a waiting call leaves the record intact. Data and trading hosts have separate limiters; both default to 200 a minute (the free data plan's limit; Algo Trader Plus can set 10,000). Retries cover 429, 5xx and no response, with waits of 1, 2, 4 and 8 s (doubling, capped at 16 s, no jitter) over 5 attempts; `Retry-After` is not read. Only `GET` exists, so retrying is always safe; M4's order calls must not reuse this blindly. Beyond the checks: 401 and 403 are `Unauthorized` and other 4xx are `Rejected` with Alpaca's message, neither retried; a page that does not map is `Mapping` and is not retried; a page token that comes back twice stops with `PageLoop`. Keys are `ApiKeys`, defined in this crate (`Debug` prints `***`, with no `Display` or `Serialize`), until M1-05's `Credentials` replaces or wraps them. Header values are also marked sensitive for reqwest. Base URLs are passed in, and choosing the paper or live trading host is M1-05's job. The chain feed is configurable and defaults to `opra`. Contract requests always send `show_deliverables=true`, `limit=10000` and an explicit expiry range, because Alpaca otherwise defaults `expiration_date_lte` to the coming weekend. Logging uses `tracing`: one debug line per request, info per retry and warn on failure, never headers. Check 5 lives in its own test binary (`m1_02_secrets.rs`): `tracing` caches whether a log site is enabled when any thread first reaches it, so a parallel test with no subscriber had switched the client's log sites off and left the captured logs empty. The test also asserts the logs are not empty, and failed as it should when header redaction was disabled. New dependencies: `reqwest` 0.13.5 with `native-tls` (the default rustls build needs aws-lc-rs and a C toolchain), `tokio` (`sync`, `time`), `tracing`, `url`; `tracing-subscriber` 0.3.23 for tests. `openssl` appears in `Cargo.lock` for Linux targets only and is not built on Windows or macOS. |
| 2026-11-27 | M1-03 | Done. `vega_alpaca::stream::QuoteStream::run(symbols, sender)` waits for the welcome, authenticates, subscribes to quotes and sends a `QuoteUpdate` (new in `vega-domain`, since M1-04 in `vega-app` consumes it) for every `q` message. It returns `Ok` once the receiver is dropped, or a `StreamError` when the server says something reconnecting cannot fix: 402 is `AuthFailed`, and every other code is `Rejected { code }` (406 connection limit, 409 feed not in the plan, 405 symbol limit, 412, 413, 400, 410). 404 (auth timeout), 407 (slow client) and 500 reconnect. Lost connections are reopened indefinitely, waiting 1 s, doubling while attempts keep failing (capped at 30 s), and back to 1 s after a connection that got as far as subscribing. Each reconnect subscribes to the same symbols again. Connections come from a `Connector` trait, as with M1-02's transport: `WebSocketConnector` (tokio-tungstenite 0.30, native TLS) in production, and in tests a mock server speaking the real websocket protocol through tokio-tungstenite over in-memory pipes, so backoff timing is exact on the paused clock. One extra test connects the real connector to a loopback server. Protocol facts checked against Alpaca's docs on 27 Nov 2026: the URL is `wss://stream.data.alpaca.markets/v1beta1/{opra,indicative}`; every server frame is an array; control messages arrive one per frame and quotes may be batched. The client sends `Content-Type: application/msgpack` on the upgrade request, because error 412 names it as the way to ask for msgpack. The docs type `t` as RFC 3339 text but show only JSON, while Alpaca's SDKs read the msgpack timestamp extension; both are accepted (extension forms of 4, 8 and 12 bytes), and a recorded frame should settle which is sent. M1-10 records REST payloads only, so a stream recording would need a new probe unit. Prices are read as the decimal written, whether sent as f64, f32 or an integer. A frame that is not a msgpack array, a text frame, or a quote with a missing or bad field (symbol, price, time, a negative price) is skipped and counted in `StreamStats::malformed`. `select_quote_symbols(legs, candidates, forward, limit)` keeps every leg, then fills up to the limit with the candidates whose strikes are nearest the forward. Ties in distance go to the earlier expiry, then the lower strike, then calls; the result is sorted the same way and does not depend on input order (32 seeded shuffles). More legs than the limit, or more than 1,000 symbols passed to `run`, is `TooManySymbols`, refused before connecting. Found while testing: a consumer that dropped its receiver while quotes were still buffered left the stream connected forever, since no later send failed. `run` now also watches for the receiver closing while reading and while backing off. Deferred: there is no liveness timeout (Alpaca documents no heartbeat), so a silently half-open connection is noticed only when TCP gives up; and the symbol set is fixed for the life of `run`, so changing it is M1-07's job. New dependencies: `tokio-tungstenite` 0.30.0, `rmpv` 1.3.1, `futures-util`; Tokio gained `macros` and `net`. |
| 2026-11-27 | M1-04 | Done. `vega_app::market` has two parts. `MarketState` is plain state: built from a `ChainSnapshot`, it applies `QuoteUpdate`s and hands out a new immutable `Arc<ChainSnapshot>` only when something changed since the last one. `coalesce(state, updates, window, sink)` is the task that owns it and publishes through a new `SnapshotSink` port. The first update that changes something opens a window (`SNAPSHOT_WINDOW`, 100 ms); when it closes, one snapshot holding everything applied meanwhile is published, so bursts never produce more than one snapshot per window and the first arrives 100 ms after the first change. Updates that change nothing open no window, and a change still pending when the stream ends is published before the task returns. An update is matched to its row by OCC root, expiry, strike and right. Only standard contracts can be updated, because an adjusted series trades under another root (`UVXY1`) that `Contract` does not record; its updates count as outside the chain until M1-07 decides how adjusted series appear. An update stamped earlier than the held quote is ignored and counted; one at the same instant replaces it, so the later arrival wins. `MarketStats` counts updated, outside-chain and older updates. A snapshot's `as_of` is the latest moment any of its quotes describes, so it needs no clock; spot stays the chain's until the underlying is streamed. Snapshots are rebuilt through `ChainSnapshot::new`, which costs a sort of the chain per window; no domain change was needed. `vega-app` now has Tokio as a normal dependency (`macros`, `sync`, `time`; no runtime), which the dependency rules allow since only domain, quant and analytics are pure. The tests run on the paused clock. Tokio's timers tick in whole milliseconds, so check 1 sends its 1,000 updates ten per millisecond from 0 to 99 ms. |
| 2026-11-27 | M1-05 | Checks 1 to 4 pass; check 5 is a probe for the account owner: `cargo test -p vega-desktop --test m1_05_secrets -- --ignored probe`, which writes, reads and deletes a dummy entry under the keychain service `vega-probe`. The unit is ticked once it passes. `Environment` (`Paper` by default, `Live`) is in `vega-domain`, as DESIGN section 5 lists it. `vega-app` gained a `SecretStore` port (`get`, `set`, `delete`; deleting a missing key succeeds) and `secrets::Credentials`. `Debug` and `Display` print `***`, and it implements neither `Serialize` nor `Deserialize`; check 2's compile-fail half is a `compile_fail` doctest on `secrets::m1_05_credentials_cannot_be_serialised`, next to a doctest that compiles the same lines for a serialisable type, and it failed as it should when `Serialize` was derived. Pairs are stored per environment under `alpaca.<environment>.key_id` and `….secret_key`; finding half a pair is an error. `Credentials` replaces M1-02's `ApiKeys` everywhere in `vega-alpaca`, which now depends on `vega-app` (allowed) and re-exports it. `RestConfig::alpaca(environment)` uses `https://data.alpaca.markets` and the trading host for that environment (`trading_url`). `vega-testkit` has `MemorySecretStore`. In `vega-desktop`, `secrets::KeyringStore` uses `keyring` 4.2.0 with its default (v1-compatible) API: Credential Manager on Windows, Keychain on macOS. The Linux store crates it brings appear in `Cargo.lock` but are not built here. `startup_credentials(store, environment, dir)` looks in the keychain first. Failing that, in debug builds only and for paper only, it reads `APCA_API_KEY_ID` and `APCA_API_SECRET_KEY` (Alpaca's own variable names) from `.env` in `dir`. Live keys never come from a file, and other lines are skipped unread. The reader is compiled out of release builds. Check 4 is proved both ways: debug tests read a temporary `.env`, and `m1_05_release_build_ignores_dotenv` exists only in release builds and is run by `verify --full`. That release step (formerly `budgets`) now runs ignored tests named `…_release_…` as well as `…_budget_…`, at no extra build cost. The release check failed as it should when the debug-only gates were removed. Nothing is wired into the running app yet: M1-06 connects the account call, and the screen to enter and save keys comes with it or with M1-07. `CLAUDE.md` describes the release step. |
| 2026-11-27 | M1-05 | Done. Check 5, probe, run 27 Nov 2026 on Windows 11 at the account owner's request: `m1_05_probe_keyring_round_trip` wrote, read back and deleted a dummy value under the service `vega-probe` through Windows Credential Manager, and `cmdkey /list` afterwards showed no `vega-probe` entry left. The account owner has renamed the variables in `.env` to `APCA_API_KEY_ID` and `APCA_API_SECRET_KEY`; the file itself was not opened. |
| 2026-11-27 | M1-06 | Done. `vega-app` gained an `AccountSource` port and `Balances`: net liquidation, day P&L, cash, buying power, and options buying power as `Stat<Money>`, unavailable with reason `not_reported` when Alpaca leaves it out or sends null. `vega_alpaca::mapping::balances_of` takes net liquidation as Alpaca's `equity` and computes day P&L as `equity − last_equity` in decimals. `RestClient` implements `AccountSource`, and a REST failure becomes a `PortError` carrying `RestError`'s words, never the keys. The shell gained `load_account`, which returns `AccountView { environment, balances }`, with `balances` null when no keys are saved. `Shell` is now generic over its account source (`NoAccount` by default, so the fixture shell and code generator are unchanged). The app starts on paper and connects through `startup_credentials` (the keychain, then `.env` in debug builds) to a `RestClient` over `ReqwestTransport` with a 30 s timeout. A keychain or HTTP-client failure is reported on stderr and treated as no keys, never stopping the app. `secrets::dev_dotenv_dir` became `dotenv_dir`, which is empty in release builds so they embed no build-machine path. `vega-desktop` now depends on `vega-alpaca`. The UI's `Ipc` gained `loadAccount`, and `TopBar` sits above the symbol bar with the environment badge (shown even while loading; live is red), then "Net liq $…" and "Day ±$…", or "No API keys saved", or "Account unavailable" with the reason on hover. The account loads independently of the chart, so a failure there never blocks the risk screen. Check 3 reads `fixtures/ipc/account.json`, which `cargo xtask bindings` now generates from `fixtures/alpaca/account.json` through the adapter's mapping and the shell's command, so the UI test covers the whole path from Alpaca payload to text. The UI checks are Vitest tests named `M1-06 …`. Not checked: the app has not been run against Alpaca with the account owner's keys; that is the first live call, and it has no probe of its own (M1-10 records payloads). |
| 2026-11-27 | M1-06 | First live call, 27 Nov 2026 on Windows 11, at the account owner's request: `npm run tauri dev` read the paper keys from `.env` and called Alpaca's paper `/v2/account`, with no errors logged. The account owner confirmed the top bar showed the Paper badge, "Net liq $100,000.00" and "Day $0.00", which is correct for an untouched paper account. A zero day P&L is shown without a sign. |
| 2026-11-27 | M1-07 | Done. Three open questions were settled with the account owner before any code: M1-07 fetches spot itself (check 6 added); adjusted series travel beside the chain, not in it; legs clicked in the drawer are built but not analysed, which is new unit M1-12 (after M1-09, whose ATM IV a live analysis needs). `vega-app::chain` holds the use case. A new `LiveChainSource` port returns a `ChainListing`: everything the broker lists, in any order, standard and adjusted mixed, each entry with its OCC symbol. `build_chain` puts the standard contracts into a `ChainSnapshot` and the non-standard ones into `LiveChain::nonstandard`. That list is the flag: each entry keeps its `Deliverable::NonStandard` and its `UVXY1` symbol, ordered by expiry, strike, right and symbol, and it is empty unless `Series::All` is asked for. The split is by deliverable, not by root. `ChainSnapshot` and `Contract` were not changed, so an adjusted series still cannot sit in a snapshot, which is what keeps it out of templates and analysis. `LiveChains` holds the last chain per underlying. Its first load is kept as is; every later load is a refresh, merged by `chain::merge`. The merged chain lists exactly the refresh's contracts (vanished ones gone, new ones in their ordered place), and a contract in both keeps the later-stamped quote, the same rule as M1-04, so a poll cannot overwrite a newer streamed quote once streaming is wired. Spot is the refresh's. In `vega-alpaca`, `RestClient::stock_snapshot` reads `GET /v2/stocks/{symbol}/snapshot` (schema checked against Alpaca's docs on 27 Nov 2026) and takes spot as `latestTrade.p`. `RestConfig::stock_feed` defaults to `sip` to match the `opra` option default; both need Algo Trader Plus, and `iex` is the only stock feed open to every plan. `chain_listing` fetches the option snapshots and the stock snapshot concurrently, then the contracts for exactly the snapshots' expiry range (none when the chain is empty). `mapping::chain_listing` joins them on the OCC symbol: a snapshot with no listed contract, or a contract with no snapshot, is left out and counted in `JoinReport`, which is logged at debug level. A listing is dated by its latest option quote, and by the trade only when there are none, because an after-hours stock trade would make every option quote look stale. The shell gained `load_chain` (`{ underlying, includeNonstandard }` → `ChainView`): one row per strike with the call and put cells (OCC symbol, bid, ask) and a `nonstandard` list. With no keys it answers `no API keys are saved for paper`. `RestClient` serves both the account and the chain, through the shell's one `account` connection. New hand-written payloads `fixtures/alpaca/chain_snapshots.json`, `chain_contracts.json` and `stock_snapshot.json` describe one consistent UVXY chain, and `cargo xtask bindings` now also generates `fixtures/ipc/chain.json` from them through the adapter and the command. The UI gained a Chain button in the symbol bar and a right-hand drawer (`ChainDrawer`): symbol, Load, an "Adjusted series" checkbox, Refresh, and a refresh every 30 s while open. The grid is virtualised by hand, with no new dependency: fixed 26 px rows, only those in view plus 8 either side rendered, and a 480 px viewport assumed until measured (jsdom has no layout). Clicking an ask adds +1 and a bid −1. A repeat click on the same contract nets with it, and a leg that nets to zero is removed. Legs from another underlying start a new draft. Adjusted rows are hatched, read "close only" and have no buttons. Drawer legs show as "Live legs" chips in the strategy bar with a clear button, and the chart still shows the fixture analysis until M1-12. Not built: vendor IV and greeks are still not carried into the chain or drawer, streaming for the legs in view is not wired, and the contracts call is repeated on every refresh (2 trading calls a minute at the 30 s refresh). Not checked: no live call to Alpaca's chain or stock endpoints has been made; whether `/v1beta1/options/snapshots/UVXY` and `underlying_symbols=UVXY` include `UVXY1` series is for M1-10's recording to show. |
| 2026-11-27 | M1-09 | Done, ahead of M1-08 at the account owner's choice. M1-08's `atm_iv_series` needs an ATM IV per archived day, which nothing computed before this unit. M1-08 now Needs M1-09 and moves below it on the board. `vega_analytics::baseline` has the figures. `atm_iv(chain, expiry, rates, stale_after)` reads the out-of-the-money side: the put at the highest strike at or below the forward and the call at the lowest strike at or above it, each solved with M0-09's European solver from a fresh two-sided mid, then interpolated linearly in strike at the forward. When the forward is a listed strike, the vol is the mean of that strike's put and call vols. The forward is spot × e^((r − q)t) from `Rates` the caller passes, and t is calendar days from the chain's New York date over 365. Reasons: `no_atm_quote` (a bracketing quote missing, not two-sided or stale, or the forward outside the strikes), `no_implied_vol` (a mid the solver rejects), `expired` (zero days or fewer) and `no_such_expiry`. `constant_maturity_iv(points, days)` interpolates σ²t linearly in time between the bracketing maturities. Outside them the nearest maturity's vol is used unchanged (flat extrapolation), and with no usable point the reason is `no_atm_iv`. `baseline(chain, rates, stale_after)` gives every expiry's days, ATM IV and M0-12 expected move, plus the 30-day IV. The goldens generator gained the `m1_09.cm30_dec_1_00_jan_0_80` anchor (0.900555384194). Check 3 lists F3 through a broker fake and `LiveChains`, and its expected move equals M0-12's exactly. The shell computes the baseline in `load_chain` with `LIVE_RATES` (r = 0.04, q = 0), a placeholder until M2-01's rate table. UVXY pays no dividend, and its borrow cost waits for M2-04. `ChainView` gained `iv30` and `assumedRate`, and each expiry gained `days`, `atmIv` and `expectedMove`. The drawer's status line shows "IV30 …" (the rate in its tooltip), and each expiry heading reads like "2026-12-18 · 21d · IV 103.3% · EM — · 3 strikes"; the payload fixture chain has too few strikes for an expected move. Vols are European, so American puts read slightly high until M2-02 and M2-03. |
| 2026-11-27 | M1-08 | Done. `vega_desktop::store::Archive` keeps chains in SQLite through `rusqlite` 0.43 with SQLite bundled, so the app needs no system library (it compiles with the MSVC tools already present). The schema version is SQLite's `user_version`; each migration runs in one transaction with its version bump, a file from a newer build is refused (`NewerSchema`), and reopening a current file leaves it byte for byte unchanged. Schema 1 has four tables. `snapshots` holds underlying, as-of in nanoseconds, New York date, spot, the rate and carry yield assumed, and the 30-day IV or its reason, unique on (underlying, as-of). `expiries` holds days, ATM forward and vol, or the reason. `quotes` holds every contract's terms with bid, ask and quote time. `archive_runs` holds one row per underlying and day. Decimals are stored as text, so they read back equal and written the same way; vols are REAL, so they read back bitwise; times are integer nanoseconds. `archive(chain, baseline, rates)` writes everything in one transaction. An (underlying, as-of) already held is `AlreadyArchived`, and nothing is written. Figures whose expiries are not the chain's are refused. `read` rebuilds the `ChainSnapshot` and the figures. `atm_iv_series(underlying)` gives one `(date, Option<f64>)` per New York day with an archived chain, ascending. The value is the 30-day IV of the day's latest chain that has one, and `None` when none of that day's chains has one. Check 6 injects the failure with a SQLite trigger on the Dec 30 put, after the snapshot row, both expiries and more than 60 quotes in the same transaction, and compares every row of every table before and after. `vega_desktop::archive` is the job. `due(now, last_run)` is true Monday to Friday at or after 16:15 New York time, once per day; weekends never run. `run_due` loads each watched underlying (`WATCHED`, just UVXY until a settings screen exists) through `LiveChains`, takes its M1-09 baseline at `LIVE_RATES`, archives it and records the run. A failed load or write records nothing, so the next tick retries; with no keys nothing is due. A holiday does run, but the chain still carries the last session's as-of time, so it is kept once; a day the app is not open after 16:15 is missed. The app opens `vega.sqlite` in its data folder at startup and checks every 60 s. A failure to open is reported on stderr and the app carries on without an archive. `Analyzer` gained `clock()`, and `Shell` gained `clock()`, `account()` and `live()`. New dependencies of `vega-desktop`: `rusqlite`, `chrono-tz` 0.10.4 (as in `vega-domain`) and `tokio` (`time`); `tempfile` and `vega-testkit` for tests. Not checked: the job has not run in the live app, and the archive has no viewer yet. |
| 2026-11-27 | M1-10 | Done. The account owner ran `cargo run -p vega-alpaca --example record -- UVXY` on paper on 27 Nov 2026, with OPRA options, SIP stock and no errors. The example wraps `ReqwestTransport` in `vega_alpaca::record::RecordingTransport`, which keeps every response. It saves each 2xx body as sent, except `account.json`, whose `id` and `account_number` are replaced (`redact_account`). It refuses to write a body that contains either key or anything `record::scan` flags (key-ID, secret-key and account-number shapes, or an unredacted `account_number`/`account_id`; option symbols and page tokens are passed). Keys come from the environment, else from `.env`'s two key lines. **Contracts returned: 2,094** (one page, `show_deliverables=true`, expiries 2026-11-27 to 2029-01-19). **Non-standard: 182**, all root `UVXY1` (Jan 2027 and Jan 2028), each delivering 20 UVXY shares and no cash; the hand-written fixture's 10 shares plus cash is a valid test case but not what UVXY lists today. **Snapshots: 2,098** over 3 pages of at most 1,000; **1,323 lacked vendor greeks**, and exactly those also lacked IV. When missing, `greeks` and `impliedVolatility` are absent rather than null. Every 0DTE contract (2026-11-27) lacked them; elsewhere the gaps are spread evenly between in- and out-of-the-money strikes. Four snapshots had no listing (UVXY Jan 15 2027 calls and puts at strikes 1 and 2), and no listed contract lacked a snapshot. M1-01's open question is settled for this chain: every snapshot carried `latestQuote` (none had both sides zero), so nothing failed to map; 605 had no `latestTrade`. The recorded files are under `fixtures/alpaca/recorded/` (about 2.3 MB). Checks are in `crates/vega-alpaca/tests/m1_10_recorded_payloads.rs`. Check 1: every recorded page maps; M1-01's unknown-fields and missing-required-field tests rerun on real records; and the pages join into a live chain through `build_chain`. Check 2: every file scans clean, and the account's identifiers are the placeholders. Check 3: `UVXY_summary.json`'s counts match the pages. Five more tests cover the scanner, the redaction and the recording transport. |
| 2026-11-28 | M1-12 | Done, while M1-11 waits for the account owner to submit its order in regular hours. `AnalyzeRequest` is now `{ source, evaluateDays }`, where `source` is a tagged `AnalysisSource`: `fixture { fixture, preset }`, unchanged in behaviour, or `live { underlying, legs: [{ symbol, quantity }] }`, with OCC symbols and signed contract counts. `AnalysisView.source` echoes it in place of `fixture` and `preset`. Explicit legs replace only the live source's preset; fixture presets keep their own entries, so M0-17's figures are unchanged. `commands::resolve` returns `Resolved { request, live_chain }` and checks every live leg before any analysis, refusing with its reason: a symbol that does not parse, an adjusted root (`UVXY1…`, which does not deliver 100 shares), a root other than the underlying, a contract missing from the chain last loaded (named with that chain's as-of time), or a zero quantity. A live request also needs a loaded chain (otherwise a `data` error says to open the chain), at least one leg, and a single expiry: `analyze` still refuses more than one expiry until M2-09, so a calendar from the drawer is refused with that reason. Live legs are entered at mid (`Entry::Mid`) on `LiveChains::latest`, the chain the drawer last loaded, merged refreshes included. Their vol is M1-09's ATM IV for that expiry at `LIVE_RATES`; an expiry without one is refused, naming the reason code. `Analyzer::analyze_on` runs a request on a chain the caller holds, under the same request generations as `analyze_strategy`. In the UI, while the draft has legs they are what is analysed: the template picker shows "Live legs", the symbol bar shows the live underlying, spot and chain time with "Live chain", and changing the legs resets the date control to today. Picking a template clears the live legs. A refused request shows the shell's reason with no chart, so another strategy's figures never sit under the error. The code generator gained `live_shell`, `live_request` and `fixtures/ipc/live_analysis.bin`, a Dec-18 25/30 call spread on the M1-07 fixture chain (entry $101.50, σ 103.3%); the f1/f2 payloads changed only by the echoed source. Checks: Rust in `apps/desktop/src-tauri/tests/m1_12_live_analysis.rs` (6), Vitest `M1-12 …` in `tests/chain.test.tsx` (3), and M0-17's five still pass. |
| 2026-11-28 | M2-01 | Done. `vega_quant::rates::RateCurve::new(table)` takes (tenor days, continuously compounded rate) pairs in any order and sorts them; an empty table is `Empty`, a repeated tenor is `DuplicateTenor { days }`, and a NaN or infinite rate is `NonFiniteRate { days }`. `rate(days)` is linear in rate between tenors and flat before the first and after the last; it passes exactly through every point. `discount(days)` is e^(−r·t) with t = days / 365 (ACT/365, as elsewhere), so {30: 0.040, 90: 0.042} discounts 60 days at 0.993282934988. `RateCurve::flat(r)` is a one-point curve. Days are `f64`, so fractional tenors work. Nothing uses the curve yet: the shell's `LIVE_RATES` stays a flat 4% until M2-04 builds forwards on a curve, and where the table comes from (hand-kept config or a Treasury feed, DESIGN open question 4) is still open. |
| 2026-11-28 | M2-02 | Done. `vega_quant::american` prices American options on a Leisen–Reimer tree (Peizer–Pratt inversion, method 2; odd step counts). Each step's node prices are `spot·dⁱ·(u/d)ʲ` from powers computed once, so the inner loop has no carried dependency, and it uses a plain comparison rather than `f64::max`, whose NaN rule blocked vectorising (18.0 ms → 13.7 ms on the budget). `value` returns intrinsic with no time left and the better of intrinsic and European with no vol. It returns Black-Scholes in closed form where early exercise is never optimal: a call with carry yield ≤ 0, or a put with rate ≤ 0. Otherwise it returns the **Richardson extrapolation of two trees**, `steps` and `(steps/2)|1`, as (n·V(n) − m·V(m))/(n − m), floored at the European and intrinsic values. The plain tree does not meet check 5: with early exercise its error falls only as 1/n, giving 1.28e-2 per 100 of spot at 201 steps and 3.32e-3 at 801 on the grid's long-dated deep put. QuantLib's own Leisen–Reimer tree is 2.7e-3 off there at 801. Extrapolated, the worst errors are **1.83e-3 at 201 steps and 4.64e-4 at 801**, inside the 2e-3 and 5e-4 limits but with thin margins (9% and 7%). A control variate (adding back Black-Scholes less the same tree's European value) did not help, since the error is in the exercise boundary. A tree whose branch probabilities round to within 1e-9 of certainty (deep in or out of the money at low vol, e.g. d₁ ≈ 74) is `Err(Lopsided)`; found by check 4, where it made the extrapolation overshoot to 40.108 against 40.054. `value` then uses the deterministic limit, max(European, intrinsic). Check 1: 6.090405 (the plain tree gives 6.088806). Check 3: 4.709966 against the European 4.545026. Check 4 compares with 1e-9 of rounding noise allowed. `american::greeks` uses finite differences on `value`: spot ±½%, vol ±1 point, rate ±1 bp, theta over one day; it matches Black-Scholes within 1e-3 where exercise is never early. `vega_analytics::pricer::LeisenReimer { steps }` (default 201) implements `Pricer`: American terms on the tree, European in closed form. Nothing uses it yet; the analysis still prices with `BlackScholes`. **Reference grid:** QuantLib 1.44 was installed for the account owner (`pip install --user QuantLib==1.44`, the cp39-abi3 Windows wheel). `tools/goldens/quantlib_american.py` writes `fixtures/quantlib/american_grid.json`: six markets × five strikes (80–120% of spot) × call and put, at days/365. It is committed and not part of `cargo xtask goldens`, so `verify` never needs QuantLib; it takes about two minutes. Each value is QuantLib's finite-difference engine Richardson-extrapolated from 4000² and 8000² grids. The script refuses to write unless the extrapolation one grid coarser agrees within 5e-5 per 100 of spot (worst 3.4e-5) and QuantLib's Leisen–Reimer tree at 4,001 steps agrees within 1e-3. That tree is only a coarse check: it jumps by about 1e-3 at 8,001 and 16,001 steps even on an at-the-money put that is never exercised early, where the finite differences match the European closed form to 1e-7. Check 6: 1,200 put valuations (both trees each) at 201 steps take a median of 13.7–14.0 ms in release against 16 ms. New dev-dependency: `serde_json` in `vega-quant`. |
| 2026-11-28 | M2-03 | Done, with check 3 reworded at the account owner's choice (below). `vega_quant::american::implied_vol(right, price, market, strike, years, steps)` returns the `Solution { vol, evaluations }` at which M2-02's `american::value` reproduces the price, reusing M0-09's `ImpliedVolError`. It refuses a price at or above the share (calls) or strike (puts), below intrinsic, or at or below the value at σ = 1e-6 (`NoTimeValue`: the price leaves no time value to explain, as for a put at intrinsic). The European implied vol of the same price is an upper bound, since American ≥ European. One Newton step down from it with the European vega usually lands just below the root, stepping down further (doubling) if not. Brent's method then closes the bracket to 1e-10 × max(spot, strike) in price, with at most `MAX_IV_EVALUATIONS` = 40 Brent valuations. Without a usable European vol it steps up from 1.0, doubling, to a ceiling of 20. Check 1: all 60 QuantLib-grid cases have vega ≥ 0.05, and all recover σ within 1e-5, using at most 11 American valuations each. **Check 3 as first written could not pass.** F3's mids are European Black-Scholes values by design, and the American put is worth more by its early-exercise premium (up to 0.19 here). So European put mids invert below 1.00 (0.9999 far out of the money, 0.83 at the Jan 43 put), and the Jan 44–50 put mids are below intrinsic. It now reads: F3's two-sided calls with vega ≥ 0.5 invert to 1.00 (±1e-3); each put mid inverts below 1.00 to the σ at which the American value equals the mid (within 1e-8), with the shortfall growing with strike; and a mid below intrinsic is `BelowIntrinsic`. Result: 59 calls within 7.1e-7 of 1.00, 52 puts below it, and the 7 Jan puts below intrinsic. F3 and every earlier anchor are unchanged. Nothing uses the American IV yet; M2-04 builds implied forwards and borrow on it. |
| 2026-11-28 | M2-04 | Done. `vega_analytics::forward::implied_forwards(chain, curve, stale_after)` gives each expiry an `ExpiryForward { expiry, days, rate, carry_yield: Stat<f64>, forward, assumed, pairs }`, with the rate read from M2-01's `RateCurve` at the expiry's days. For each pair, a call and a put at one strike, both two-sided and fresh, the carry is the q at which the call's and the put's American implied vols (M2-03, 201 steps) agree. Raising q raises the call's IV and lowers the put's, so the gap is monotone. A side priced at or below its no-vol value counts as a gap of the right sign, so the bracket still closes. Each pair is bracketed outward from a European parity guess, K + e^(rt)(C − P), doubling within ±5, and closed with Brent's method to 1e-6; Brent moved from `american` to a shared `vega_quant::roots::brent`. The six pairs nearest the median parity forward are tried. The expiry's q is the median of those that yield one, so one bad quote cannot move it. With fewer than three, `carry_yield` is `Unavailable(too_few_pairs)`, the forward is spot·e^(rt), and `assumed` is true. Check 1 (an American chain built in the test at r 0.04, q 0.30, σ 1.0, quoted a cent either side) recovers q = 0.30000 on both expiries from six pairs. Check 2: F3's q is −0.00243 (Dec) and −0.00284 (Jan), with forwards 23.4672 and 23.5450 against 23.4639 and 23.5360. That is inside ±0.01, but the Jan margin is thin, and the residual is F3 being European: its put mids lack the early-exercise premium, which reads as a slightly negative carry, as in M2-03. Check 3 corrupts one pair by +0.50 (the Dec 23 and 24 call, then put, on the synthetic chain, and F3's Dec 23 call); the same tolerances hold. The four M2-04 tests take 0.7 s in a debug build. Nothing uses the forwards yet: the baseline and the shell still assume `LIVE_RATES` (4% flat, no carry). |
| 2026-11-28 | M2-05 | Done. `vega_quant::arbitrage` works on European call prices: each expiry is a `Slice { years, forward, discount, quotes: [BandQuote { strike, bid, ask, mid }] }`, and a put enters by parity through `call_equivalent` (C = P + D·(F − K)). Turning American quotes into European ones is left to the vol surface. Every condition is one linear row Σ a·C ≥ b, shared by the detector and the repair. Bounds: D·(F − K)⁺ ≤ C ≤ D·F. Vertical: the call falls between neighbouring strikes, by at most D per unit of strike. Butterfly: the slope between neighbours never decreases. Calendar: at a far quote's forward moneyness m = K/F, its normalised price C/(D·F) is at least the nearer expiry's value there. That value is bounded from below by extending the chords of the near quotes either side, which convexity guarantees, so a calendar violation is always real. Chords extended more than 10× their width are skipped. `violations(slices, prices, tolerance)` lists each broken row as a `Violation { kind, points: [Point { slice, strike }], amount }`. `repair` minimises Σ|C − mid| with C = mid + up − down, up ≤ ask − mid and down ≤ mid − bid. It uses `microlp` 0.7.0 (pure Rust, 2026-10-30; 0.8.0 was under two weeks old) with its feasibility tolerance at its 1e-10 minimum, and clamps the results into their bands. Mids that already break nothing are returned as they are, without a solve. Malformed slices (expiries or strikes out of order, a mid outside its band, a non-positive forward) are `Invalid`; an infeasible LP is `Infeasible { violations, prices }`, with the mids' violations and the mids untouched. Tests use F3 as call prices: calls at and above the forward, puts below it through parity, two-sided quotes only. Check 1: no violations and no change. Check 2: the Dec 30 call +0.20 breaks two conditions, the 29/30/31 butterfly and the 29/30 vertical (0.70 against 0.64); both involve strike 30. Check 3: repaired prices break nothing at 1e-9, stay inside their bands, and only the Dec 30 call moves, by the golden 0.185603. That golden is computed in `generate.py` (`m2_05.dec30_bump_0_20_optimum`) from the quote mids as the bumped mid less the average of its neighbours: lowering it mends the butterfly at half the cost of raising both. Check 4: the same bump with a band of ±0.01 is `Infeasible`, and every listed violation involves strike 30. Check 5: Jan σ at strike 24 set so its total variance is 20% below Dec's gives calendar violations, all at that Jan quote, while flat σ = 1 on both gives none. New dependency: `microlp` (with `sprs`, `log`, `web-time`) in `vega-quant`. |
| 2026-11-28 | M2-06 | Done. `vega_quant::essvi::calibrate(slices)` fits one `Essvi { theta, rho, psi }` per `SliceQuotes { years, quotes: [VolQuote { log_moneyness, bid, ask, mid }] }` (European implied vols), in expiry order. w(k) = ½(θ + ρψk + √((ψk + ρθ)² + θ²(1 − ρ²))). The slice is anchored at the quote nearest the money: given ρ and ψ, θ is the exact closed form making w(k*) equal that quote's mid total variance. For each ρ, ψ is searched by Brent minimisation (new `vega_quant::roots::minimize`) inside the interval the conditions allow. Butterfly (Gatheral–Jacquier): ψ(1 + |ρ|) < 4 and ψ²(1 + |ρ|) ≤ 4θ, solved as a quadratic in ψ through θ(ψ). Calendar, against the last accepted slice: θ ≥ θ_prev and neither wing slope ψ(1 ± ρ) falls. ρ is searched the same way in (−0.999, 0.999). Then θ alone is searched with ρ and ψ held, letting w(k*) move inside the anchor quote's band under the same conditions; on check 3's noisy short slice this takes the RMSE from 0.00522 to 0.00474. The objective sums (model vol − mid)² / half-width² (half-width at least 1e-4). The budget is by construction: 13 outer × 14 inner + 15 for θ + 1 comparison = at most 198 evaluations, against the plan's 200. A slice whose RMSE in vol exceeds the RMS band half-width (at least 1e-3) is `FitQuality::Rejected { rmse, threshold }` and is not used as the next slice's calendar floor. `Essvi::density_factor` is Gatheral's g(k), computed from analytic w′ and w″. Check 1: (θ, ρ, ψ) = (0.04, −0.4, 0.15) at 0.1 y and (0.10, −0.35, 0.24) at 0.3 y come back within 4e-11, in 129 and 132 evaluations. Check 2: g ≥ 0 and no crossing on k from −1.5 to 1.5 in steps of 0.01, for the check 1, noisy and F3 fits. **Check 3's threshold is my reading of "the golden threshold".** `generate.py` writes `fixtures/goldens/essvi_noisy.json`: 25 quotes per slice with bands ±1 vol point around the truth and mids drawn (seeded) from the inner 80%. Its `rmse_threshold` is h/√3 = 0.005774, the RMS of a draw spread uniformly over the band. The truth's own RMSE (0.004579 / 0.005194) was the first choice, but the anchored fit cannot always beat it, being pinned near the noisy at-the-money quote: 0.004735 / 0.005066. Both slices fit 100% inside their bands. Check 4: F3 (two-sided, out-of-the-money side, European IVs on the model forward) fits σ within 1e-4 of 1.00 at all 59 quotes with vega ≥ 0.5. Check 5: at most 198 evaluations across every fit in the tests. Check 6: an even mixture of lognormals with forwards 85 and 115 at 15% vol, with bands ±0.5 vol point, is rejected at RMSE 0.244 against a threshold of 0.005. |
| 2026-11-28 | M2-07 | Done. `vega_quant::surface::VolSurface::build(&[ExpiryQuotes { expiry, quotes: SliceQuotes }])` calibrates with M2-06 and gates each slice: an accepted fit is its eSSVI smile; a rejected one falls back to its quotes, total variance at the mid vols, linear in log-moneyness between them and flat beyond them, with no arbitrage guarantee. `quality(expiry)` is `Fitted` or `Fallback` and `fit(expiry)` keeps the calibration either way. `at(log_moneyness, years)` gives a `SurfacePoint { vol, total_variance, extrapolated }`. Between expiries, total variance is linear in time at fixed log-moneyness; before the first expiry the first smile's vol holds, and past the last the last smile's vol holds. `extrapolated` is set when the log-moneyness is outside the quoted range of an expiry the point is read from, or the time is past the last expiry; time before the first expiry is not flagged on its own. An empty surface is refused (`NoExpiries`). Checks: nodes match the slice formula within 1e-12; the M1-09 case reads 0.900555 at 30 days, and a skewed pair is the straight line in time at five strikes; a W-shaped middle slice is `Fallback`, reproduces its mids exactly and joins its fitted neighbours in time; F3's surface is within 1.4e-7 of 100% for k in [−1.5, 1.5] at five times, including both extrapolations. |
| 2026-11-28 | M2-08 | Done. `vega_analytics::dynamics` has the `VolDynamics` seam: `vol(&VolQuery { strike, expiry, spot, at }, &dyn ImpliedVols) -> LegVol { vol, floored }`. `ImpliedVols` is today's vols by strike and calendar days to expiry, with today's date and spot; `VolFn` wraps a closure (test surface A) and `SurfaceVols` reads an M2-07 `VolSurface` at ln(K / F), F = S·e^((r − q)t) from a `RateCurve` and one carry yield (test surface B). Models: `StickyStrike` (today's vol of K at its own tenor); `StickyMoneyness` (today's vol at K·S₀/S, so moneyness is strike over spot, as surface A is written); `SpotVolBeta { beta_30_days }` (sticky moneyness plus β(τ)·ln(S / S₀) with β(τ) = β₃₀·√(30/τ), τ the days left at the valuation date, at least one; the plan's β form is the only one offered); `TermRoll` (today's vol of K at the days left, along today's term structure, so it is sticky in strike); `Manual { offsets }` (sticky strike plus a per-expiry offset; it does not stack on the other models yet). Every result below `MIN_VOL` = 0.01, or not finite, comes back as 0.01 with `floored` set. Check 6 sweeps spot 1 to 200 in halves across both surfaces, five strikes, two expiries, three dates and six model settings: 143,640 vols, 24,712 floored (a rising β at low spot and a −2.00 manual offset), and a NaN source is floored rather than passed on. |
| 2026-11-28 | M2-09 | Done. `vega_analytics::multi_expiry::MultiExpiryProfile::new(strategy, cost, SurfaceMarket { rates, carry_yield, vols, dynamics }, pricer)`; today's date and spot are the `ImpliedVols`'. `at(horizon)` runs from the as-of date to the first expiry and refuses later dates with the new `ProfileError::HorizonPastFirstExpiry`; M0-11's `RiskProfile` still refuses multi-expiry strategies. An option expiring on the horizon is intrinsic; a surviving one is priced with the dynamics' vol plus the view's parallel `shift` (floored at 0.01) and r from the curve at its days left. `band(width)` gives the two shifted views; `curve`, `breakevens` (M0-11's sign-change and bisection search, now shared as `profile::zeros`), `max_profit` and `max_loss` work on any view. Extremes: `Unbounded` from the upside slope as before; otherwise the best of spot → 0 (read at 1e-6 × spot, reported at 0), spot → ∞ when the slope is zero (1e6 × spot), and every local extreme on a 1,001-point log grid from spot ÷ 20 to spot × 20 with the strikes inserted, refined by M2-06's Brent minimiser; amounts and spots rounded to 6 decimals. `max_loss_over(width)` and `max_profit_over(width)` give `ModelDependent { low, high }` across the base and both edges when a leg survives, `Unbounded` if any edge is. `roll_forward(strategy, date, spot)` settles options expiring on or before `date`: in the money by any amount becomes shares at the strike, entered at the strike, with the strike paid or received; at or out of the money expires; a non-standard deliverable is refused. Checks use the generator's F4 anchors. The tree check holds trivially: with q = 0 `american::value` returns the European value for calls, as the F4 note says, so the tree matches Black-76 to $0.0000. Check 3's bounded case (−2 Dec 25 / +2 Jan 30, F4's debit) peaks at +121.34 at spot 25. |
| 2026-11-28 | M2-10 | Done. `Horizon::greeks_at(spot)` on M2-09's multi-expiry profile gives `GreeksByExpiry { by_expiry, shares, net, tenor_weighted_vega }`: one `ExpiryGreeks { expiry, days, greeks }` per expiry, earliest first, with `days` from the horizon (zero once expired); the shares' delta in its own `shares` bucket; and `net`, the sum of the buckets and the shares, in M0-11's `PositionGreeks` units (shares, shares per $, $ per vol point, $ per calendar day). Surviving legs' Greeks are the pricer's at the vol the dynamics give them, held fixed, so delta is the Black-Scholes delta; the delta adjusted for vol moving with spot is M5-02's. An option expiring on the horizon contributes its intrinsic slope to delta and nothing else. `tenor_weighted_vega` is the sum over live expiries of vega × √(30 / days) (`TENOR_WEIGHT_DAYS`). P&L and Greeks now share one per-leg valuation (`state`), so the vol a leg is priced at and the vol its Greeks are taken at cannot drift apart. Check 2 also runs a mixed position (a second Dec leg, a put, −100 shares) today and at the front expiry; check 3 compares delta to a central difference of P&L at three spots. |
| 2026-11-29 | M2-11 | Done. **Engine.** `vega_app::analysis::analyze` now analyses strategies with more than one expiry: the horizon is the first expiry and M2-09's `MultiExpiryProfile` values the surviving legs on today's flat vol (`MarketParams::vol`) under the requested `VolDynamics` (now `StickyStrike`, `StickyMoneyness`, `SpotVolBeta { beta_30_days }`, `TermRoll`, `Manual { offsets }`), with r from a flat `RateCurve` (re-exported by `vega-analytics`, since `vega-app` may not depend on `vega-quant`). `AnalysisRequest` gained `model: ModelChoice { vol_dynamics, band }` (default sticky strike, `DEFAULT_BAND` = 0.15). `Analysis` gained `max_profit_range` and `max_loss_range` (M2-09's `ModelDependent` across the band, when legs survive), `band: Option<BandCurves>`, `greeks_by_expiry` and `tenor_weighted_vega` (M2-10); multi-expiry breakevens are located on the grid and rounded to six decimals, and POP uses them with `probability_of_profit`, which gives F4's 0.417330 exactly. Single-expiry analyses are unchanged (F1's curve block is byte-identical) and report one expiry bucket. M0-14's extra test no longer expects F4 to be refused for spanning two expiries; it still refuses the wrong chain. **Shell.** A `uvxy` fixture (F3's chain) offers F4 as "Calendar back ratio 2:3" at the unrounded debit. `AnalyzeRequest.model` is a `ModelRequest { dynamics, bandPoints }` with `DynamicsRequest` tagged by kind (β, and manual offsets in vol points per `YYYY-MM-DD`); `AnalysisView` gained `maxProfitRange`, `maxLossRange`, `bandPoints`, `greeksByExpiry` and `tenorWeightedVega`; `FixtureView.fixtures` lists every offline market. The analysis message carries the band's low and high horizon curves after the density when there is a band (`PAYLOAD.bandCurves`). `fixtures/ipc/f4_analysis.bin` is generated. **UI.** A symbol select switches fixtures. Model controls under the date control: vol dynamics, β at 30 days (0.9 when first chosen), one offset per expiry for manual, and the band's ± points (15). The chart draws the band from the payload. Max profit and max loss show the range on a second line, "… across IV scenarios", unless it is unbounded. A "By expiry" table lists each expiry's Δ, Γ, Θ and vega and the net, with tenor-weighted vega beneath, when there is more than one expiry. A what-if is a toggle: it keeps the current horizon curve, on its own grid, as a grey ghost drawn under the band and curves, while the model, date or legs change; "End what-if" or switching fixture removes it. Check 2's snapshot is `tests/__snapshots__/m2_11_f4_band_draw_calls.txt`. **Not yet wired**, though the M2 heading names them: live strategies on more than one expiry are still refused; analyses price with Black-76 rather than M2-02's tree, read one flat vol rather than an M2-07 surface, and use the request's carry rather than M2-04's implied forwards. M2-12 covers them. |
| 2026-11-29 | M2-12 | Added at the account owner's request, so the M2 heading ("an American pricer, implied forwards, our own vol surface") is met by a unit rather than overstated. Live chains move onto the market path; offline fixtures stay on their stated parameters because F3's mids are European values, which the American solver would read as lower put vols, breaking anchors that are right for what they test. Check 1 uses M2-04's synthetic chain instead, whose mids are American values, so the full path can be held to a direct calculation; its $2.00 P&L tolerance is what M2-04's ±0.005 on carry allows (about $1.35 on the Jan leg at the front expiry). Check 6's 100 ms assumes calls with no positive carry keep the European shortcut; if the tree dominates, M2-02's note applies and the Andersen–Lake–Offengenden pricer is the next step. Arbitrage repair stays out, as the unit says. |
| 2026-11-29 | M2-12 | Done. `vega_analytics::market::MarketModel::build(chain, rates, stale_after)`: M2-04's forwards; American implied vols (M2-03, 201 steps) on each expiry's carry from fresh two-sided out-of-the-money quotes, puts below the forward and calls at and above it, a bid with no time value read as `MIN_BID_VOL` = 0.001 (a wide, light band) and a quote whose mid or ask gives no vol left out; then M2-07's gated surface, dropping and retrying any expiry with fewer than three quotes or no arbitrage-free smile (reported `Missing`). `from_parts` builds one from given forwards and quotes. It implements `ImpliedVols`, reading the surface at ln(K / F) with F from the rate curve and a new `forward::CarryCurve` (each expiry's carry, zero where assumed, linear in days between expiries, flat beyond). M2-09's `SurfaceMarket.carry_yield` became `carry: &CarryCurve`, so each leg takes its own expiry's carry. `AnalysisRequest.market_model: Option<Arc<MarketModel>>`: with one, every analysis, single- or multi-expiry, goes through the surface path with `LeisenReimer::default()`, and a single expiry keeps its exact payoff extremes, breakevens and POP; `MarketParams` then sets only the L0 distribution and the grid. `PricerModel::LeisenReimer` and `ModelAssumptions.market` (per expiry: forward, carry, assumed, quality, quotes) report it. The shell builds the model on the first live analysis of a loaded chain and keeps it, keyed by the chain's `Arc`, until a refresh replaces the chain (`Shell::market_model`); rates are still `LIVE_RATES`' flat 0.04. Live legs on several expiries now analyse; the distribution's vol stays M1-09's ATM IV at the first expiry, on that expiry's implied carry. M1-12's tests changed with this: the live carry is the implied one, and the calendar refusal is gone. `AssumptionsView.market` carries each expiry's quality and carry; the tooltip reads e.g. "eSSVI surface: Dec18 fitted, Jan15 fitted · carry Dec18 −1.00%, Jan15 +0.24%", with "0.00% (assumed)" where assumed. `fixtures/ipc/live_f4_analysis.bin` is generated. Results: check 1's full path is within $0.048 of the direct calculation at the F4 spots, carry within 0.005 and every quoted strike within 0.01 of 1.00. Check 2 was reworded while building: at q = 0.30, above r, holding a put beats exercising it whenever S·q > K·r (S above about 2.7 here), so the tree equals Black-76 and the check could not pass; it now uses the same chain at q = 0. Live F4 on the recorded chain (three strikes per expiry, both slices fitted): max loss −$155.59 at 32.39, −$301.78 to −$85.00 across the band. Check 6 first measured 375 ms: M2-09's extreme search refined every local extreme, and the tree's ripples made hundreds; it now refines only the grid's best point, and the analysis takes 71 ms median (release; the first, with the model built, 75 ms). Building a model is the expensive part on a real chain: three American IV solves per quote. That is a one-off per load here, and the Andersen–Lake–Offengenden IV solver is the fix if it shows. `vega-quant` now builds at `opt-level = 2` in the dev profile, which took this unit's debug tests from 40 s to 2 s and changes no result. |
| 2026-11-29 | M3-01 | Done. `vega_quant::paths::simulate(model, &PathSpec { paths, steps, years, seed, antithetic }, threads)` runs any `PathModel` (`start`, `step(x, dt, z)`); `Gbm { spot, drift, vol }` steps exactly in log. Each path draws from its own stream, `Normals::new(seed, index)`: xoshiro256++ seeded by SplitMix64 from the seed and the stream index, so a path depends on nothing but those two and the thread count cannot change a bit. Normals are Box–Muller with `libm`'s log, sin and cos, for the same bits on every platform; uniforms take 53 bits on (0, 1]. With `antithetic`, paths 2j and 2j + 1 share stream j and the second negates every draw (`draws(spec, path)` returns them). Threads take contiguous blocks of paths through `std::thread::scope`; no new dependency. `Summary::of` gives count, mean, unbiased variance and the fourth central moment, summed in path order after simulation, with `mean_error` and `variance_error` = √((μ₄ − σ⁴)/n). Malformed specs are `PathError`s: no paths or steps, an odd antithetic count, a horizon that is not positive, no threads. Results: 1,002 paths on 1 and 8 threads (a short last block) match bit for bit, plain and antithetic, and so do their statistics; at 200,000 paths of 12 steps (S = 100, μ = 0.05, σ = 0.20, one year) the terminal mean is +1.20 SE and the variance −0.95 SE from the closed form. |
| 2026-11-29 | M3-02 | Done. `vega_analytics::distribution::TerminalDistribution` is the seam: `pdf`, `cdf`, `quantile`, `mean` and `sample(seed, n)`. L0 is M0-12's `Lognormal` implementing it; its mean is the forward, and `sample` maps one M3-01 normal stream (stream 0 of `seed`) through the new `Lognormal::at_z`, so a seed always gives the same draws. `Lognormal` also gained `log_sd`. `ks_distance(distribution, draws)` is the Kolmogorov–Smirnov statistic. DESIGN's `DistributionModel` sketch also has `paths`; path dynamics arrive with the path-statistics units, so this trait covers the terminal distribution only. Checks run on F1, F3's Dec expiry (σ 1.00, 21 days) and a wide case (σ 1.00, one year): `cdf(quantile(p))` within 3.3e-16 of p; Simpson's rule in log price over ±12 log-sds gives total mass and mean within 1e-8 and 1e-10; F1's quantiles at the plan's rounded p are 94.2724 and 105.7275, and its exact ±1σ lines match the generator's `f1.percentile_15_87` and `f1.percentile_84_13`; KS distances 0.0025, 0.0019 and 0.0024 at 100,000 draws, one seed per case (a shared seed gives every case the same distance, each draw being one normal mapped monotonically). |
| 2026-11-29 | M3-03 | Done. `vega_analytics::implied::MarketImplied::new(&surface, forward, years)` implements `TerminalDistribution` from an M2-07 surface at one horizon, by Breeden–Litzenberger in total-variance form: p(K) = φ(d₋)·g(k)/(K√w) with Gatheral's g(k), and P(S ≤ K) = N(−d₋) + φ(d₋)·w′/(2√w). w′ and w″ are central differences of the surface at the horizon (step 1e-4 in log-moneyness), so it works between expiries and on fallback slices too; where g is negative (only a fallback slice's kinks can make it so) the density is taken as zero. `quantile` is Brent on the cdf within ±12 ATM log-sds; `mean` is the forward; `sample` is inverse transform on one M3-01 stream. `density_factor(k)` is public. `TerminalDistribution` gained `sf` (one minus the cdf by default; L0 overrides it with its direct upper tail), and M0-12's `probability_of_profit` and `pop_at_expiry` now take any `TerminalDistribution`, through `mean`, `cdf` and `sf`: for L0 these are the same calls as before, so its POP is unchanged bit for bit. Results, on one 30-day slice fitted to spread-free eSSVI quotes: a flat 20% surface is within 7.6e-9 of the lognormal on ±3σ; flat and skewed (ρ −0.5, ψ 0.06) densities integrate to 1 within 1e-7 with mean within 1e-7 of the forward, never negative; F1's POP is 0.743703; the skewed 5th percentile is 87.90 against the lognormal's 90.85 at the same ATM vol. Check 5 quotes only ±0.1 in log-moneyness: 9.6% of the mass lies beyond, the density there equals the fitted eSSVI closed form within 1e-4, and check 2 holds. The integrals span ±30 ATM log-sds: at ±12 the skewed left wing's mass beyond the window showed as a 6e-5 shortfall. |
| 2026-11-29 | M3-04 | Done. `vega-domain` gained `Bar { date, open, high, low, close, volume }` (low ≤ open, close ≤ high; volume a `Decimal`, since adjusted volume can be fractional) and `Split { symbol, ex_date, old_rate, new_rate }` with `price_factor()` = old / new, 10 for a 1-for-10 reverse split; `DomainError` gained `InvalidSplit` and `InvalidBar`. `vega_analytics::history::DailyBars::new(symbol, bars)` needs one bar per day in date order; `adjusted(&splits)` multiplies every price before each split's ex-date by its factor and divides the volume by it, skips other symbols' splits, and records what it applied, so applying a split again is a no-op. `log_returns()` gives close-to-close log returns. `vega_alpaca::mapping::corporate_action_splits(json)` maps a page of `GET /v1/corporate-actions` (schema read from the API reference, page dated 27 May 2026): `reverse_splits` and `forward_splits` together, in ex-date order, with `symbol`, `ex_date`, `old_rate` and `new_rate` required and named by path when missing; rates are documented as doubles, read as `Decimal`. Other action types are ignored. `fixtures/alpaca/corporate_actions.json` is hand-written from that schema (placeholder ids, illustrative dates). Checks: UVXY at 2.00 / 2.10 / 2.05 then 20.90 / 21.20 across a 1-for-10 split adjusts to 20.00 / 21.00 / 20.50, and the return across the ex-date equals ln(20.90 / (10 × 2.05)) to 1e-15 (230% unadjusted); adjusting twice, or listing the split twice, changes nothing; the fixture maps to SRE 1-for-2 on 2023-08-22 and UVXY 10-for-1 on 2024-04-11. Fetching bars, and splits through the REST client, waits for the `History` port, which the HAR forecast is the first to need; Alpaca's own `adjustment=split` on bars is not used, so the adjustment is ours and testable. |
| 2026-11-29 | M3-05 | Done. `vega_quant::har::Har::fit(rv)`: OLS of RV(t+1) on 1, RV(t), the mean of the last `WEEK` = 5 days and of the last `MONTH` = 22, ending on day t, over every day with a month behind it (at least `MIN_DAYS` = 30 days). Householder QR on columns scaled to unit RMS, so variances near 1e-4 fit as well as values near 1; a zero or collinear column is `Singular`, a negative or non-finite variance `BadVariance`. `next(history)` is the one-day forecast, floored at zero; `daily_forecasts(history, h)` feeds each forecast back as the next day's variance; `forecast(history, h)` is their sum. `forecast_at(rv, t, h)` fits on and forecasts from days up to t only. Check 1's golden is new in `tools/goldens/generate.py` (`m3_05`): forty hand-written days in percent squared, with the normal equations solved in exact rational arithmetic, so the expected coefficients owe nothing to the solver; on 18 regression rows they are unrepresentative (intercept 8.14, monthly −5.90) because the monthly mean barely moves, which is irrelevant to an arithmetic check. The same series in raw variance gives the same slopes to 1e-9. Check 2 reworded at the account owner's choice from one seeded series to the mean of 20: over 30 seeds one 2,000-day fit errs by 0.07 RMS on the weekly coefficient (0.039 even at 20,000 days), since the regressors are collinear and the lognormal noise heteroskedastic, so a single seed passed or failed by luck. The synthetic process is β = (0.10, 0.35, 0.30, 0.25) in percent squared with mean-one lognormal noise σ 0.5 after a 500-day burn-in; the 20-series mean is (0.125, 0.351, 0.288, 0.239), the intercept's +0.025 being the usual small-sample shortfall in persistence (0.877 against 0.90). Checks 3 and 4: the h-day forecast equals the sum of the daily ones bit for bit, day two is the model on the history plus day one, the far forecast settles at the long-run variance; tripling every day after t and truncating leaves `forecast_at` at t bitwise unchanged. Squared returns from M3-04's bars as the variance input belong with L2, the first user. |
| 2026-11-29 | M3-06 | Done. `vega_analytics::historical`. `FilteredHistory::from_returns(r)` (or `from_bars` on split-adjusted bars) fits M3-05's HAR to squared daily log returns; each day from day 22 on gets its conditional variance, the in-sample one-day forecast from the evening before, and its residual r/√v; the residuals are centred and scaled to mean 0 and variance 1 with divisor n (`Residuals::standardised`), so drawing them uniformly adds exactly no drift or variance. A forecast variance that is not positive is `NonPositiveVariance { day }`, not floored. `HistoricalModel::new(spot, drift, variances, innovations)` steps one trading day at a time, day k adding μ/252 − v(k)/2 + √v(k)·z with z bootstrapped from the residuals (`Innovations::Bootstrap`) or standard normal (`Innovations::Normal`); `from_history(history, spot, drift, days)` takes v(k) from the HAR forecast fed back day by day. The −v/2 makes μ the price drift under normal shocks; under bootstrapped ones the mean moves with the residuals' skew, which is the point of L2. Path i draws from stream i of the seed alone: M3-01 gained `Uniforms` (the same xoshiro streams, with `next_index(n)` as the high word of 64 bits times n) and `simulate_with(spec, threads, fill)`, a general engine `simulate` now runs on. `paths(seed, n, threads)` gives price paths; `distribution(seed, n)` gives `Historical`, a `TerminalDistribution` whose cdf and quantiles are the sample's own (quantile p is the ⌈pN⌉-th smallest) and whose density is a Gaussian kernel in log price with Silverman's bandwidth. `libm` is now a `vega-analytics` dependency, for `exp` with the same bits on every platform. Check 1's golden is new in the generator (`m3_06`): a Python port of SplitMix64 and xoshiro256++ replays the bootstrap on 41 skewed residuals and ten daily variances using only integer arithmetic and IEEE +, −, ×, ÷ and √ in the Rust order, so its doubles are exact; they are written as bit patterns (`Anchors::bits`), since 12-decimal rounding would destroy them. The first three paths and the 1st to 99th percentile log returns of 4,000 paths match bit for bit; price quantiles are spot·exp of them, and paths on 1 and 8 threads are identical. Checks 2 to 4 run on 2,000 synthetic days whose variance follows a HAR process with left-skewed shocks: residual mean 4e-18 and variance 1 + 1.1e-15, with the skew kept; with normal shocks the 21-day terminal price is 0.0037 in KS distance from the lognormal at 100,000 paths; the terminal log-return variance is +0.20, +0.01 and −1.23 SE from the summed forecasts at 1, 5 and 21 days. The kernel density integrates to 1 within 1e-3. `cdf` compares prices, not log returns, since ln(x/spot) need not return a quantile's exact log return. |
| 2026-11-29 | M3-07 | Done. `vega_analytics::price_grid::LegGrid::build(right, style, strike, days, rates, carry_yield, spec, pricer)` prices one option per share through any `Pricer` at every node of days left × vol × spot: every whole day from its days to expiry down to 1, exact, with the curve's rate for that many days as the risk profile uses; vol and spot evenly spaced in their logs. `value(spot, days_left, vol)` is cubic Lagrange on the four nearest nodes along spot and vol (the outer four at an edge); 0 days left is the payoff, exactly. A spot or vol outside the grid, or more days left than it holds, is moved to the edge and flagged in `GridValue { spot_clamped, vol_clamped, days_clamped }`, never extrapolated. `GridSpec::around(spot, vol, days)` is the standard spec: 201 spot nodes across ±3 log-sds at the highest vol (±4.5 at `vol`), 9 vol nodes from `vol` / 1.5 to 1.5 × `vol`. A first try at ½× to 2× missed check 2 (worst $0.0011, deep in the money at 1.85 vol); more nodes barely helped, since a day from expiry the option is too sharp in spot for even spacing at the lowest vol, and the narrower range cut the worst error to $0.00027 over 40,000 probe points. The vol dynamics are applied by the caller, who asks for the vol each leg should be at; a wider range is the caller's spec. Results on F4's legs (spot 23.41, rate 4%, vol 1.00, Black-Scholes): every node and every lookup at a node within 1e-12 of the pricer, a Leisen–Reimer grid's nodes equal to the tree bit for bit; worst error over 1,000 seeded off-node points per leg $0.00019 per share; 303,912 bytes for the 21-day leg and 709,128 for the 49-day one; F1's four 30-day legs build in 13.9 ms (median of 21, release) against 30. American legs cost a tree per node, so building them waits on the ALO solver. |
| 2026-11-29 | M3-08 | Done. `vega_analytics::path_stats`. `GridPosition::build(strategy, cost, as_of, spot, rates, carry, vol, pricer)` gives each option leg an M3-07 grid with the standard spec; `pnl_at(spot, date, vol)` values the position from the as-of date to the first expiry (expiring legs at their payoff) and flags a clamped lookup, and `outcomes(terminal, date, vol)` turns paths' terminal prices into `Outcomes` plus a count of clamped paths. `Outcomes` gives `probability_of_profit` (P&L strictly above zero), `expected_value`, `value_at_risk(level)` and `cvar(level)`, the mean of the ⌈(1 − level)·n⌉ worst paths as P&L, each an `Estimate { value, error }`; CVaR's error is the asymptotic √([Var(tail) + level·(CVaR − VaR)²] / (n(1 − level))). `touch_probability(paths, barrier, vol)` corrects daily monitoring by the exact Brownian-bridge crossing chance per step, exp(−2·ln(B/x)·ln(B/y)/(σ²Δt)), rather than the Broadie–Glasserman–Kou barrier shift DESIGN names: for a lognormal step it is exact, so the estimate has no discretisation bias; it needs the step's vol, so L2 paths, whose variance changes by day, will need a per-step variant. Quadrature goldens are new in the generator (`m3_08`): 200,000 equal-probability midpoints through the normal quantile, whose mean is the expected value and whose sorted worst 5% is CVaR; F2's EV agrees with its closed form to $0.0004 and F4's with debit·(e^(rT) − 1) to $0.0006. Results at 200,000 GBM paths: F1 POP 0.742270 (−1.46 SE from 0.743703); F4 POP at front expiry 0.417190 (−0.13 SE), no path outside the Jan grid; EV F2 +2.07 SE, F4 −0.67 SE, F1 entered at its model credit −0.04 SE from zero; CVaR 95% F2 −$782.16 (−0.68 SE), F4 −$144.08 (+0.84 SE); touch 0.091390 ± 0.000624 against 0.091948, inside 4 SE without the 0.002 allowance, where counting daily closes alone falls short by more than 0.005; P(S_T > 110) +0.42 SE. |
| 2026-11-29 | M3-09 | Done. `vega_analytics::p50`. `managed(position, paths, as_of, horizon, vols, rules, max_profit)` walks each path one calendar day at a time (path step d is the close d days after the as-of date, the last the horizon's), values the `GridPosition` at that close's spot and the `PathVols` vol, takes off `exit_cost`, and ends the path at the first close where the target, the stop (`stop_loss` dollars) or the time exit (`time_exit` days) fires; only a target first is a hit. `TargetOdds` holds the probability with its error, hits, paths, the median days to target (the lower median), paths stopped and clamped grid lookups. `Target::ShareOfMaxProfit(x)` needs a bounded max profit: unbounded gives `Unavailable(unbounded_profit)`, a model-dependent range `Unavailable(model_dependent_profit)`, and `Target::Dollars` works for either. `comparable(position, market, as_of, horizon, max_profit, paths, seed, threads)` is managed mode on GBM at the given drift, one step per calendar day, the entry vol constant, and `ExitRules::P50` (half the max profit, nothing else). Days are calendar days, matching the grids' axis; GBM in calendar time diffuses the same over a weekend as over a weekday. The short put spread fixture is new in `vega-testkit` (`short_put_spread`: TEST −1 Dec 95 put, +1 Dec 90 put, F1's market, 0.50 credit against a model value of 0.496). Check 1's golden is new in the generator (`m3_09`): a Python replay of the M3-01 normal streams, the GBM steps, the M3-07 grid build and cubic lookups and the daily target test, compared on the hit count and median day, integers that platform differences in a price's last bit cannot reach; Rust gives 3,567 of 4,000 (0.89175) with a median of 7 days, equal to it, on 8 threads and on 1. Check 2: 0.935, 0.892, 0.855, 0.798 at 25% to 100% of max profit, and 0.857 to 0.694 with a $100 stop. Check 3: P50 0.892 against 0.811 for half max profit at expiry alone. Check 4: managed with no stop, no exit cost and a time exit at or past the horizon equals comparable field for field. Check 5: F2 gives `unbounded_profit`; with a $200 target P(target) is 0.137. Check 6: exit costs of $0, 1, 5 and 15 give 0.892 down to 0.845, and 0.713 down to 0.589 with a $60 stop. Joint spot-and-IV paths need only a `PathVols` of their own; L2 paths plug in once they step in calendar days. |
| 2026-11-29 | M3-10 | Done. `vega_analytics::weights::PathWeights::match_terminal(terminal, base, target)` weights path i by target pdf over base pdf at its end, normalised to sum to one: self-normalised importance sampling, so a target equal to the base gives every path exactly 1/N. DESIGN cites Avellaneda et al.'s weighted Monte Carlo, whose minimum-entropy weights match a set of constraints rather than a whole density; with a density for the target the ratio matches all of it, which is what check 3 asks. The base density is the simulating model's: the lognormal for GBM, `Historical`'s kernel estimate for L2. Effective sample size is 1/Σw²; below `MIN_EFFECTIVE_SHARE` = 0.1 of N the weights are `LowEffectiveSample { effective, paths }`; a ratio that is not finite and non-negative is `BadDensity { index }`. `mean`, `probability` (error √(Σw²(1{event} − p)²)), `quantile` (the smallest value whose cumulative weight reaches p) and `quantile_error` (the weighted cdf's error at the quantile over the target density) are the weighted statistics. Results on 200,000 GBM paths at F1's market (σ 0.20, 30 days): every weight 1/N within 1e-12 when the target is the base; weights non-negative and summing to 1 within 1e-12; to a lognormal at forward 101 and σ 0.23 (effective sample 181,942) the 5% to 95% quantiles are +0.56, +1.35, +2.64, +2.43 and +0.76 SE from it, and to L1 on M3-03's skewed slice (51,811) +2.05, +2.04, +2.18, +2.64, +1.50 SE. Every sign is positive because a sample's quantiles err together; over six seeds the weighted median's error ranges from −1.93 to +2.64 SE, tracking the unweighted sample's own (seed 3's raw median is already +1.76 SE). A σ 0.60 target leaves 317 effective paths of 20,000 and is refused. L2 as a base is not exercised: its kernel density costs a window of the sample per call, so weighting 200,000 L2 paths will want a binned density first. |
| 2026-11-29 | M3-11 | Done. `vega_analytics::iv_history`. `iv_standing(history, current)` takes one `Option<f64>` per trading day before today, oldest first, and today's IV30; the lookback is the last `LOOKBACK_DAYS` = 252 entries, of which the days with an IV are used and counted as `lookback_days`. Low and high run over the lookback and today, so rank is in [0, 1]; percentile is the share of lookback days strictly below today. Rank is worked in `Decimal` on each IV's shortest printed form, since binary (1.04 − 0.60)/(1.60 − 0.60) is 0.44000000000000006, not check 1's exact 0.44. No IV today or no history is `Unavailable(no_iv_history)`; a window of one value is `flat_iv_history`. Reconstruction: `OptionBar { contract, close, volume, last_trade }`, and `BarRules` (default at least 10 contracts, last trade at or after 15:00 New York on the session's own date) whose `check` gives `ThinVolume`, `EarlyLastTrade` or `NoPrice`. `closing_chain` turns a session's passing bars into a `ChainSnapshot` at 16:00 New York with bid = ask = close, and `reconstructed_iv30` reads it with M1-09's `baseline`, so reconstructed history and the archive's are one method; where the ATM strikes fail the rules the nearest strikes that pass bracket the forward, as on a live chain with gaps. A daily bar has no last-trade time of its own; the adapter that fetches bars (with the `History` port) must supply it, from the last minute bar. Desktop: the shell holds the archive once opened (`attach_archive`, `archive`), the job writes through it, and `load_chain` reads `atm_iv_series` for days before the chain's New York date (`standing_against`) into `ChainView.ivStanding { rank, percentile, lookbackDays }`, null with no archive or history. The drawer's status line shows `IVP 40% · IVR 40` after IV30, percentile first as DESIGN asks, with the lookback in its title; the UI fixture chain carries a fixed synthetic year (`codegen::fixture_iv_history`). New dependencies of `vega-analytics`: `chrono` and `chrono-tz` at `vega-domain`'s versions. Results: rank exactly 0.44; 179 of 252 below with three ties gives 0.710317; four days with an IV out of six give lookback 4; synthetic Black-Scholes bars at σ 0.45 on five sessions give IV30 within 3e-8; the nine-row table excludes as expected; through the shell, three archived days give percentile 1/3 and today's own archived chain is not history. Not checked: the archive has only days since install, so no live underlying shows a standing yet. |
| 2026-11-29 | M3-12 | Done. `vega_analytics::scoring`. `score(forecast, origin, outcome)` gives a `Score { origin, outcome, crps, log_score, pit }`: CRPS ∫(F(x) − 1{x ≥ y})² dx in price units (lower is better), log score ln f(y) (higher is better, so N(0, 1) at 0.5 is −1.043939 as the plan states) and PIT F(y). `TerminalDistribution` gained `crps(y)`, by default `crps_by_quadrature`: Simpson's rule, 4,000 steps either side of y, between the 1e-10 and 1 − 1e-10 quantiles, with the upper side through the survival function. L2's `Historical` overrides it with `crps_empirical`, exact for its step cdf: (1/n)Σ|xᵢ − y| − (1/n²)Σₖ x₍ₖ₎(2k − n − 1). `crps_from_draws(a, b, y)` is the energy form E|X − y| − ½E|X − X′| on paired independent samples, with its standard error. `origins(days, horizon)` steps by the horizon while the outcome day is in the series; `uniform_ks_p_value` is Kolmogorov's asymptotic p-value with Stephens' correction. `score_model(name, prices, horizon, forecast_at)` scores each origin's forecast, made by a closure from data up to t, on the price `horizon` days later, skipping origins the model cannot forecast; `ModelRecord` gives mean CRPS and log score with errors, the PITs and a PIT histogram. Results: N(0, 1) at 0.5 has CRPS 0.3314035313 by quadrature, equal to the closed form within 1e-9; 200,000 paired draws give 0.332405 ± 0.001453 (+0.69 SE); the empirical formula equals the O(n²) double sum within 1e-12. PIT of 2,000 draws scored against their own forecast: KS p 0.768 for L0, 0.652 for L2 (a 20,000-path sample's cdf); a forecast at half the vol gives p below 1e-6. Origins over 100 days at 21 are {0, 21, 42, 63}. On 20,000 days of GBM at σ 0.30 with 952 21-day origins, the true lognormal scores CRPS 1.2163 and log score −0.8888, and the one with doubled variance 1.2536 and −0.9842; its PIT histogram is heavier in the middle. Scoring real underlyings waits on bars through the `History` port; the scoreboard's screen is M3-13. |
| 2026-11-29 | M3-13 | Done. **Engine.** `ModelChoice` gained `distribution` (`Distribution::{L0, L1, L2}`, default L0) and `AnalysisRequest` gained `history: Option<Arc<FilteredHistory>>`. The analysis builds every distribution it can: L0 as before; L1 as M3-03's `MarketImplied` on the request's market model surface, or for a chain without one (the offline fixtures, whose mids are European values on stated parameters) on `MarketModel::european(chain, rate, carry, stale_after)`, new, which reads the mids with the European solver; L2 as M3-06's `HistoricalModel` from the history over the horizon's trading days (calendar × 252/365, rounded), drift r − q, 10,000 paths at a fixed seed. The chosen one gives `pop`, the percentiles (L0 keeps its exact ±1 log-sd lines; others use their Φ(±1) quantiles) and the density; `comparison` lists POP under each, `no_surface` or `no_history` where one cannot be built, and choosing an unavailable one is refused. POP's functions take unsized distributions. F1's analysis is 249 µs, against 170 µs before, for the L1 surface fit (budget 2 ms). `TerminalDistribution` gained `log_pdf`; L2 overrides it with its nearest path's kernel where the kernel sum underflows, so an outcome beyond every path scores very negative but finite (it was −∞, which serialises as null). **History and scoreboard.** No fixture had price history, so `vega_desktop::history` makes one per fixture: 2,700 weekdays ending on the chain's date at its spot, variance a HAR process with the fixture's vol as long-run level and skewed shocks (up for UVXY, down for TEST), from the first seed counting up from the fixture's own whose last month's variance is within a factor of 1.5 of the long-run level. The first seed ended TEST in a month at eight times the long-run variance, which made F1's L2 POP 0.38 against L0's 0.74: right for that history, but a fixture should show the model's shape, not an accident of its last month. Fixture analyses carry it as `history`. The scoreboard scores 21-trading-day forecasts after a year's warm-up: L0 at the fixture vol; L1 as the fixture's flat surface gives, which is that lognormal, scored only from 2024-02-01 when option history begins; L2 refitted at every origin on the returns before it, 2,000 paths. Scores are relative to the price at each origin (CRPS ÷ price, log score + ln price), since ten years at 100% vol move UVXY's price by orders of magnitude and dollar CRPS was dominated by the high years. Both are cached per fixture per process; fixture analyses carry `scoreboard`, live ones null. **Desktop.** `ModelRequest.distribution` (`l0`, `l1`, `l2`), `AnalysisView.comparison` (`ModelPopView { key, label, pop, reason }`) and `scoreboard` (`ScoreboardView { horizonDays, source, rows }`, `ScoreRowView { key, label, crps, crpsError, logScore, origins, scoredFrom }`, `scoredFrom` set for implied-based models). `vega-desktop` now depends on `vega-quant` directly, as the dependency table allows. Codegen adds `fixtures/ipc/f4_l2_analysis.bin`. **UI.** A Distribution select beside Vol dynamics, disabling models the analysis could not build; a POP by model row (`popByModel`, with a definition) reading `L0 41.7% · L1 41.7% · L2 …`; and a Scoreboard table under the Greeks, best CRPS first, CRPS as a percentage of price, with `scored from 2024` beside L1. `drawDistribution` and `drawPercentiles` are exported for the snapshot. Results: check 1's snapshot `m3_13_f4_distribution_draw_calls.txt` (density fill and both ±1σ lines), with the full chart containing both layers; check 2, three labelled probabilities, L0's equal to the headline; check 3, L0's lines at 17.94 and 28.98 drawn at the frame's x of each, and under L2 at other places, reached on screen by the Distribution select; check 4, scoreboard rows ascending by CRPS, `scored from 2024` on L1 alone. On F4 the comparison is L0 0.4173, L1 0.4173 (flat surface), L2 0.4760. Checked in the running app (`npm run tauri dev`, 29 Nov 2026): F1 shows POP by model L0 74.4% · L1 74.4% · L2 88.9% and the scoreboard L2 2.29%, L0 2.44%, L1 3.05% scored from 2024; choosing L2 moves the ±1σ lines from 94.27 – 105.73 to 95.89 – 104.12 and redraws the density; F4 under L2 reads 47.6% and 18.98 – 27.86, as its fixture. The scoreboard's headers ran together in the 300-pixel column, so they are now CRPS, Log and N, each explained in its title. |
| 2026-11-29 | M4-01 | Done, pulled forward as this plan allows while M1-11 waits for the account owner; if M1-11's order is rejected, M4-11 still goes on the board before the rest of M4. `vega_domain::order`: `OrderDraft::open(strategy)` and `close(strategy)` give one leg per strategy leg (`OrderLeg { instrument, side: Buy | Sell, intent: Open | Close, ratio }`), the ratio in lowest terms and the quantity their common factor (`Strategy::units`), and `with_limit(net)` sets a net per-unit limit, positive a debit. `validate(&Permissions { options_level, shares_held })` checks, in order: no legs; an adjusted contract opened (`CloseOnly { leg }`); more than `MAX_LEGS` = 4 legs (`TooManyLegs { legs, plan }`); an opening short option without cover (`UncoveredShort { leg }`); the approval level (`LevelTooLow { required, level }`); no limit (`NoLimit`). Cover is counted in contracts per unit. Shorts are matched latest expiry first, each to the earliest-expiring long of the same right and the same or a later expiry with cover left, so a long only a late short can use is kept for it. Short calls may also be covered by shares, in the order or held (100 a contract, across the whole quantity). A lone short put is cash-secured, so it is left to buying power (M4-02), but a short put in a multi-leg order needs a long put, as Alpaca covers shorts inside the order. Strikes do not enter cover. Levels follow Alpaca: 1 for a covered call or cash-secured put, 2 for long options only, 3 when a short is covered by options or there is a short among several option legs; closing legs need none. The plan for too many legs joins each short with the longs that cover it, packs those units first fit, in leg order, into orders of at most four legs, puts each in lowest terms at its full contract counts, and returns `None` if one unit alone exceeds four. Its warning says how many orders there are and that the position is partly built, with prices free to move, until the last fills. `OrderDraft::review(permissions, RiskSummary { max_loss, buying_power })` is the only way to a `ReviewedOrder`, whose fields are private; `SubmittedOrder { order, broker_id }` is what a gateway returns. `vega_app::ports::OrderGateway::submit(&ReviewedOrder)` is the port. Check 1 is three doctests on `ports::m4_01_submit_takes_only_a_reviewed_order`, M1-05's pattern: a draft passed to `submit` and a `ReviewedOrder` built by hand fail to compile, and the same call with a `ReviewedOrder` compiles, so the failure is the type's. Results: F4 is 1 unit of (sell 2 Dec 25C, buy 3 Jan 30C), −4/+6 is 2 units of the same, reviewed at level 3; an iron condor plus a Jan 40 call (five legs) gives two orders, the condor and the lone call (2 units of 1), each valid alone and together every leg at its count; a short call alone, against a November long, against too few longs (−3/+2) and against 199 shares for 2 contracts is uncovered, while a Dec or Jan long, or 200 shares, covers it; a call spread at level 2 is `LevelTooLow { required: 3, level: 2 }`; an adjusted contract opens `CloseOnly` and closes. The DESIGN typestate names `OrderDraft → ReviewedOrder → SubmittedOrder`, as built. |
| 2026-11-29 | M4-02 | Done, pulled forward with M4-01. `vega_analytics::buying_power::estimate(&OrderDraft, &Permissions) -> Result<Estimate, BuyingPowerError>`; `Estimate` wraps `Money`, has no public constructor, and displays as "≈ x (estimate)" so the ticket cannot show it as the broker's figure. Rule: net debit (limit × quantity × the options' multiplier) plus the worst the opening legs can be worth at the first expiry among them, when that is a loss, with every option at intrinsic and shares at the price. The value is piecewise linear, so its minimum is at zero or a strike; if it falls without limit as the price rises (an uncovered short call) the result is `Unbounded`. A later long is worth at least its intrinsic value, which makes this the strike-based rule for spreads, calendars and diagonals, and a lone short put strike × 100 less the credit. Short calls covered by shares already held are left out, lowest strikes first, 100 shares a contract across the quantity. Closing legs carry only their cash; a roll whose new short is covered by a long held outside the order is overstated until M4-08 passes holdings in, and the account's figure after the fill (M4-06) replaces the estimate either way. No limit gives `NoLimit`. Results: long call at 1.46 $146.00, debit call vertical at 2.00 $200.00, credit put vertical at 1.00 $400.00, F1 at a 1.50 credit $350.00, F2 at 8.00 $800.00, same-strike calendar at 0.90 $90.00, F4 at 1.14 $1,114.00 (and $2,228.00 at −4/+6). Beyond the checks: a lone short 95 put at a 1.20 credit $9,380.00; two short calls against 200 held shares free $160.00 and against 199 are `Unbounded`; closing F1 at 0.40 is $40.00. |
| 2026-11-29 | M4-03 | Done. Check 4 needs two reviews of one draft to differ, so M4-01's `review` now takes a `vega_domain::ReviewId` (a `u128` the shell draws when you confirm, never derived from the order's contents) and `ReviewedOrder::id()` returns it; M4-01's tests and doctests pass it. `vega_alpaca::orders::order_request(&ReviewedOrder) -> Result<OrderRequest, OrderMappingError>` builds the typed `POST /v2/orders` body. Several legs make an `mleg` order: `qty` the units, each leg's `ratio_qty`, `side` and `position_intent` (`buy_to_open`, `sell_to_open`, `buy_to_close`, `sell_to_close`), and `limit_price` the net per unit, negative for a credit. One leg makes a simple order on its symbol with `qty` the contracts and a positive price; a single buy at a credit or sell at a debit is `WrongWay`. Orders are `limit` and `day`, the price written to two places; a limit finer than a cent is `SubPenny`, not rounded. `client_order_id` is `vega-` and the review id in 32 hex digits (37 characters, under Alpaca's 128), so resending a review is a duplicate Alpaca refuses and a new review is a new order. Shares in a multi-leg order are `SharesInMultiLeg`. Found: the domain `Contract` does not keep an adjusted series' own root (`UVXY1`), so writing its terms would name the standard series; such legs are `AdjustedSymbolUnknown` until a held position carries its symbol (M4-05). The golden is the hand-written `fixtures/alpaca/order_f4.json` (F4 at 1.14, review id 1), listed in that folder's README; M4-10 confirms the field names against recorded replies. Results: F4 equals it; a short call vertical at a 0.80 credit has `limit_price` "-0.80"; closing F4 is buy_to_close the Dec 25s and sell_to_close the Jan 30s; one review gives one id, a clone the same, a second review another. |
| 2026-11-29 | M4-04 | Done. Domain (`vega_domain::order_state`): `OrderState { Working, PartiallyFilled, Filled, Canceled, Expired, Rejected { reason }, Replaced { by } }`, `TradeEvent`, `Execution { id, qty, price, at }`, `OrderUpdate { broker_id, client_order_id, event }`, and `OrderTracker`, which applies each execution once by its id, never moves a state back, ignores anything after a final state, and starts tracking an order the stream mentions before its submission returns. `track(&SubmittedOrder)` marks a replaced order `Replaced { by }`; `SubmittedOrder` gained `client_order_id` and `replaces`. Gateway (`vega_alpaca::gateway::AlpacaGateway`, the `OrderGateway` port): `place` posts M4-03's body; `replace(old, new)` sends `PATCH /v2/orders/{id}` with the new review's qty, limit, time in force and client order id, and refuses new legs (`ReplaceChangesLegs`), since Alpaca replaces price and quantity only; `cancel` sends `DELETE` and is retried freely, its outcome coming from the stream. After an unclear answer (no response, 429, 5xx) a submission or replace waits the REST backoff, then asks `GET /v2/orders:by_client_order_id` before sending again, and takes the order if it is there; a 422 is looked up the same way, since a duplicate client order id means an earlier attempt landed. A 401 is `Unauthorized`; any other refusal, 403 included (Alpaca's buying-power refusals), is `Rejected { reason }` with Alpaca's message. `http::Method` gained `Patch`. Stream (`vega_alpaca::trade_stream::TradeStream`): JSON on the trading host's `/stream`, text or binary frames; auth, then `listen` to `trade_updates`; `new`, `accepted` and `pending_new` are `Working`, `partial_fill` and `fill` carry `execution_id`, `qty`, `price` and `timestamp`, `replaced` reads `order.replaced_by`, and a rejection without a reason says `NO_REASON`; other events change nothing. It reconnects with the quote stream's backoff and stops on refused keys; updates missed while disconnected are not replayed, so the consumer rereads open orders after a reconnect (M4-05). `stream::WebSocketConnector::json` skips the msgpack header. Event names and the shape of multi-leg fills are confirmed against recorded updates in M4-10. Results, against a broker that holds orders and refuses duplicate client order ids, and a JSON stream: new, partial fill, fill gives `Working`, `PartiallyFilled`, `Filled` with 3 filled; a 403 refusal gives `Rejected { reason: "insufficient options buying power" }` after one request, and a stream rejection `Rejected` too; each fill sent twice is applied once (applied: true, false, true, false); a reply lost after the broker took the order gives one POST and one lookup, one order, one client order id, and a request lost before it arrived gives POST, lookup, POST and still one order; resending the same review returns the order already held; cancel sends `DELETE /v2/orders/order-1` and the stream's `canceled` gives `Canceled`; replace gives `order-2` linked to `order-1`, which the tracker marks replaced. |
| 2026-11-29 | M4-05 | Done. `vega_desktop::journal::Journal` lives in the archive's SQLite file: schema version 2 adds `journal_strategies`, `journal_orders` (with the entry `analysis` as a BLOB), `journal_order_legs`, `journal_executions` (keyed by execution id) and `journal_lots`, and `store::open_connection` now opens and migrates the file for both. `record_order(submitted, at, analysis, into)` keeps the order, its legs and the analysis bytes; a multi-leg order founds a strategy (`Origin::Order`), a replacement joins the order it replaced, `into` names the strategy for a close or roll (M4-08), and a single-leg order founds none. `apply(update)` turns each new execution into one lot per order leg, ratio × units contracts signed by side, in the order's strategy or ungrouped; a repeated execution, a non-fill update or a fill of an order never recorded changes nothing (the last is M4-06's to reconcile), and a fractional unit count is `PartUnit`. `strategies()` nets each strategy's lots per instrument in first-fill order (`position`, `None` once flat); `ungrouped()` lists the rest; `group(lots)` takes ungrouped lots on one underlying into a `Manual` strategy (`AlreadyGrouped`, `MixedUnderlyings` otherwise); `ungroup(id)` frees its lots and later fills of its orders; `entry_analysis(id)` and `order_analysis(broker_id)` return the stored bytes. Each change is one transaction. Results: F4's order filled once (and replayed) is one `Order` strategy whose position equals F4, and −4/+6 filled one unit at a time equals −4/+6; a short put and two long calls filled singly stay two ungrouped lots (−1, +2), group into a `Manual` strategy that survives reopening, and ungroup back to the same lots, which also survives; `fixtures/ipc/f4_analysis.bin` stored at entry comes back byte-identical; after reopening (and opening the file as the archive in between) strategies, lots and the analysis are equal, the replayed fill is still ignored and recording the order again returns the same strategy. Not yet wired: the shell does not yet feed the trade stream into the tracker and journal, nor reread open orders after a reconnect; that comes with the review ticket (M4-09). |
| 2026-11-29 | M4-06 | Done. Alpaca's docs (read 29 Nov 2026) give option exercise as `OPEXC` in the API reference's `ActivityType` enum and in the option-events example, and as `OPXRC` in the account-activities guide's table; assignment is `OPASN`, expiry `OPEXP`, and each exercise or assignment also posts an `OPTRD` share trade on the underlying. Activities never reach the trade stream, and in paper appear the next day. `vega_app::reconcile`: `ActivityKind::from_code` maps both exercise spellings to `Exercise`; `Activity { id, kind, date, symbol, qty }`; `Book::new(holdings, applied ids)` holds `Holding { strategy, instrument, quantity, cost }`, and `reconcile(activities)` applies each activity not yet applied, oldest first, returning `Reconciliation { applied, unmatched, realised }`. Assignment takes k contracts from the short holdings of that contract, exercise from the long ones, oldest first; each delivers 100 shares a contract at the strike into the same strategy (a call to its long side, a put from it), merging with shares already there. Expiry removes the contract wherever held. A removed option realises its premium, its cost with the sign reversed, pro rata on a partial removal. Shares are made from the contract's own terms, not from the `OPTRD` record, which is marked applied and otherwise ignored, so an event and its trade never count twice; this also sidesteps the docs' exercise example, whose `OPTRD` price (90) disagrees with its own text (the 150 strike). Activity quantities are used unsigned, since the docs state no sign convention and their examples are inconsistent (expiry `-2`, assignment `2`); the holding's side gives the direction. An activity for a contract not held, or more contracts than held, or an adjusted contract (whose root the domain contract does not keep, as in M4-03), is unmatched and not marked applied, so it is retried. `vega_alpaca::mapping::activities_page` maps `GET /v2/account/activities` (an array mixing fills and non-trade activities) to an `ActivityPage { items, other, last_id }`, `last_id` being Alpaca's next `page_token`. Results: F4 (−2 Dec 25C at a $324 credit, +3 Jan 30C for $438) with `OPASN` of the Dec 25s and its `OPTRD` gives the Jan calls and −200 UVXY at 25.00 ($−5,000) in F4's strategy, realising +$324; F1 expiring worthless empties the book, realising −40, +110, +100 and −20, in all its $150 credit; F4's short calls expiring leave the Jan calls; a second pass, the same page twice in one call, and a book rebuilt with the applied ids all change nothing, and an unheld contract stays unmatched each time; `OPEXC` and `OPXRC` each exercise the Jan 30s into +300 shares at 30, realising −$438, and both map from a JSON page. Not yet wired: polling activities (at the open and after 9 pm ET on expiry days), paging through them, and writing the book back to the journal, which also needs per-leg fill prices for the cost (M4-07). |
| 2026-11-29 | M4-07 | Done. `vega_analytics::pnl::Ledger` holds one strategy's fills leg by leg at average cost: `Fill { instrument, quantity (signed), price }` adds `quantity × price × multiplier` to a leg's cost when it adds to the position, and when it reduces one realises what the reduced part brings less its share of the average cost, any part past flat opening the other way. `cost()` is the open legs' net cost, `realised()` the running total. `marked(mark)` values each open leg at its mark (typically `Quote::mark`, the mid of a fresh two-sided quote) into `MarkedLeg { value, unrealised }`, both `Stat<Money>`; a leg without a mark is `Unavailable` with the quote's reason, and `Total { amount, missing }` sums only the legs that have one and lists the rest (`is_partial`). Results: F4 filled at 1.62 (Dec, sold) and 1.46 (Jan, bought) costs $114.00 (−$324 and +$438); marked at 1.20 and 1.60 it is +$126.00 unrealised (+$84 and +$42); closing at those prices realises +$126.00 with nothing open and 0 unrealised; selling one Jan call at 1.60 realises $14 and leaves $292 of cost, and selling past flat opens a short costed at the fill; a one-sided Dec quote makes that leg `Unavailable(quote_one_sided)` and the total partial, $42 from the Jan leg alone; 200 short shares marked from 25.00 to 24.50 are +$100. Fills here are per leg. M4-04's trade stream carries only an order's net price per unit, so feeding the journal's lots into a ledger needs each leg's fill price, from the order's leg fills if Alpaca's multi-leg updates carry them (M4-10 records them) or from account fill activities. |
| 2026-11-29 | M4-08 | Done. `vega_app::tickets::close(position)` is `OrderDraft::close` on the position held; `roll(position, leg, to)` closes the whole leg and opens the same count in `to` on the same side, built with the new `OrderDraft::of_counts(underlying, [(instrument, side, intent, count)])` in lowest terms, and refuses a leg not held (`NotHeld`), the same contract, another underlying, or a contract already held (`AlreadyHeld`). Both attach the position with the new `OrderDraft::with_holding(position)`, which records each held option the order leaves open (net of its closing legs). M4-01's cover check now counts whole contracts rather than per unit, and takes in the held options: the shorts to cover are the order's opening shorts and the held shorts it leaves, the cover the order's opening longs and the held longs it leaves, matched as before (latest-expiring short first, earliest eligible long). An opening short without cover is `UncoveredShort { leg }` as before; a held short call the order strips of cover is the new `OrderError::LeavesShortUncovered { contract }`, while a held short put left bare is cash-secured, as a lone one is. Cover from a held long counts toward level 3 like cover inside the order. M4-01's nine checks pass unchanged. Results: closing F4 buys 2 Dec 25 calls to close and sells 3 Jan 30 calls to close, and validates at level 0; rolling the short leg to Jan 25 buys 2 Dec 25 calls to close and sells 2 Jan 25 calls to open (2 units of 1:1), passing at level 3 because the Jan 30 longs cover it, while the same legs without the holding are `UncoveredShort { leg: 1 }` and at level 2 `LevelTooLow { 3, 2 }`; rolling the short to Feb 2027, past the longs, is `UncoveredShort { leg: 1 }`; rolling the Jan 30 longs to Nov 2026 is `LeavesShortUncovered` for the Dec 25 call, and to Feb 2027 passes. Whether Alpaca itself counts held longs as cover for a new short in a multi-leg order is what M4-10 confirms. |
| 2026-11-29 | M4-09 | Done. **Engine.** `vega_app::tickets::prices(draft, chain)` prices an order from the chain's quotes exactly, per unit and positive a debit: natural (buy at the ask, sell at the bid), mid and opposite (buy at the bid, sell at the ask); a leg not in the chain, shares, or a zero on the side a leg trades is a `PriceError`. `limit_warning(limit, prices)` is `BeyondNatural { natural }` when the limit pays more than the natural price. `OrderGateway` gained `cancel`, and `vega_alpaca`'s `RestClient` now implements the port itself (the gateway's calls run on a borrowed client), so the shell's account submits. **Shell** (`vega_desktop::trading`). `ticket(TicketRequest { source, limit })` builds F4 (or any source) as `OrderDraft::open`, prices it, defaults the limit to the mid to the cent, and reports the warning, M4-02's buying-power estimate, the max loss (exact at expiry for one expiry; otherwise the estimate's bound, flagged `maxLossIsBound` and shown as "Loss bound", since the model's max loss is the analysis's) and the first check review would fail (a limit finer than a cent included), changing nothing. `review_order` runs the same and keeps the `ReviewedOrder` under a new `ReviewId` (the session's start in nanoseconds in the high 64 bits, a counter in the low) with the analysis bytes `analyze` last sent the screen for that source; `submit_order(reviewId)` is the only way to send, takes each review once (a failed send keeps it for a safe retry), tracks the order, and records it with that analysis in the journal, which now opens beside the archive. On live, `submit_order` refuses until `enable_live_trading("enable live trading")` this session; on paper there is nothing to enable; `AccountView.liveTrading` says when it is on. `cancel_order` and `order_status` act on orders sent this session; the app follows the trading stream (M4-04) into the tracker and journal whenever keys are saved. Permissions are assumed to be level 3, as paper accounts are, until the account's approval level is read; Alpaca checks again on submit. New IPC fixture `fixtures/ipc/f4_ticket.json`. **UI.** The strategy bar's "Review order" button, a disabled placeholder since M0, opens `Ticket` on the current strategy: legs, natural, mid and opposite as the shell's exact text, the limit, the warning, buying power and max loss, then Review, and only once review has answered, Submit; editing the limit goes back to draft and drops the review id (`ticket/state.ts`). After submit it shows the order's state and a Cancel button. The top bar shows "Live trading on" whenever it is, and on live with it off an enable that takes a second, confirming click. Results: F4 on F3's rounded quotes is mid 1.138539, natural 1.291024 and opposite 0.986054, at a default limit of 1.14 with buying power $1,114.00 and a loss bound of the same; a made-up review id and a sub-penny ticket send nothing, a review sends once as `order-1` under `vega-<review id>`, and a second review is a new id; review stores the analysis the screen showed, byte for byte; on live, submit is refused until enabled with the exact words, then the same review sends, and a new live session starts off; a limit of 1.30 warns naming 1.291024, 1.29 and below do not, and the warning does not block review. Vitest: the same prices on screen, no Submit before review or after an edit, the warning before review, and the indicator and two-click enable. Checked in the running app on paper (nothing submitted): F4's ticket shows 1.291024, 1.138539 and 0.986054, a 1.30 limit raises the warning naming 1.291024 with buying power $1,130.00, Review gives way to Submit and an edit takes it back; F1's ticket defaults to a 1.02 credit with buying power and max loss $398.00. The check moved the ticket to the existing "Review order" button and relabelled F4's $1,114.00 from "Max loss", which contradicted the statistics' −$148.28, to "Loss bound". |
| 2026-11-29 | M5-01 | Done, taken next because M4-10 is a probe for the account owner. `vega_analytics::multi_expiry::Horizon` gained `tenor_shocked(shock)`, which moves every surviving leg's vol by the shock at the 30-day tenor times √(30 / the leg's days to expiry) on top of the dynamics and any parallel shift, and `value_at(spot)`, profit and loss plus cost. `vega_analytics::scenario::scenario_grid(horizon, spot, axes)` values the position in every cell of `ScenarioAxes` (`standard()`: spot −20% to +20% in 5% steps, built as i/20 so the axis values are the nearest doubles, and IV −15, 0 and +15 points) into `ScenarioGrid { axes, spots, values[shock][move], current }`, with `cell(move, shock)` and `change(shock, move)` against the current value. The golden is `m5_01` in `anchors.json`, F4 today on F3 in closed-form Black-Scholes from the generator. Results: the zero cell is the current value exactly, F4's model debit $113.853769, so no change; all 27 cells match the golden within 1e-6, from $48.70 (−20%, −15 points) to $199.42 (+20%, +15 points); +15 points at unchanged spot adds $29.90 against 15 × tenor-weighted vega of $27.93, 7.1% apart, and −15 points loses $25.56. A parallel +15-point shift would add $74.18 instead, because it moves the long Jan calls as much as the short Dec ones; scaled by tenor, the shorts' vol rises √(49/21) ≈ 1.53 times as much, which is the point of the tenor-dependent shock for a calendar. |
| 2026-11-29 | M5-02 | Done. `vega_analytics::adjusted_delta::adjusted_delta(greeks_by_expiry, SpotVol { per_dollar, scaling })` returns `Deltas { black_scholes, adjusted }` in shares: the net delta plus, for each live expiry, its vega (per point × 100, so per 1.00 of vol) times the vol response there, `c` for `Scaling::Uniform` and `c · √(30 / days)` for `Scaling::TenorScaled`, so `c` is the 30-day response as M5-01's shocks are. That scaling is the time dependence of Hull and White's (2017) minimum-variance delta, with its dependence on moneyness left out. `fit(spots, vols)` estimates `c` per underlying as the least-squares slope, through the origin, of daily implied-vol changes on daily spot changes, and shrinks it by `shrinkage(n) = n / (n + 60)` (`SHRINKAGE_DAYS`), `n` the number of daily changes; spot must be split adjusted (M3-04). Unequal lengths, a non-positive or non-finite value, or a spot that never moves are `FitError`s. Results: a single Dec 25 call's adjusted delta is 100·Δ + 100·ν·0.02 from `vega_quant::black` within 1e-12, and a negative `c` lowers it; on 250 noise-free days `fit` returns `c` = 0.0137 within 1e-8, while the same series as traded across a 1-for-10 reverse split misses by more than half and, adjusted by M3-04's `DailyBars::adjusted`, is back within 1e-5 (the closes were written to six places); `shrinkage(60)` is exactly 0.5, and a 61-day fit keeps half its slope; F4 today is 15.7016 shares with a uniform 0.02 per $ and 9.9884 scaled by tenor (Black-Scholes 6.26), each matching the anchors' delta and vegas by expiry within 1e-4. |
| 2026-11-29 | M5-03 | Done. `vega_analytics::band::half_width(BandInputs { cost, risk_aversion, spot, gamma, rate, years })` is Whalley and Wilmott's H = (3·k·S·Γ²·e^(−r(T−t)) / 2γ)^(1/3), in shares, with Γ the position's gamma in shares per $ and T − t the time to its first expiry. `triggers(adjusted_delta, spot, half_width, TriggerGrid)` walks from today's spot toward each end of the grid (`TriggerGrid::around(spot)`: half to one and a half times spot, 200 steps a side) and returns the first price at which adjusted delta equals +H or −H, refined by Brent's method to 1e-12 in delta; a side on which it never reaches an edge inside the grid is `None`. The band is held where it is today, as the strip shows it. Results: F4 at k = 0.002, γ = 0.001 and 21 days (gamma −1.6215 shares per $, the anchors' and the profile's within 1e-6) has a half-width of 5.6902 shares; doubling k or halving γ widens it, and doubling gamma multiplies it by 1.587401 (2^(2/3)); zero gamma gives zero. With M5-02's tenor-scaled c = 0.02, F4's adjusted delta today (9.99 shares) is already above that band: falling spot brings it back to +H between 11.7 and 14 (delta rises to 14.6 around 17–20 first and stays outside), and above spot it stays outside across the grid, so that side is `None`. At k = 0.02 the band is ±12.26 shares, F4 starts inside it and leaves through +H on both sides; at every trigger reported, adjusted delta is on the edge within 1e-6. A far out-of-the-money call (0.47 shares today, 18.2 at 1.5× spot) has no trigger below a 10-share band and one above, and none either side of a 20-share band. |
| 2026-11-29 | M5-04 | Done. `vega_analytics::adjustments::candidates(Inputs { position, chain, delta_shares, borrowable, permissions, fill, share_half_spread })` lists, in order: shares to bring adjusted delta to zero (nearest whole share; a sale that leaves the account short only when borrowable); each short option rolled one listed strike down, then up, whole leg; one more, then one fewer, of each long option; close half (half of every leg, rounded down); close all. Each is checked as an order on the position held (`OrderDraft::of_counts` with `with_holding`, a trade that reduces a holding closing it) and dropped if M4-01 refuses it. Each option leg fills `fill` half-spreads from mid toward its quoted side, exactly in decimals; shares fill around spot with a given half-spread, since the chain has no stock quote. `cash` is what the trade pays, `friction` what the fill costs over mid. `rank(position, candidates, RiskModel)` scores each resulting position's P&L from its model value today to the horizon over lognormal terminal prices, path i's draw being the first normal of stream i under the seed (`vega_quant::paths::Normals`), as M3-08's `Outcomes::cvar` at the level and the variance, and orders by (CVaR after − CVaR before) / friction, largest first, ties in generator order. The test kit's `Anchors` gained `value(path)` for records. The golden `m5_04` is the generator's independent replay: F4 on F3 with M5-02's tenor-scaled c = 0.02 (adjusted delta 9.988 shares), fill 0.5, a $0.01 share half-spread, seed 20261130, 20,000 paths to the Dec expiry, CVaR at 95%. Results: the seven candidates and their trades match it in order (sell 10 UVXY; roll the Dec 25 calls to 24 and to 26; buy and sell one Jan 30 call; close half as buy 1 Dec 25, sell 1 Jan 30; close all); every cash and friction is equal exactly (roll down −$69.0376, friction $7.2486, also checked by hand); hard to borrow drops the sale of shares and keeps a purchase; closing all leaves CVaR and variance 0; CVaR before is −$143.85 and the ranking matches: close all (+$18.87 of CVaR per dollar), close half (+4.97), roll up (−5.45), roll down (−17.07), add one long (−77.53), remove one long (−389.81), sell shares (−1,864). Under these paths every candidate but closing raises the tail loss, and the short-share hedge most, since UVXY's upside at 100% vol is where a short stock leg loses; its friction of $0.05 magnifies that per dollar. On a 1:1 calendar, selling a long is dropped (it would leave a short bare), and at level 2 no roll is offered. |
| 2026-11-29 | M5-05 | Done. `vega_analytics::policy`: a position is anything implementing `Hedged` (its value and the delta to hedge at a step, given the underlying there). `run(position, path, Policy { half_width, cost })` holds it to the path's end with a share hedge starting at zero; at each step before the last, when delta plus the hedge lies outside ±half-width it trades to the nearest edge (Whalley and Wilmott's rule; zero width rehedges to neutral, infinite width never trades). `PathOutcome { unhedged, hedged, cost, trades, shares_traded }`: unhedged is the position's value at the end less at the start, the hedge earns its shares times each step's move, each trade costs k × |shares| × price, and hedged is unhedged plus the hedge's gain less costs (financing left out; with no trade it is unhedged exactly). `simulate(position, paths, policy, threads)` runs every path of M3-01's `Paths`, split across threads in order and summed in path order into `PolicyResult { outcomes, unhedged, hedged, mean_cost, trades }`. Results, on a 30-day at-the-money call (σ 0.20, 100 shares) over seeded GBM paths stepped daily: an infinite band gives every path's hedged P&L bitwise equal to unhedged, no trades and no cost; zero cost and zero width leave 1.04% of the unhedged variance over 4,000 paths, with 119,939 trades of 120,000 steps (deep in or out of the money, delta can sit at exactly 100 or 0 shares from one day to the next); on 100 → 102 → 99 → 101 with deltas 30, 45 and 12 and a ±10 band, the trades are −20, −15 and +13 shares, costing (20 × 100 + 15 × 102 + 13 × 99) × 0.002, equal to the simulation within 1e-12, and the hedge's gain is −20 × 2 − 35 × (−3) − 22 × 2; widths 0, 1, 2.5, 5, 10, 20, 40 and infinity never trade more as they widen, path by path over 1,000 paths; 1 and 8 threads agree to the bit over 1,001 paths. Positions that are profiles (a strategy on a market, adjusted delta from M5-02) are wired into `Hedged` with the hedge strip (M5-07). |
| 2026-11-29 | M5-06 | Done. `vega_app::prompts::prompts(&Lifecycle)` maps what the strip knows about a position (adjusted delta and the band's half-width, P&L and an optional profit target, spot and one expected move, the front expiry and its days left, the short legs, the borrow flag, and each surviving leg's IV against its entry and band) to the exact set of `Prompt`s that hold: `HedgeDelta` when |adjusted delta| exceeds the half-width; `TargetReached` at or above the target; `ExpiryRisk` when the front expiry is within `EXPIRY_WARNING_DAYS` = 5 and a short leg expiring then has its strike within one expected move of spot; `AssignmentShortStock` with it when the name is hard to borrow and such a leg is a call, since a short put's assignment leaves the account long stock, not short; `VolOutsideBand` when a surviving leg's IV is further from its entry than its band. `Prompter::update` returns only the prompts not already active and forgets those that have cleared, so a condition that persists is raised once and again only after it returns. Results: a table of 17 states built from a quiet F4 (delta 4 against a 5.69 band, 21 days to Dec, Jan IV at its entry) maps to exact sets: delta 9.99 or −6 → `HedgeDelta`, exactly 5.69 → none; P&L at or past the target → `TargetReached`, none without a target; 5 days to Dec with the short 25 call within the 3.99 move → `ExpiryRisk`, hard to borrow → also `AssignmentShortStock`, a short put instead → `ExpiryRisk` alone, 6 days, a spot of 18 or the short in Jan → none; Jan IV up 20 or down 16 points → `VolOutsideBand`, up 10 → none; a spike into expiry → four at once. The prompter raises `HedgeDelta` once, nothing for the same state again, `TargetReached` alone when it joins, and `HedgeDelta` again after delta returns to the band and leaves it. |
| 2026-11-29 | M5-07 | Done. **Shell.** `hedge(HedgeRequest { source, grid, cost, riskAversion, spotVolPerDollar, hardToBorrow })` (`vega_desktop::hedging`) measures the strategy today on its source's flat vol, rate and carry with sticky strike: Black-Scholes and M5-02's tenor-scaled adjusted delta, M5-03's band and triggers (gamma and time to the first expiry), M5-06's prompts (entry vols and a profit target are not known here yet, so only the delta and expiry prompts can fire), and M5-04's candidates ranked on 4,000 seeded paths to the first expiry. Each `CandidateView` carries its trades, exact cash and friction, CVaR after, the reduction and CVaR per dollar, and `change`, what it adds to the P&L at the first expiry point by point on the request's grid, cash included. `TicketRequest` gained `trades` (a trade against the position held: legs that reduce a holding close it, built with `OrderDraft::of_counts` and `with_holding`), and `vega_app::tickets::prices` prices an order of shares alone at spot. The ticket's max loss is now `MaxLossView` (`exact`, `bound`, `unbounded`, `notShown`), replacing M4-09's `maxLossIsBound`; an adjustment's is `notShown`, its effect being the candidate's curve. New IPC fixture `fixtures/ipc/f4_hedge.json`. **UI.** `HedgeStrip` sits under the strategy bar: Δ, adjusted delta, band ±H, trigger prices below and above (— where none), prompt chips, and Suggest, which opens the explorer table in ranked order with cash, CVaR after and CVaR removed per dollar. Selecting a candidate draws the current horizon curve as the ghost (grey) and the curve after it (green, the chart's new `candidate` layer) and opens the ticket pre-filled with its trades in the draft state ("Paper adjustment"); selecting it again clears both. The app asks on the analysis's own grid with defaults of 20 basis points, risk aversion 0.001 and no spot-vol response until one is fitted per underlying. Results: F4's view is Δ +6.26, adjusted +9.99 (c = 0.02), band ±5.69, trigger below at 13.11 and none above, prompt `hedgeDelta`, candidates close all, close half, roll up, roll down, add long, remove long, shares, each with a 303-point change; adjustment tickets close half as two closing legs with no problem, roll the short down as close and open and pass review, refuse selling the Jan longs down to one, and price 10 shares at −23.41. Vitest: the strip shows +6.26, +9.99, ±5.69 and 13.11 · — from the DTO, asked on the analysis grid; the explorer lists the fixture's order; selecting a candidate gives one green and one grey stroke and a draft ticket with its trades, no Submit and no review, and another candidate replaces it in draft. Checked in the running app on paper (nothing reviewed or submitted): the iron condor's strip reads Δ −0.74, band ±23.20, triggers 96.14 · 104.18; F4's, with the app's default of no spot-vol response, Δ and adjusted +6.26, band ±5.69, triggers 13.51 · 23.78 and "Delta is outside the band" (outside today, so 23.78 is where rising spot brings adjusted delta back to the edge); Suggest lists the seven candidates in rank order, the share hedge being "Sell 6 UVXY" at that delta; selecting "Close half" draws the green curve and opens a "Paper adjustment" ticket in draft (buy 1 Dec 25 call and sell 1 Jan 30 call to close, natural 0.222601, mid 0.160963, opposite 0.099325, limit 0.16, buying power ≈ $16.00). The grey ghost is the current horizon curve, which the black horizon line covers exactly, so it is drawn but not visible apart from it. |
| 2026-11-30 | M1-11 | Done: **accepted**. The account owner ran `cargo run -p vega-alpaca --example calendar_order -- --submit` on the OPRA feed at 17:43 UTC (12:43 New York). Quotes: Dec 25 call 1.36 / 1.66, Jan 30 call 2.10 / 2.50, so a net mid of 3.88 per unit; the probe sent F4 (sell 2 Dec 25 calls, buy 3 Jan 30 calls to open) as one `mleg` day limit order at 1.94, half the mid below it. Alpaca answered HTTP 200, and the order went `pending_new` → `new` → `canceled` on the probe's cancel, unfilled. So a 2:3 calendar back ratio is one multi-leg order at Alpaca, and M4-11 (sequenced multi-order entry) is not needed. The request, every reply and the summary are in `fixtures/alpaca/recorded/order_*.json`, order ids redacted, and pass M1-10's secret scan. M1-11's two checks on the recording now run: the order sent equals the probe's F4 body at that limit, every reply's order id is redacted, the verdict is accepted with `canceled` last, and with no rejection the board needs no M4-11. M1-10's recorded-payload tests had read `order_summary.json` as an underlying called "order"; they now take only summaries named by an upper-case ticker. |
| 2026-11-30 | M4-10 | Done: **accepted**. The account owner ran `cargo run -p vega-desktop --example round_trip -- --submit` at 18:00 UTC (13:00 New York) on the OPRA feed. The runner (`apps/desktop/src-tauri/examples/round_trip.rs`) drives the desktop shell's own path: `load_chain` for UVXY, F4's `ticket` (natural 4.51, mid 3.67, opposite 2.83), a limit of 1.83 from M1-11's `far_limit`, `review_order`, `submit_order` through `RestClient`'s `OrderGateway`, the `TradeStream` feeding the tracker, and `cancel_order`. Check 1: the stream reported `pending_new`, `new`, then `canceled`; nothing filled. Check 2: the body sent has exactly the fields of `fixtures/alpaca/order_f4.json`, top level and per leg (`mleg`, qty 1, ratio 2 and 3, `sell_to_open` and `buy_to_open`, limit "1.83", day), Alpaca answered `POST /v2/orders` with HTTP 200 and an order carrying `id`, `client_order_id` and `status`, and the cancel was `DELETE /v2/orders/{id}` → 204; the stream's `authorization` (`authorized`) and `listening` replies are as M4-04 waits for, and every trade update parses with `trade_stream::order_update`. M4-03's and M4-04's field names stand; nothing needed correcting. Updates also carry `event_id` and `at`, which M4-04 does not need, and a multi-leg order on the stream lists its legs, each with its own `filled_qty` and `filled_avg_price`: the per-leg fill prices the journal and M4-07's ledger need, once an order fills. Check 3: the ticket's buying-power estimate was 1183.00 (M4-02: 2 × the $5 strike gap × 100 + the $183 debit), and the account's options buying power went from 100000 to 98817, a change of -1183: the estimate was exact. Buying power fell by 2366, twice that, as Alpaca reports it on margin. To record the run, `TradeStream::with_tap` hands every JSON message to a channel, and `record::RecordingTransport` now keeps each request's method and body. The four `round_trip_*.json` files are in `fixtures/alpaca/recorded/`, order ids redacted, passing the secret scan; M4-10's three checks read them. |
| 2026-11-30 | M6-01 | Done. `vega_analytics::backtest::run` replays a `Rule` over one underlying's `ChainSnapshot`s, taken as an iterator in strictly increasing time and walked once, so a decision can only see its own snapshot and what came before. A rule says what to open when flat (`enter`) and, shown a `Position` (profit and loss if closed at that snapshot's fills, max profit at expiry from the entry fills, days to the front expiry), whether to close it (`exit`). `Managed` pairs an entry choice with an `ExitPlan` of profit target, dollar stop and days-to-expiry exit, checked in that order; `ExitPlan::half_profit_or_21_dte` is the plan's rule. Fills move from mid by `share_of_half_spread` × the half-spread against the trader, default 1, so buys fill at the ask and sells at the bid; a leg fills only on a two-sided quote at most 15 minutes old (as on the live screen); shares fill at spot. A trade still open at its front expiry's 16:00 New York close is settled there, expired options at intrinsic against that snapshot's spot. A close that cannot be filled is logged as `could_not_exit` and the trade stays open; an entry that cannot be filled, as `could_not_enter`. The `Report` carries the `Fidelity` (`quoted`, `trade_based`, `synthetic`; M6-02 and M6-03 add the last two), the fills, one `Decision` per snapshot, the trades with per-leg entry and exit fills, and a summary (closed, wins, total, best, worst, max drawdown of cumulative closed P&L). Money is `Decimal` throughout. Check 1: a short put spread entered at snapshot 1 and closed by signal at 3 fills at 2.00 and 0.90 for a 110 credit, is held at -10 on snapshot 2 and closes at 1.10 and 0.30 for +30. Check 2: altering snapshot 3 leaves decisions 1 and 2 equal in `Debug` and JSON, for both a scripted and a managed rule, and equal to a history cut after snapshot 2. Check 3: default fills are exactly bid and ask; share 0 fills at mid (+55) and 0.5 at mid ± a quarter of the spread (+42.5); 1.5 is refused. Check 4: 50% of max profit or 21 DTE does not fire on a day the mid shows +60 but the fills +45, fires the next day at exactly +55, fires on the 21-DTE snapshot (Nov 27 for Dec 18) and not at 22 when the target is never met, and on a snapshot meeting both reports the target. Check 5: two runs serialise to the same bytes over an eight-snapshot history that takes a target, a stop, a 21-DTE exit and a refused entry. An extra test settles a spread at expiry (spot 93: -200 to close, -90) and values one still open at the end at the last fills (-99). Not yet: the predicted-against-realised view (`analyze` at entry), IV-percentile buckets and hedge policies on the same trades, which belong with the history view. |
| 2026-11-30 | M6-02 | Done. `vega_analytics::replay::ModelReplay` prices a chain at each daily close of split-adjusted `DailyBars`: realised vol from the returns up to that close, either the root mean square of the last n log returns (`RealisedVol::Trailing`) or M3-05's HAR forecast of the variance over each expiry's trading days (calendar days × 252/365, at least 1), refitted at every close (`RealisedVol::Har`), both annualised over 252; implied vol = `ratio` × realised; a flat rate and carry yield; any `Pricer`. The grid (`ChainGrid`) lists the next three monthly expiries (third Fridays after the close; exchange holidays are not modelled) and strikes at a step (by default 1, 2.5 or 5 × a power of ten at about 1% of spot) within spot × exp(±4σ√T) per expiry. Quotes follow the shared fixtures exactly: mid = model value rounded to six decimals (half-even), bid and ask max(0.01, 2% of mid) either side, rounded, bid floored at 0 (`Spread`). Snapshots are at 16:00 New York, now `backtest::market_close`. A close with no chain is skipped with a reason (`no_return`, `too_short`, `har_unfitted`, `no_vol`, `spot_out_of_range`, `pricing_failed`) and listed in the report. `ModelReplay::backtest(rule, config)` feeds the chains to M6-01's engine; the `ReplayReport` carries the model, grid, spread, skipped days and the backtest. Check 1: thirty closes alternating between spot and spot × e^a have a 20-day trailing realised vol of a√252; with realised 0.16 and ratio 1.25 the replay's 2026-11-18 chain reproduces every bid and ask of F1's chain (`fixtures/chains/test_synthetic.json`, 82 contracts) exactly, and with realised 0.50, ratio 2 and r = 0.04 its 2026-11-27 chain reproduces F3's (164 contracts, both expiries) exactly. With HAR, each expiry's realised vol equals `sqrt(har::forecast_at(rv, t, h) × 252 / h)`, implied is exactly 1.3 × it on every expiry, and doubling every later close leaves the chain unchanged. Check 2: the label is not a parameter: every `ReplayedChain`, every `ReplayReport` and its backtest are `fidelity: synthetic`, under HAR and trailing vols, with a trading rule, a rule that never trades, and a history too short to price, and the JSON has it twice and never `quoted`. A close whose strikes would reach $100,000, the most a strike can be, skips as `spot_out_of_range`; UVXY's repeated reverse splits may put its early split-adjusted history there (not checked against real bars), in which case a replay through 2018 or 2020 will need the history rescaled. Note for later: a third Friday that is an exchange holiday (Juneteenth 2026) should expire on the Thursday. |
| 2026-11-30 | M6-03 | Done. `vega_analytics::reconstructed::BarHistory` takes the underlying's `DailyBars` (one session per bar) and each session's `OptionBar`s by date, with M3-11's `BarRules` and `Rates`. `day(i)` builds M3-11's closing chain (bid = ask = close, at 16:00 New York) and its IV30 by M1-09's `baseline`, with the bars used and excluded counted; `iv_series()` gives one `(date, Option<f64>)` per session, `None` where skipped or without an IV, the shape `iv_standing` takes. A session with no option bars (no entry, or an empty list) skips as `missing_bars`, one whose bars all fail the rules as `no_usable_bars`, and bars that do not make a chain as `bad_chain`; nothing is filled in. `backtest(rule, config, spread)` runs M6-01's engine with `Fidelity::TradeBased` over the sessions with a chain, listing the skipped ones. A closing trade is not a quote, so the backtest widens each close by a spread and quotes it at the close (the rules already demand a late last trade): `TRADE_BASED_SPREAD` is max(0.05, 5% of the close) either side, wider than the 2% the synthetic chains use, so default fills pay the close plus that. M6-02's quote rule is now `Spread::around`, shared by both sources. Check 1: eight sessions of Black-Scholes bars at vols from 0.35 to 0.60 (strikes 80 to 120, Dec 11 and Jan 15) give back every vol within 3e-8 (all 164 bars used each day). Check 2: removing one session's bars, emptying another's and thinning a third's below 10 contracts skip exactly those three, with reasons, and leave their IVs `None`; a session with the Dec 11 calls thin is used with 123 bars and 41 excluded, and still recovers 0.38; a backtest makes decisions on the other five sessions only. Check 3: every `ReconstructedDay`, and every `ReconstructedReport` and its backtest, trading or not, and with no sessions at all, are `fidelity: trade_based`, never `quoted` or `synthetic`. An extra test pins the fills: a long call bought at the first close + max(0.05, 5%) and valued at the last close less the same. |
| 2026-11-30 | M6-04 | Done. `vega_analytics::journal::report(trades)` takes the journal's closed trades as `ClosedTrade { pop, p50, pnl, reached_half_profit }` (the POP and P50 the entry analysis showed, the realised P&L, and whether half the max profit was reached at a close before closing) and gives a `JournalReport`: trades, wins (P&L above zero; breakeven is not a win), realised P&L, and a `Calibration` each for POP against a profitable close and for P50 against reaching half the max profit. A trade missing the forecast or its outcome is not scored for it; a probability outside [0, 1] is `BadProbability`. `calibration(pairs)` bins forecasts by tenths ([0.9, 1] the last) and gives each non-empty bin's mean forecast, share come true and count, plus the Brier score, mean (p − o)², `None` with no forecasts. Means use Neumaier's compensated sum: a plain sum of ten 0.6s is 5.999999999999999, a mean of 0.5999999999999999, and check 1 asks for 0.6. Check 1: ten trades at POP 0.6 with six profits give exactly one row (0.6, 0.6, 10). Check 2: the golden is new in `tools/goldens/generate.py` (`m6_04`): thirty hand-written trades across seven bins, including the 0.70 edge and 1.00, scored in exact rational arithmetic: Brier 0.177943333333, matched within 1e-12, as are all seven rows; the same trades through `report` give the same table, a constant 0.5 scores 0.25 and a perfect forecast 0. Check 3: an empty journal gives no trades, no wins, zero P&L, no rows and no Brier score for either forecast (`is_empty`). Not yet: the desktop shell does not yet read the journal and M4-07's ledger into `ClosedTrade`s, nor record whether a trade reached half its max profit; that belongs with the history view's UI. |
| 2026-11-30 | M6-05 | Done. `vega_analytics::calibrated`, three `TerminalDistribution`s built from others. `Rescaled::new(inner, forward, implied_vol, forecast_vol)` is DESIGN's first L1 → L3 transform: an outcome x maps to F·exp(s·ln(x/F) + c) with s = forecast / implied, so log variance is multiplied by s² (`variance_factor`), and c = −ln E[(X/F)^s], by Simpson's rule over z in [−10, 10] through the inner quantile, keeps the mean at the forward; on a lognormal it is exactly the lognormal at the forecast vol. `BetaCalibrated::new(inner, a, b)` is the two-parameter calibration of the CDF, G = I(F; a, b), with the regularised incomplete beta function by its continued fraction (Lentz, `libm::lgamma` for the prefactor), its inverse by Brent, the upper tail as I(1 − F; b, a) from the inner survival function; `fit_beta(pits)` estimates (a, b) by moments from past PIT values (maximum likelihood and the recursive re-estimation DESIGN mentions are later work). `Pool::new(components)` is a linear opinion pool with weights normalised to sum to one; its quantile is solved between the components' quantiles. `Gate { margin, min_origins }` (default 5% and 12 origins, about a year of non-overlapping 21-day forecasts; both are my defaults, not from DESIGN) makes L3 the default only when, on the origins both models were scored on, there are at least `min_origins` and L3's mean CRPS is at most (1 − margin) × the incumbent's; `decide` reports the shared origins and both means. Check 1: rescaling a vol-1.00 month to realised 0.80 gives `variance_factor` 0.64 (±1e-6), a quantile-measured log variance ratio of 0.64 (±1e-6), and the vol-0.80 lognormal's cdf, pdf and sf within 1e-9 relative on 60 points from 33 to 210; the sample mean is at the forward within 4 SE. Check 2: five weight sets (including a zero weight and weights near 1e-9) normalise to sum 1 within 1e-15, in proportion; the pooled cdf is the weighted one and its quantile inverts it within 1e-12; two copies of one lognormal pool, at three weightings, to its pdf, cdf and sf within 1e-14 and quantiles within 1e-12; an empty pool and negative, all-zero or NaN weights are refused. Check 3: (1, 1) leaves the cdf, sf and pdf within 1e-14 and quantiles within 1e-12; I_u(1, 1) = u within 1e-15 on 101 points and the (1, 1) density is exactly 1; away from it, I_0.5(2, 3) = 0.6875 and I_0.3(2, 2) = 0.216 within 1e-15; evenly spread PITs fit to (1, 1) within 1e-5. Check 4: a nine-row table: 6% better over 12 origins passes, 4% does not; much better over 11 does not; worse does not; better on average but not on every origin passes; L3 scored on only 11 of 12 shared origins does not; with margin 10% over 3, 11% passes and 8% does not; no history does not. Not yet wired: no screen picks L3, and L3 is not on the scoreboard. |
| 2026-11-30 | M6-06 | Done. `vega_analytics::etp`. `EtpModel { spot, decay, vol, reversion, jump_rate, jump_mean, deviation }`: ln S(t) = ln S(0) + d·t + y(t), dy = −κy dt + σ dW + J dN − λη dt, J exponential with mean η. The compensation makes d the mean log return whether or not jumps are on (with y(0) = 0). Each step is the exact OU step for the diffusion; normals are M3-01's `draws` for the spec, so with κ = 0 and no jumps the price is stepped with GBM's arithmetic (S·exp(d·dt + σ·√dt·z)); jump counts (Poisson by inversion) and sizes come from a uniform stream per path keyed off the seed, so paths are the same on any thread count. `paths(spec, threads)` and `terminal_log_returns`. Term structure: `term_structure_proxy(short, mid)` gives the short-term ETP's close over the mid-term one's, in `Decimal`, on the dates both have; `SlopeDrift { base, sensitivity, neutral }` maps the proxy to a decay, base + sensitivity · ln(proxy / neutral). Which ETPs to use (VIXY over VIXM, say) and the sensitivity are not yet chosen, and nothing fits `SlopeDrift` yet. `fit(log_prices, dt)` (and `fit_bars`, a trading day apart): least squares of x(k+1) on 1, t(k), x(k), solved by partialling out the trend (Frisch–Waugh) since a trending log price is nearly collinear with time; φ = e^(−κ dt), d = time coefficient / (1 − φ); the residuals are fitted by maximum likelihood (Nelder–Mead in log sd, logit share and log size) as a mixture of normal days and normal-plus-exponential days. φ ≥ 1 falls back to no reversion. Check 1: with κ = 0, no jumps, d = −0.5 and σ = 0.5, the paths equal GBM's at drift −0.375 bit for bit (2,000 paths, plain and antithetic, 1 and 4 threads), and so do their terminal statistics. Check 2: d = −1.8 over a quarter, 100,000 paths: mean log return −0.44948 without jumps and −0.44916 with 8 per year, against −0.45 (SE 0.00086 and 0.00115). Check 3: log-return skewness 0.775 with jumps, −0.003 without (SE 0.0077); 1 and 8 threads give the same jump paths. Check 4: the golden is new in `tools/goldens/generate.py`: twenty years of daily log prices (d −1.5, σ 0.85, κ 6, λ 8, η 0.20), simulated in Python from the seed's normal stream 0 and a uniform stream 1, written to `fixtures/goldens/etp_synthetic.json` with each tolerance, four times the Rust fit's RMS error over 40 seeded 20-year series (decay ±0.04 absolute; vol 6%, reversion 65%, jump rate 65%, jump size 60% relative: about 160 jumps in 20 years pin those last three only loosely; κ's estimate leans 8% high, as a short AR(1) does). The fit gives d −1.497, σ 0.843, κ 6.62, λ 9.12, η 0.207. Check 5: three common dates of two series with one gap each give exactly the `Decimal` ratios. M0-07's list of generated files now includes the new golden. |
| 2026-11-30 | M6-07 | Done. New crate `crates/vega-py` (lib `_vega`, cdylib and rlib; in xtask's dependency table with domain, quant, analytics and app). The boundary is JSON: `analyze_json(request)` reads underlying, as-of, spot, legs (expiry, strike, right, quantity), `entry_cost` (dollars, or `"mid"`), vol, rate, carry yield and optional quotes and distribution into an `AnalysisRequest` and a chain, runs `vega_app::analysis::analyze`, and returns the `Analysis` as JSON; a bad request is an error sentence. The PyO3 module (`vega._vega.analyze_json`, PyO3 0.30.1, abi3 from Python 3.10) is behind the crate's `python` feature, off in the workspace, so plain `verify` builds and tests the crate with no Python; maturin turns it on with `pyo3/extension-module` (`pyproject.toml`, mixed layout: `python/vega/__init__.py` gives `analyze(dict) -> dict` and the fixtures `F1` and `F2`). `verify --full` now lints the crate with the feature on (step `python`), and runs the two checks as release checks. maturin 1.16.0 was installed into pyenv's Python 3.10.11 for this, with the account owner's approval, as was PyO3 from crates.io. Check 1 (`m6_07_release_analyze_f1_from_python_equals_the_rust_goldens`): the wheel is installed offline into a fresh venv under `target/m6_07/` and `tests/python/test_m6_07.py` runs in it: `vega.F1` is the request the Rust test analysed; `vega.analyze(F1)` has the same fields and strings as the Rust engine's analysis and every number within 1e-12 (relative above 1); max profit 150, max loss -350, breakevens 93.50 and 106.50, and POP, P&L today, the four Greeks and the three percentiles within 1e-12 of the generated goldens (relative above 1: P&L today, $47.94, differs by 1.6e-12, which is per-share noise of 1e-14 times the 100 multiplier plus the goldens' 12-decimal rounding; everything else is within 5e-13); a negative spot raises `ValueError`. The same comparison with the goldens runs in plain `verify` through `analyze_json` in Rust. Not bit for bit across the boundary: the same compiled engine gives last-bit differences (about one ulp in breakevens, the grid curves and the density) inside Python and in a native process, most likely because CPython switches off the Windows C runtime's FMA3 paths for exp and log. Check 2 (`m6_07_release_the_wheel_builds_on_windows`): maturin builds `vega-0.1.0-cp310-abi3-win_amd64.whl` in its own target directory, and it holds `vega/__init__.py` and `vega/_vega.pyd`. Found on the way: from Rust, `Command::new("python")` skips pyenv-win's `.bat` shim and runs the Microsoft Store's Python 3.11 (WindowsApps); the M6-07 checks ask `cmd` instead (or take `VEGA_PYTHON`), so they use the shell's `python`, pyenv's 3.10.11. `xtask goldens` still finds Python the direct way, so the golden generator has been running on the Store's 3.11. |
| 2026-11-30 | M6-08 | Done. Oldest macOS tested: 26.7.2 (build 25G332) on Apple Silicon (arm64), CI's macos-latest runner (image macos-26-arm64 20261123.0526.1), where `verify` passes (run 46537921858 on `da7b0a5`). Also tested: macOS 27.2.1 on arm64, the account owner's Mac, where `cargo xtask verify` passes. The account owner accepts this as the supported range for now; Intel Macs are untested. Check 1: the gate's Vitest step, which includes the three chart draw-call snapshots (M4-09), passes on both. Generated files (goldens and IPC payload fixtures) are checked for freshness on Windows only: they are floating-point output, and Apple's libm gives different last bits, which a minimiser's argmin or a finite difference magnifies past any useful tolerance (1e-9 was tried and failed by 1.4e-9 on a finite-difference gamma and 9e-9 on an argmin). Off Windows, `goldens --check` reports itself skipped, `m0_07_committed_files_match_the_generator` and `m0_15_f1_curve_payload_is_current` are ignored, and M2-12 check 5 compares the curves' shape instead of their bytes; `bindings.ts` is text and is still checked everywhere. Also from bringing up CI: the golden generator adds floats left to right (`plain_sum`), so Python 3.12's compensated `sum()` cannot move a golden; the gate's test step uses `--no-fail-fast`; CI pins Python 3.12 and runs the UI tests even when an earlier step fails. On the account owner's Mac (27.2.1, arm64), `npm run tauri -- build --bundles app --config '{"bundle":{"active":true,"macOS":{"signingIdentity":"-"}}}'` builds `target/release/bundle/macos/Vega.app`, ad-hoc signed; `codesign --verify --deep --strict` passes and the app opens. Bundling stays off in `tauri.conf.json`, so a plain `tauri build` produces only the `vega-desktop` executable; Developer ID signing and notarisation are not set up. |
| 2026-11-30 | — | Review of the finished plan against the code (`cargo xtask verify` passed; nothing changed). The numerics, the surface, the order typestate and mapping were found correct. What it found is drafted as M7 to M11, 31 units, unticked and awaiting approval: trading safety (a fill arriving before the journal records its order is lost; fixtures and unheld positions can reach a ticket; tickets price on a chain of any age; the loss bound nets shorts across expiries), one live market model (the live ATM IV, IV30 and L0 vol still use `LIVE_RATES` with no carry; the hedge strip is flat-vol Black-Scholes with no spot-vol response; whole-day time refuses everything on expiry day), a strategy builder (templates are the fixtures' presets and legs are read-only), wiring (path statistics, history, positions, hedge controls, settings, backtests, L3 and L4 have no command), and model fixes (eSSVI calendar conditions are necessary but not sufficient; L2 has a frozen variance path and a risk-neutral drift; L4's fit leans to mean reversion; the scoreboard ranks over different periods; replayed exits fail silently). Decisions the units wait on are listed under M11. Not drafted: discrete dividends, chart editing, packaging, the quote stream. |
| 2026-11-30 | — | M7 to M11 approved by the account owner. Added "Deferred, to draft later" under M11: discrete dividends, draggable strikes, target and stop lines, packaging and signing, and the quote stream, each with where it stands and its likely home. |
| 2026-11-30 | M7-01 | Done. **Port and adapter.** `AccountSource::positions` returns `PositionLeg { instrument: HeldInstrument::{Option(OccSymbol), Shares(Symbol)}, quantity, average_entry }`; `vega_alpaca::mapping::positions` maps `GET /v2/positions` (`RestClient::positions`), taking the sign from `side` and dropping `qty`'s own, so a short written `-2` or `2` maps the same; a fractional or zero quantity, an unknown `side` or `asset_class`, or an unparseable symbol fails the page naming the field. The payload `fixtures/alpaca/positions.json` is hand-written from the documented schema; M7-07 records a real one. **Shell.** `Trading` keeps `Holdings::{NotRead, Unreadable(why), Read { at, legs }}`; `trading::refresh_holdings(shell, max_age)` rereads them unless read within `max_age` on the shell's clock, and a failed read replaces what was held. The Tauri commands `hedge`, `ticket` and `review_order` became async and refresh first: 5 seconds (`HOLDINGS_MAX_AGE`) for the first two, always for a review. The command functions stay synchronous and read the cache. `TradeError::{OfflineSource, HoldingsNotRead, NotHeld { leg }, ExceedsHolding { held, asked }}` reaches the UI as the new `IpcError::Refused { code, message }` (`offline_source`, `holdings_not_read`, `not_held`, `exceeds_holding`). A ticket or review on a fixture source is refused before anything else. An adjustment (`TicketRequest.trades`) needs the position on screen held leg for leg, same side and at least its size (`check_held`); each trade's intent comes from what the account holds of that instrument, a trade that would close more than is held is refused instead of becoming an opening leg, and the order's cover (`with_holding`) is every option the account holds that the chain lists, not the strategy on screen. `permissions(holdings, underlying)` gives level 3 as before and `shares_held` = long shares less 100 per call already short on that underlying (`free_shares`); held long calls that cover those shorts are not counted back, so it errs low, and with no holdings read it is 0. The hedge view gained `explorer_note`: candidates are generated only for a live source the account holds; a proposed strategy and a fixture get the strip's measures, no candidates, and the reason. **Choices.** An adjusted series is never matched to a holding (its contract does not keep the root it trades under). Opening a new position needs no holdings read; only adjustments do. A held option in an expiry the loaded chain does not list is left out of the cover. **Changed with this.** M4-09's and M5-07's shell checks priced tickets on the fixture source, which is now refused, so the code generator gained `f3_listing` (F3 as a broker lists it), `f3_shell(environment, positions)` and `f4_holdings`, and those checks run on that live chain: M4-09 check 1's figures are unchanged and `fixtures/ipc/f4_ticket.json` is byte-identical. `fixtures/ipc/f4_hedge.json` (the fixture) now has no candidates and the note; new `fixtures/ipc/f4_held_hedge.json` is F4 held on live F3, with the seven candidates in the same ranked order. Its strip differs a little from the fixture's (delta +6.33 against +6.26, band ±5.68 against ±5.69) because the live path measures its own ATM vol and carry: M8-02 and M8-04 are where those meet. **UI.** Review is disabled on a fixture with the reason as its title (`OFFLINE_ORDERS`); the explorer shows the note when there are no candidates; `describeError` reads `refused`. **Results.** Check 1: both commands refuse a fixture with `offline_source`, with and without a broker, adjustments included; Vitest finds Review disabled with its reason and no ticket. Check 2: the payload maps to −2 Dec 25 call at 1.62, +3 Jan 30 call at 1.46 and 100 UVXY at 22.905. Check 3: close half of F4 held is buy-to-close and sell-to-close and passes review; held by nobody it is `NotHeld { leg: 0 }` from ticket and review alike, and a table covers the short alone, too few longs, the wrong side and a larger holding. Check 4: selling 5 against 3 long is `ExceedsHolding { held: 3, asked: 5 }`, buying 3 against 2 short likewise, and exactly what is held closes. Check 5: 100 shares cover one short call; none, 99, or 100 of another name do not; shares already behind a short call are not counted twice. Check 6: seven candidates for F4 held, none for the same legs proposed or partly held or for the fixture, with equal measures. `verify --full` passed: 585 Rust tests (8 of them the release step), Vitest 55. Not checked in the running app: the positions call has never met the real API (M7-07), and no key is saved in this session's build. |
| 2026-11-30 | M7-02 | Done. **Journal.** Schema version 3 rebuilds the journal's tables: an order is keyed by its client order id, its broker id is nullable and unique, it keeps a `state` (`pending`, `unsent`, `working`, `partially_filled`, `filled`, `canceled`, `expired`, `rejected`, `replaced`) and a `detail`; an execution holds whole `units` and a `source` (`stream` or `reread`); `journal_parked` holds fills waiting for an order. Orders already in a file are taken as `working`, so the first reread settles them; a version 2 file with F4 filled reads back the same strategies. `Journal::record_pending` writes the order before it is sent and `acknowledge` gives it the broker's id; `record_order` remains, doing both. `apply` finds the order by broker id or, failing that, client order id, and learns the broker id from the fill; a fill of an order it does not know is parked and applied when the order is recorded (what stays parked is an order Vega did not send). It records a fill in any state and moves the state forward only. `reconcile` takes the broker's report: units the journal lacks become one execution `reread:<broker id>:<filled>` at the price that makes the order's average the broker's. `unsettled` is what to reread: open orders, and any marked filled whose executions fall short of its quantity. **Port and adapter.** `OrderGateway` gained `client_order_id(order)` and `report(client_order_id) -> Option<OrderReport>`; Alpaca's is `GET /v2/orders:by_client_order_id`, retried on an unclear answer, `None` on 404, and refused keys are an error, not an absence. `gateway::order_report` maps `status`, `filled_qty`, `filled_avg_price` and `filled_at`; a status that is not an end reads as open. **Shell.** `submit_order` records the order, then sends it; if the record fails the order is not sent, the review is kept and the error is returned. A write that fails after sending is returned in `SubmittedView.journal_problem` and kept by the session; `OrderStatusView` and the new `open_orders` command carry it, and so does a failed fill or a journal that would not open. `reread_orders` puts each unsettled order before the tracker as the journal has it (new `OrderTracker::restore`), then asks the broker and reconciles; a pending order the broker has never heard of is marked `unsent`, and sending its review again makes it pending once more. It runs at startup and each time the trade stream starts listening. `cancel_order` accepts any order the journal holds. **Domain.** `OrderTracker::apply` adds a new execution after a final state and leaves the state alone. **Choices, where the unit's text was not followed to the letter.** (1) The reread is one lookup per order by client order id, not a `GET /v2/orders` listing: it finds a pending order that has no broker id yet, and needs no paging. (2) The trigger is the new `StreamStats::listens`, not `reconnects`: `reconnects` moves before the new connection is opened, so a reread then could miss a fill that lands before the stream listens. `listens` also moves on the first connection. (3) A reread and the stream can report the same fill. A stream fill that would take an order past its quantity removes reread units to fit, and one that lands on an order still holding reread units asks for another reread, where a journal count above the broker's gives up reread units. Stream executions are never removed. **UI.** The ticket shows the journal's problem as an alert, with the order still shown as sent; a failed submit shows the error and keeps Submit. `OpenOrders` in the top bar lists open orders with a cancel each (disabled until the broker has answered) and shows the journal's problem when there is no ticket; it asks every 5 seconds and shows nothing when there is neither. **Results.** Check 1: a fill applied while the broker holds the submission open is in the journal once, as F4 in the order's strategy, before and after the reply; the same with an update that names no client order id, parked then applied. Check 2: on Alpaca's own gateway with the reply lost, a fill during the lookup is recorded once and one order is placed. Check 3: filled while the stream was away, the reread records it at the broker's price; two more rereads change nothing and do not ask the broker again; with one of three units already recorded at 1.10 and the broker's average 1.12, the reread adds two at 1.13. Check 4: a new shell on the same file takes the fill. Check 5: with a journal table dropped the submit returns the error, nothing reaches the broker and the review can be sent once the table is back; a failure after sending comes back in the view and with the status; Vitest finds both on the ticket. Check 6: the final fill of two then a partial of one gives filled 3 in the tracker, the status and the journal, state filled, replays adding nothing. Check 7: an earlier session's order is listed, has a status, and its cancel reaches the broker; an id Vega never sent is refused; it is listed even when the broker cannot be reached. `verify --full` passed: 616 Rust tests (8 of them the release step), Vitest 62. Not checked: nothing here has met the real API or a real fill, and how Alpaca reports the fills of a multi-leg order (one update for the order, or one per leg) is still unrecorded; M7-07 is where both are probed. The journal view is not on screen yet, so an order left `unsent` shows only in the journal file. |
| 2026-11-30 | M7-03 | Done. **Departure from the unit's Build line.** The live chain's `as_of` was not changed to the fetch time. It stays the newest quote's time, and the fetch time is kept beside it: `LiveChains::load_at(…, now)` records it and `LiveChains::fetched` returns it. Every analysis measures staleness against `as_of` with the 15-minute `STALE_AFTER`, so dating the chain by the clock would have made every quote stale after the close: no ATM vol, no market model, and an archive job (which runs after the close) storing unavailable figures. The ticket alone judges age on the clock, which is what the checks ask. **Built.** `vega_app::tickets::freshness(draft, chain, fetched, now)` refuses with `Unfresh::StaleChain { age }` when the chain was fetched more than `CHAIN_MAX_AGE` (60 s) ago or never by the clock, and otherwise with `Unfresh::Quote { leg, quality }` for the first option leg whose quote is not two-sided and within `QUOTE_MAX_AGE` (30 s) of the clock. The shell's `load_chain` and the archive job load with the clock. `TicketView` gained `problem_code` (`stale_chain`, `quote_crossed`, `quote_one_sided`, `quote_empty`, `quote_stale`) and `quotes_as_of` (the fetch time, `HH:MM:SS ET`); a freshness problem comes before the others, the prices are still shown, and review refuses with the same message. A leg with no market on the side it trades is reported as its quote's quality. **UI.** The ticket takes `reloadChain`: it loads the chain when it opens and prices only after the reply, loads it again before `reviewOrder`, and when a pricing says `stale_chain` reloads once and prices again (not again until a pricing comes back fresh). A stale chain does not disable Review, since Review reloads; any other problem does. Typing a limit does not reload. The ticket shows "Quotes as of HH:MM:SS ET". **Staging outside the session (the account owner's decision, 2026-12-01).** The unit as drafted judged every quote against the clock, which refused every option ticket outside market hours. An order must be stageable in the evening for the next session, so the 30-second rule now holds only in the regular session (`vega_domain::in_regular_session`: Monday to Friday, 09:30 up to 16:00 New York; holidays and early closes are not known, so on those days the clock rule still applies and a ticket is refused). Outside it a leg's quote must be two-sided and within `CLOSED_QUOTE_MAX_AGE` (15 minutes) of the chain's newest quote, the chain must still have been fetched within 60 seconds, and the ticket carries `session_note`, shown as a warning: the prices are the market's last quotes, not live ones. **Results.** Check 1: quotes stamped 10:00:00 are `TwoSided` with the clock at 10:00:30 and `Stale` at 10:00:31, in `freshness` and through the shell's ticket (`quote_stale`, leg 1). Check 2: fetched at 10:00 with the clock at 14:00 gives `stale_chain` ("loaded 4 hours ago") and review is refused; 60 seconds passes and 61 does not. Check 3 (Vitest): one `loadChain` before any pricing, and Review calls `loadChain` then `reviewOrder`. Check 4: the Jan 30 call crossed gives `quote_crossed` naming leg 2, the Dec 25 call leg 1, and a crossed quote off the order none. Check 5: `10:00:07 ET` for a chain fetched then, unchanged by asking later; the ticket shows the line. Check 6: natural 1.291024, mid 1.138539, opposite 0.986054, limit 1.14, buying power 1114.00; `f4_ticket.json` gained the two fields and nothing else. Staging: with quotes last moved at 10:00 and the chain fetched at 20:00, or on a Saturday, F4 prices with no problem, carries the note and passes review; 61 seconds after the fetch it is `stale_chain`; a leg quoted 16 minutes before the chain's newest is `quote_stale` and 15 is not; a crossed leg is refused as in the session. `verify --full` passed: 629 Rust tests (8 of them the release step), Vitest 71. Not checked in the running app, and whether Alpaca holds a multi-leg day order sent outside the session for the next one is for the M7-07 probe. |
| 2026-12-01 | M7-04 | Done. **Ticket.** The reducer gained `reviewing` (the limit cannot change, `canEditLimit`) and `unresolved`; a `reviewed` action carries the limit it was asked for and is dropped, leaving `draft`, when that is not the limit on screen. **Unanswered submissions.** `PortError` gained `unanswered`, set by Alpaca's gateway for `GatewayError::Unanswered` only. `submit_order` then keeps the review as unresolved under its client order id and returns `Refused { code: "unanswered" }`; the review is spent, not kept for a retry. `review_order` refuses the same source with `unresolved_order`, naming the id; other strategies review as usual, and the ticket still prices. The new `resolve_order(review_id)` command asks the broker by client order id: found, the order is tracked, acknowledged and reconciled in the journal (a fill it had meanwhile is recorded) and can be cancelled; not found, the journal marks it unsent and review is allowed again; if the broker cannot be asked the hold stays. The hold is session memory: after a restart the pending order is settled by M7-02's reread instead. **At review.** `OrderGateway::check` (default: accepts) is Alpaca's `order_request` mapping, called by `review_order` before the review is kept, so `WrongWay`, `SharesInMultiLeg`, `AdjustedSymbolUnknown` and a sub-cent limit are refused with no id returned. `review_order` now needs an `OrderGateway`, so `NoAccount` implements one that refuses everything. **Plan.** `TicketView.plan` carries the domain's `SequencedPlan` (each order's legs and quantity, and its warning) whenever validation fails with `TooManyLegs` and a split exists; the problem line stays and the whole cannot be reviewed as one order. **UI.** "Reviewing…" while in flight; after an unanswered submit the ticket shows the message and one button, "Ask the broker", with no Submit or Review; found goes to the sent state with its cancel, not found back to a draft with a notice that nothing was sent. The plan is listed under the problem. **Results.** Check 1 (Vitest): a review of 1.14 arriving with 1.20 on screen leaves `draft` with no review id; the limit box is disabled until the review answers. Check 2: after an unanswered submit, review of F4 at either limit is `unresolved_order` naming the id, the spent review cannot be sent again and one submission went; a definite rejection holds nothing. Check 3: resolving finds `order-1`, with a status, the journal's broker id and a cancel that reaches the broker; on a dead line it finds nothing, the journal says unsent and a new review sends one order. Check 4: the gateway's `check` refuses each of the three and sends nothing; through the shell a single call bought at −0.10 is refused at review and the same order at its mid goes. Check 5: an iron condor and a long January call give a plan of two orders, four legs then one, and four legs give none. `verify --full` passed: 643 Rust tests (8 of them the release step), Vitest 78. Not checked in the running app or against the real API. Still not possible from the ticket: sending a plan's orders one by one. |
| 2026-12-01 | M7-05 | Done. `OrderDraft::cover_groups` exposes the grouping validation already made (each short with the longs that cover it, every other leg alone); the sequenced plan uses the same code. `buying_power::estimate` puts each opening leg with the first expiry in its group, worst-cases each expiry's legs at one price as before, and sums the expiries: `net debit + Σ max(0, −min V_e)`. So a later long stays with the short it covers, and shares, having no expiry, go with the first set. An order validation refuses returns the new `BuyingPowerError::Refused`; a loss without limit is still said as `Unbounded`, which is checked first, so M4-02's uncovered-call case reads as it did. On the ticket a refused order has no buying power and `MaxLossView::NotShown`; before, a refused single-expiry order still showed an exact max loss. **Results.** Check 1: −Dec 105 call, +Dec 110 call, −Jan 95 put, +Jan 90 put at a 1.50 credit is $850.00. Check 2: `m4_02_buying_power.rs` passes unedited, and $146, $200, $400, $350, $800, $90 and $1,114 are restated in one test. Check 3: the four strikes in December are $350.00. Check 4: 256 validated orders from the deterministic runner (one to four legs, two expiries, six strikes, limits from −3 to 3); for each, the estimate is at least the loss at every pair of prices on a grid from 0 to 200 in steps of 5, each cover group settling at its first expiry with its legs at intrinsic. The test also requires at least 32 to span both expiries and at least 128 to attain the bound. Check 5: on F3 a December call spread with a January put spread shows $1,000 plus its net as buying power and as a loss bound; the same in one expiry shows $500 plus its net as an exact max loss; an uncovered short beside a long, and five legs, show neither figure. `verify --full` passed: 652 Rust tests (8 of them the release step), Vitest 78. **What the bound assumes.** A long that outlives the short it covers is taken at intrinsic when the short expires. Held past that, it can still fall to nothing, which is the statistics' concern and not this figure's; and Alpaca's own requirement is not known to match (the M7-07 probe compares). |
| 2026-12-01 | M7-06 | Done. **Shares.** Shares an assignment or exercise delivers now close shares of the opposite sign, in the option's own strategy first and then in any other (book order), and each closing is a `Realised` with the new `Cause::SharesClosed`: the strategy the shares were in, the shares closed signed as held, and what they cost against the strike. Only what is left joins the option's strategy. Before, the two were added, and a holding that netted to zero was dropped with its cost, so a covered call assigned lost its $500 and F4 assigned then exercised showed +100 shares costing $4,000. **Expiry** removes the contracts the activity states, oldest holding first, and is unmatched when it states more than are held; before, it removed every contract of that symbol, so an expiry applied before a same-day assignment left the assignment unmatched. **Also fixed:** `remove` multiplied the cost by the fraction removed, which for a third is not exact in decimal; it now multiplies before dividing. **Results.** Check 1: 100 shares costing $5,000 and a short 55 call assigned leave nothing and realise +$500.00 on the shares, beside the call's $120 credit; the same with the shares ungrouped, and with other shares elsewhere left alone. Check 2: F4 assigned is −200 at 25.00; the three Jan 30 calls exercised leave +100 shares costing $3,000.00 and realise −$1,000.00 on the 200 covered; applied in one call in the other order, the same book. Check 3: two short calls, one assigned and one expired the same day, give −100 shares, one contract expired and nothing unmatched with either id first. Check 4: `m4_06_reconciliation.rs` passes unedited. `verify --full` passed: 662 Rust tests (8 of them the release step), Vitest 78. **Not connected.** `Book` is still a library: nothing in the shell polls activities or shows the result, and Alpaca's activity payloads for these events have not been recorded (M7-07). |
| 2026-12-01 | M7-07 | Probe written; **not run, so not ticked**. `cargo run -p vega-alpaca --example paper_fill` is a dry run: it reads UVXY's chain, picks the first expiry a week or more out and its first three consecutive calls at or above the price that are quoted on both sides, and prints the four orders. With `--submit`, in the paper account and only between 09:35 and 15:45 New York on a weekday, it (1) buys one of the lowest call at its ask and a nickel; (2) buys the one-wide spread on it at its natural debit and a nickel; (3) sells the third call at three times its ask, covered only by the call from step 1, looks twice and cancels it, which answers whether a long already held counts as cover; (4) reads `/v2/positions` and `/v2/account/activities/FILL`; (5) sells everything in one 2:1 order (two of the long, one of the short), where an order's units and a leg's differ; (6) reads positions and fills again and `/v2/options/contracts` for `BRK.B`. Whatever fills, the closing order is still sent; an order not filled in 20 seconds is cancelled; it will not pay more than $5.00 a share, and exits non-zero saying so if a position or order may be left. It saves `paper_fill_calls.json`, `paper_fill_events.json` (every trading-stream message) and `paper_fill_summary.json` under `fixtures/alpaca/recorded/`, identifiers replaced by numbered stand-ins that stay the same across the files, and refuses to write anything holding a key. The logic is `vega_alpaca::fill_probe`, checked against a broker in memory (13 tests): the pick, the four bodies, the order of calls, a refused cover test, a single leg or spread that does not fill, a close that does not, and the redaction. `verify --full` passed: 675 Rust tests (8 of them the release step), Vitest 78. One earlier run of the gate died in `rustc` with an LLVM out-of-memory error compiling `vega-desktop`; the rerun was clean. **Cost of a run:** the bid-ask spreads on three contracts round trip, a few dollars of paper money. **After the run:** the three files answer checks 1 to 3; the mappings (`trade_stream::order_update`, `mapping::positions`, the journal's lot arithmetic for multi-leg fills) are then confirmed or corrected against them, and the unit is ticked. |
| 2026-12-02 | M7-07 | Done: the account owner ran the probe on 2026-12-02 at 13:56 New York. It bought one UVXY Dec 11 18.5 call at 1.07, bought the 18.5/19 call spread at a 0.27 debit, rested and cancelled a short 19.5 call, and sold all three in one 2:1 order at a 0.88 credit; nothing was left open. **Check 1, corrected.** A single-leg fill is as mapped: `execution_id`, `qty` in contracts, `price`, `timestamp`, and `position_qty`. A multi-leg fill is **one** update for the order Vega sent, never one per leg; its `qty` is units of the order (1 for the 2:1 close, whose legs filled 2 and 1) and its `price` the net per unit, negative for a credit. It has **no `execution_id` of its own**: `data.legs[]` carries one entry per leg with `execution_id`, `order_id` (the leg's own order), `symbol`, `qty` in contracts, `price` and `timestamp`, and `position_qtys` maps each symbol to the position after. `trade_stream::order_update` required the top-level id, so it skipped every multi-leg fill as malformed: **no fill of a spread would have reached the tracker or the journal.** It now takes the legs' ids, joined with `+`, as the execution's id. With that, all twelve recorded updates map, the three orders end `Filled` with 1 unit each and the cover test `Canceled`, and the journal's lots (ratio × units) are the contracts that traded. **Check 2, confirmed.** The recorded `/v2/positions` (long 2 at 1.07, short 1 at 0.8, written `qty: "-1"` with `side: "short"`) maps as M7-01 reads it. `FILL` activities are per leg: each names the leg's own order id, never the multi-leg order's, with `side` `buy`, `sell` or `sell_short`, `qty` in contracts and the leg's price. Nothing maps them yet. **Check 3.** Alpaca took the short 19.5 call (`sell_to_open`, HTTP 200, status `new`) with the account long two 18.5 calls and short one 19: a long already held counts as cover, as M4-08 and M7-01 assume. `BRK.B`'s options trade under root `BRKB`: `underlying_symbol` keeps the dot and `root_symbol` and the OCC symbol drop it. **Also confirmed:** `GET /v2/orders:by_client_order_id`'s order shape through `order_report` on the recorded replies (`pending_new` reads as working; the close's `filled_avg_price` is `-0.88`). **Probe fixed after the run.** It had saved order ids in the paths of its `GET` and `DELETE` calls. `Pseudonyms` now replaces a UUID in a `path`, and the four ids in `paper_fill_calls.json` were replaced by hand with the stand-ins their replies carry before the file was committed. **Left for later units.** (1) The per-leg prices a multi-leg fill carries are not kept: `Execution` has only the net price, so the journal still cannot give M4-07's ledger a price per leg. (2) A dotted underlying's chain will not join, since legs are matched by comparing the OCC root with the underlying; this belongs with M9-01's symbol entry. (3) A partial fill of a multi-leg order was not seen, so whether its `qty` is that fill's or the running total is unknown. (4) Whether a day order sent outside the session is held for the next one (M7-03), and whether Alpaca's buying-power hold matches M7-05's estimate, were not part of this run. `verify --full` passed: 687 Rust tests (8 of them the release step), Vitest 78. M7 is complete. |
| 2026-12-02 | M8-01 | Done. `vega_desktop::rates`: `rates.json` in the app's config folder is `{ "as_of": "YYYY-MM-DD", "rates": [{ "days", "rate" }] }`, continuously compounded fractions by tenor in calendar days; `RateTable::load(dir)` reads it into M2-01's `RateCurve`, and falls back to the built-in table, with the reason, when the file is missing, is not JSON, has no date, has no rates, repeats a tenor, or holds a rate outside −5% to 25% (4 typed for 4%). The built-in table is the committed `apps/desktop/src-tauri/rates.default.json`: **4.00% at 30, 90, 180, 365 and 730 days, dated 2026-12-02, a placeholder and not a market reading**, so that nothing moved with this unit. The app reads the table once at startup; the shell holds it (`attach_rates`, `rates()`). `LIVE_RATES` is gone: the live market model is built on the table's curve, an analysis's rate is the table's at its first expiry's tenor, and the chain's baseline and the archive take the 30-day rate with no carry until M8-02 gives each expiry its own. `AssumptionsView.rates` (live analyses only) carries the table's date, the rate at each of the strategy's expiries with its days, `flags` (`assumed` on the built-in table, `stale_rates` when the table is more than 90 days old by New York's date) and `why_assumed`. The assumptions line in every stat's tooltip gained `rate Dec18 4.00%, Jan15 4.00% (table of 2026-12-02, assumed)`. **Results.** Check 1: the default parses and gives `rate(30)` and `rate(365)` as the file states, to 1e-15. Check 2: a missing file and six kinds of invalid file each give the built-in curve with a reason naming the fault; an analysis on it is flagged `assumed`, and on a table of your own is not. Check 3: with a sloped table, F4 on F3 shows 4.31% at 21 days and the interpolated rate at 49, the table's date, and the model's curve is the table's; Vitest finds the line in the tooltip. Check 4: a table of 1 August is not stale on 30 October and is on 31 October; a stale table is flagged and still used. Every payload fixture changed only by the new field (the generated F4 figures and `f4_held_hedge.json` are byte-identical). M1-12's whole-view comparison now allows for the field. `verify --full` passed: 698 Rust tests (8 of them the release step), Vitest 81. **To use real rates:** copy `rates.default.json` to `rates.json` in the config folder, enter the day's Treasury yields and the date, and restart; there is no screen for it and the app does not fetch them (the FRED key in `.env` is unused). |
| 2026-12-02 | — | Added "Rates from FRED" to "Deferred, to draft later", at the account owner's request: a unit to pull up-to-date rates with the FRED key. |
| 2026-12-02 | M8-02 | Done. `vega_analytics::baseline::baseline_on(chain, model, stale_after)` reads each expiry's ATM vol from the market model's surface at log-moneyness 0 of the forward the chain implies; an expiry the surface does not hold (`SurfaceQuality::Missing`) takes M1-09's `atm_iv` on the model's rate and that expiry's implied carry. Each `ExpiryBaseline` now says how its vol was reached (`AtmSource::{Quotes, Surface, QuotesOnImpliedCarry}`) and a `Baseline` carries `iv_method` (1 = M1-09's quotes on an assumed forward, 2 = the model). `Shell::live_baseline` is the one place live figures come from: the drawer's per-expiry IV and IV30, the archive job, and the vol an analysis is run at (so the L0 distribution and the grid); a chain too thin for a model falls back to method 1 and says so through `iv_method`. Schema version 4 adds `snapshots.iv_method` (default 1 for rows already there); `Archive::archive` writes the figures' method, `read` returns it, and `atm_iv_series(underlying, iv_method)` holds only days archived by that method, so `iv_standing` ranks today's figure against rows of its own method and its `lookback_days` is the count of those. `ExpiryView.atm_from_quotes` marks a fallback expiry, shown as `IV 100.5% (quotes)` in the drawer. `attach_rates` now drops models built before the table was known. **Results.** Check 1: on M2-04's American chain (σ 1.00, q 0.30) both expiries read within 0.01 of 1.00 at spots 23.05, 23.41, 23.60 and 23.95; the first method on the same American prices reads December as 1.067, 1.006, 0.975 and 1.083. Check 2: IV30 is within 0.01 of 1.00 at each spot. Check 3: with January cut to two strikes it is `Missing`, takes `atm_iv` on its own carry exactly, and is `QuotesOnImpliedCarry`. Check 4: the shell's figures archive with `iv_method = 2` and old-method figures with 1; with 30 old-method days and 2 new, the standing's lookback is 2 and it ranks between those two; with only old-method days there is no standing. Check 5: `f1_analysis.bin`, `f2_analysis.bin`, `f4_analysis.bin`, `f4_l2_analysis.bin`, `f4_hedge.json` and `f4_ticket.json` are byte-identical; the live payloads moved (F3 served as live: Dec ATM 1.033 to 1.005, Jan 0.967 to 0.954, IV30 0.999 to 0.978, since F3's prices are European and the model reads them as American). Earlier tests updated for the change: M1-12 check 2 (the vol is the model's), M3-11's shell check (its history is archived as method 2), M1-08's series calls, the drawer's Vitest strings, and M7-02's version 2 file gained a stand-in `snapshots` table. `verify --full` passed: 709 Rust tests (8 of them the release step), Vitest 82. **Consequences to know.** (1) IV rank and percentile start again: nothing archived before this unit is of method 2, so the drawer shows no standing until new days accumulate, and then with a short lookback. (2) Every chain load now builds the market model, where before only an analysis did; on F3 that is within M2-12's budget, but it has not been timed on a full live chain, and M7-03 reloads the chain when a ticket opens and at review. M8-05 is where refresh is reworked. |
| 2026-12-02 | M8-03 | Done, as drafted (to the minute; the Conventions line and the decisions table say so). **Domain.** `Expiry::minutes_from(at)` is whole minutes from an instant to 16:00 on the expiry date on New York's wall clock, `years_from(at)` that over 525,600, `has_passed(at)` whether it is zero or less, and `days_to_close(at)` the distance from an instant to its own date's close in days (0.25 at 10:00): time to any expiry is the calendar days plus that. `days_from` and `year_fraction` remain, for dates. **Engine.** One number per chain carries the time of day: `ImpliedVols::offset_days` (default 0; `MarketModel` sets it from the chain's as-of, and `dynamics::Observed` wraps any other vols with one). Forwards, the vol quotes behind the surface, the ATM vols and the analysis's horizon to the first expiry are measured with `years_from`. A `MultiExpiryProfile` gained `now()`: the profile at the instant of observation, where an option expiring today is alive until its close; `at(date)` stays the close of that date, so the at-expiry curve on expiry day is still the payoff. The analysis's evaluated curve uses `now()` when evaluated today, as do the hedge strip's Greeks. Per-expiry `days` shown beside figures stay whole (0 on expiry day). **Shell.** A live analysis whose first expiry has passed, by the chain's time or the clock's, is refused with `Refused { code: "front_expired" }`. Tickets no longer go through the analysis's resolver: `commands::live_position` checks the legs against the chain and nothing else, so an order prices whatever the state of the vols. **Results.** Check 1: 10:00 New York on 18 December to that day's expiry is 360 minutes, 6/8,760 of a year to 1e-15. Check 2: from 16:00 New York n days before 15 January 2027 it is `n / 365.0` bitwise for n from 1 to 400, a run that holds both UTC offsets; across each clock change three wall-clock days are 4,320 minutes though 73 and 71 hours elapse. Check 3: no file under `fixtures/` changed and the goldens match, the live fixture chain included (stamped 15:59:51, nine seconds that are no whole minute). Check 4: on a chain read at 10:00 on expiry day, short two of that day's 23.5 calls against three January 24s analyses with the front bucket at 0 days, positive theta and negative gamma, today's curve more than $1 from the expiry curve at the short strike, and a front vol near the 1.00 the chain was made at; the hedge strip and the ticket work and the order reviews. Check 5: at 16:00 and after, the analysis is refused with `front_expired` naming the date, and at 15:59 is not; a chain itself read at 16:30 refuses on its own time; after the close the January calls analyse alone and a ticket closing them prices. Check 6: with December cut to one call (no ATM vol) the analysis is refused for the vol and F4's ticket prices at 1.291024, 1.138539 and 0.986054 and reviews. `verify --full` passed: 718 Rust tests (8 of them the release step), Vitest 82. **Still in whole days.** The path models (L2 to L4, managed P50) step one calendar day at a time, so on expiry day they see no step to the front expiry; IV30 leaves an expiry with no whole day out of its interpolation; tenor-weighted vega leaves out a bucket with no whole day. A vol dynamic that depends on the days left (term roll, spot-vol beta) treats the at-expiry curve of expiry day as the as-of instant for the surviving legs, a difference of hours in their tenor. |
| 2026-12-02 | M8-04 | Done. **Valuation.** `hedging::hedge` now prices as the analysis does. On a live chain the strip, its triggers, the explorer's scores and each candidate's change curve use the market model's surface, each expiry's carry and `LeisenReimer`; on an offline fixture, the stated vol, rate and carry in closed form, as before. The two paths share one generic `strip`. **Explorer.** `RiskModel` gained `carry_yield`, and its terminal prices drift at the rate less the carry (the first expiry's implied carry on a live chain). `adjustments::rank_by` scores candidates with a caller's valuation (`Valued { now, at_horizon }`); `rank` is that with the closed form, bit for bit as it was. On the tree the horizon value is priced at 129 points spanning the terminal prices and read linearly between them, rather than once for each of 4,000 paths. **Prompts.** The expiry prompts measure a short strike against M0-12's expected move (`front_expected_move`), falling back to spot · σ · √T only when its quotes are missing. **Borrow.** `AccountSource::asset(symbol) -> AssetRecord { shortable, easy_to_borrow }` (default: the broker keeps none), Alpaca's from `GET /v2/assets/{symbol}`; a missing flag or another symbol's record is refused. The app reads it once a session before the first hedge of a live underlying (`trading::refresh_asset`). Short shares are not offered when the record says not shortable or not easy to borrow, or when the request says so; with no record the request decides. `HedgeView.hard_to_borrow` reports it, and the strip shows "Hard to borrow". **Results.** Check 1: on live F4 the strip's delta equals the analysis's net delta within 1e-9 (+6.2554; it read +6.3126 on the flat closed form). Check 2: the fixture's strip is +6.26 and ±5.69 and `f4_hedge.json` differs only by the new field. Check 3: the hand-written `fixtures/alpaca/asset.json` (shortable, not easy to borrow) maps to not borrowable; with that record the held F4 strip has no candidate selling UVXY short and the other six keep their order, where an easy-to-borrow record offers `shares`; the prompt rule fires `AssignmentShortStock` with the flag and not without. Check 4: with q = 0.30 the 4,000 terminals' mean is within 4 standard errors of spot · e^((r − q)T) for three seeds, and each terminal is e^(−qT) times its no-carry value. Check 5: on F3 the prompts' move is 3.99, the lognormal 5.61, and the fallback is the lognormal exactly. The live held strip moved with the valuation (band ±5.68 to ±5.66, CVaR −143.50 to −143.32) with the seven candidates in the same order. `verify --full` passed: 732 Rust tests (8 of them the release step), Vitest 83; one run of the gate died in `rustc` with an LLVM out-of-memory error and the rerun was clean. **Not checked.** No real asset payload has been recorded. The strip on a full live chain has not been timed: it now prices trees where it priced closed forms. The share-hedge check is by underlying only, so shares the account already holds long can still be sold when the stock is hard to borrow only if the candidate generator treats that as a sale of held shares, which this unit did not change. |
| 2026-12-02 | M8-05 | Done. **Reload.** While the strategy on screen is live, `App` calls `loadChain` for its underlying every 30 seconds (`CHAIN_EVERY_MS`), drawer open or closed; the ticket's own reloads go through the same function. The drawer reports each chain it loads (`onLoaded`), so `App` keeps, per underlying, the chain's as-of and when it arrived. **Re-analysis.** The analysis effect also depends on that as-of: a new one asks `analyze` again, and the strip follows the new analysis as before, so a strip asked for on an earlier analysis is dropped when it answers. A reload that brings the same as-of (a closed market) re-runs nothing. The adjustment selected is now held by its label, so a refreshed strip that reorders keeps the selection and one that no longer offers it clears it. **Age.** The symbol bar shows `loaded Ns ago`, counted each second from when the chain arrived on this machine's clock, and `stale · loaded …` past 60 seconds (`CHAIN_STALE_MS`), which takes two failed reloads. It is the age of the load, not of the quotes: outside the session the quotes are older and the as-of beside it says so; measuring from the quotes would read stale all evening. **Fills.** `OpenOrdersView.fills` is the number of executions the order tracker holds (`OrderTracker::executions`, `Trading::fills`); `OpenOrders` passes it up on each 5-second read and `App` reads the account again when it changes, not on the first reading. Checks 1 to 4 and the UI side of 5 are `apps/desktop/ui/tests/refresh.test.tsx` on fake timers; the shell's side of 5 is `m8_05_fill_count.rs`. `verify --full` passed: one Rust test and eight Vitest tests added (733 and 91). **Not checked.** With the drawer open on the same underlying both it and the screen reload, two loads each 30 seconds. Each new as-of rebuilds the market model and the Leisen–Reimer strip; that has not been timed on a full live chain, and in the session every reload is likely a new as-of. Balances follow a fill by up to 5 seconds, and only fills the trade stream or a reread reports. Not run in the app. The quote stream stays deferred. |
| 2026-12-02 | M9-01 | Done. **Symbol bar.** It now has a `Symbol` box and an `Offline` picker. Enter in the box asks `loadChain` for the symbol, trimmed and upper-cased; on success `App` holds it as `liveSymbol` and the bar shows the chain's spot, as-of and load age from the chain itself, not from an analysis, so a symbol with no legs shows them too. The fixtures are an `optgroup` labelled Offline, shown always, and are the way back from a live symbol. **Live with no legs.** `source` is null on a live symbol until it has legs: no analysis is asked for, the chart says `No legs yet. Open Chain and add legs from it.`, and an analysis or strip held from before is not shown even for the render before it is cleared. Before this unit, clearing the live legs fell back to the fixture's preset; now the symbol stays and the chart is empty. **Changing symbol.** A symbol entered, a fixture picked, a template picked while live, or a leg added from another underlying's chain clears the legs, closes the ticket and the explorer, drops the selection and what-if, and returns to today. The drawer opens on the live symbol and starts again when the bar changes it. The 30-second reload of M8-05 now follows `liveSymbol`, so it runs with no legs too. **Refusals.** A failed load shows the shell's message as an alert in the bar, leaves what was typed, and changes nothing else on screen. With an account that has no balances (no keys) the box is disabled and the bar says why. Checks 1 to 4 are `apps/desktop/ui/tests/symbol.test.tsx` (9 tests); the shell's side of 2 and 4 is `m9_01_symbol.rs` (3 tests): `load_chain` says `no API keys are saved for paper` with no account, gives the broker's reason for an unlisted symbol, and the chain held before analyses to the same bytes after. `verify --full` passed. Picking the fixture already loaded while live used to leave nothing analysed; found by the tests and fixed. **Not checked.** What Alpaca actually answers for an unknown symbol has not been recorded: the reason shown is whatever the adapter reports, which may be an empty chain rather than a clear refusal. The template list is still the fixture's presets, and picking one leaves the live symbol (M9-02 replaces it). Not run in the app. |
| 2026-12-02 | M9-02 | Done. **Rules.** `vega_analytics::templates` gains `TemplateKind` (the six, with ids `template_…` and labels), `DefaultExpiries::of` and `TemplateKind::default_on(chain, expiries, sigma_lines)`, which returns an M0-13 `Template` or a `DefaultError` (`OneExpiry`, `NoSigmaLines`, `NoStrike`, `NoExpiry`). Choices the plan left open: with no expiry 21 days out the last listed one is used; of two strikes equally near a target the lower is taken; strikes that must differ are looked for beyond one another (a short call above the long, a wing beyond its short), so tight σ lines still build; a straddle or calendar sits on a strike listed on both sides it needs. **σ lines.** `vega_desktop::templates::sigma_lines` is `Lognormal::sigma_lines` on the forward, as the analysis draws L0: on a fixture from its stated vol, rate and carry; on a live chain from `commands::live_market` (the front expiry's model ATM vol and implied carry and the rate table's rate), which `resolve_live` now shares. **Offline.** `Fixture::preset` resolves the fixture's own strategies first, then a template id to its default on the fixture's chain at `Entry::Mid`, so `AnalysisSource::Fixture` is unchanged. `PresetView` gains `template` and `reason`; `FixtureView.presets` lists the fixture's own first, so the screen still opens on F1. TEST's two mid-entered presets (`strangle`, `bull_call`) are gone, replaced by the templates; M0-15's test now names the template ids. **Live.** `ChainView.templates` carries the six with their legs by OCC symbol, or the reason there are none, on every chain load; there is no new command. **Picker.** Offline it has two groups, the fixture's own and Templates; on a live chain, Templates only. Picking a live template replaces the draft legs with its legs, which are analysed as any live legs (at mid); the picker shows the template until a leg is added by hand or the legs are cleared. A template with no default is listed disabled with its reason in the label. The way from a live chain back to a fixture is now only the symbol bar's Offline picker. Checks: 1 and 2 give exactly the plan's strikes on TEST and F3, and the F3 back ratio equals F4's legs (`m9_02_templates.rs`, 6 tests); the rules are `m9_02_template_defaults.rs` (11 tests); the picker is `templates.test.tsx` (5 tests). `fixtures/ipc/chain.json` regenerated with the templates: on its 20/25/30 strikes the iron condor has no put below the short put and says so. `verify --full` passed, Vitest 105; the first run failed clippy on a needless lifetime in the new test. **Not checked.** Defaults on a real chain: nothing looks at quote quality, so a template can land on a strike with a wide or one-sided quote (M9-03 flags those on the chip). Weekly expiries make a calendar's back month one week later, as the rule says. A live template's legs are those of the chain when picked and do not move with later reloads. Not run in the app. |
| 2026-12-02 | M9-03 | Done. **Rules.** `apps/desktop/ui/src/chain/edit.ts` holds the edits as pure functions of the legs and the chain's listing: `applyEdit`, `canEdit`, `editForKey`, `legsFromView`, `liquidityFlag`. Strike up and down go to the next strike that lists the leg's right; expiry earlier and later go to the next listed expiry at the same strike and are refused when it does not list that strike; quantity up and down change the count by one in the leg's own direction, and down from one removes the leg; a leg edited onto a contract another leg holds nets with it at the earlier place, and netting to nothing removes both. **Chips.** The `Legs` list is now the editable legs. A chip is selected by focus or a click; the selected chip takes the keys (↑ ↓ strike, Shift+↑ ↓ expiry, + − quantity, Delete or Backspace) and an `Edit leg` toolbar beside the chips has the same eight edits as buttons, disabled when the edit would name an unlisted contract. Chips are keyed by place so focus survives a run of edits. `+ Leg` opens the chain drawer. A chip is flagged (`data-flag`, a dashed border, a title) for a one-sided quote, a stale one, or a spread over 20% of the mid. **Listing.** A live chain's is `ChainView.expiries`; a fixture's is the new `FixtureView.expiries` (`ListedExpiryView`). `QuoteCellView` gains `stale`: older than `STALE_AFTER` at the chain's as-of. **Offline.** `AnalysisSource::Fixture` gains optional `legs`: with them the shell analyses those legs on the fixture's chain at `Entry::Mid`, on the fixture's parameters and history; without them the source crosses as before. The picker reads `Edited legs`, and picking a preset restores it. **Changed.** The `Legs` chips show the legs asked for, not the last analysis's, so a leg the shell refuses stays on screen to be fixed (M1-12's test said it vanished). With every leg removed the chart is empty. Checks 1 to 8 are `legs.test.tsx` (30 tests) on the generated `fixtures/ipc/uvxy_fixture.json`; the shell's side is `m9_03_edited_legs.rs` (6 tests): the edited F4 resolves to −2 Dec 26 call and +3 Jan 30 call at mid, and with both legs in January the analysis has no band and a January horizon. `verify --full` passed, Vitest 135. **Not checked.** No shell test builds a chain with an old quote, so `stale: true` is exercised only from the UI side. On a live chain a leg's expiry cannot move to an expiry that lacks its strike, which with weeklies of different strike spacing may be often. An edited offline position is entered at mid, so its P&L starts at zero where the preset's did not. Not run in the app. |
| 2026-12-02 | M10-01 | Done. **Engine.** `GridPosition::on_market` builds each leg's price grid on a `SurfaceMarket` and `pnl_with` reads it through a `LegVols`: one vol as before, or `DynamicVols`, the vol the chosen `VolDynamics` gives that contract at that spot and date, as the multi-expiry profile does. The spot axis spans ±4.5σ of the paths over the days to the first expiry; each leg's vol axis spans the vols its dynamics give across those spots, widened 1.5× either side, with nodes at half the standard spacing (at the standard spacing sticky moneyness was out by $0.016 on F4; at half, by under $0.002). `p50::exits` returns every path's own exit, `managed` is built on it and M3-09's golden is unchanged. `PathWeights` gains `estimate` and `cvar`, and `match_terminal` takes a `dyn` distribution. `DailyGbm` is L0's own paths. **Use case.** `vega_app::statistics::path_statistics(request, chain)` is a pure function like `analyze`, sharing its setup (`Frame`, `implied`, `historical`). 20,000 paths, seed 20261202, one step per calendar day, GBM at the analysis vol on the forward's drift; under L1 or L2 the same paths are weighted to that density, and an effective sample under a tenth gives `low_effective_sample` for the weighted figures. Weighted, under the chosen dynamics: POP, expected value, CVaR 95%, touch per short strike (the bridge-corrected M3-08 estimate, weighted), and P(target) for a dollar target. **P50 is comparable mode and so is neither**: every path counted equally, each leg held at today's vol, half the max profit, no other exit; it does not move with the distribution. **Shell and screen.** `statistics` command (`StatisticsRequest` is the analyze request and an optional target; `StatisticsView`), an async Tauri command. The stats column has a `Paths` group after `Probability`: P50 with the median days, P(target) with a `Profit target` box, expected value ± its standard error, CVaR 95%, touch. The screen asks once an analysis reply is drawn, with what that analysis was asked with, and again when the chain's as-of or the target moves, not when the evaluation date does; an answer for the same strategy on an earlier chain stays, dimmed, while the next is worked out. F2's P50 reads `Set a target`; a thin sample reads `Sample too thin` with `low_effective_sample` and the paths left. **Goldens.** `m10_01.f1` in `anchors.json`: expected value 47.942439, CVaR 95% −350 (F1's worst 5% all end beyond a long strike), touch 0.380577 at 95 and 0.385225 at 105 by reflection, which gives M3-08's 0.091948 at 110. **Checks.** 1, 2, 4, 5, 6 and 8 are `crates/vega-app/tests/m10_01_statistics.rs` (11 tests); 3 is `crates/vega-analytics/tests/m10_01_path_valuation.rs` (5 tests), on a skewed market with a falling term structure, where the five dynamics give five different vols; the command is `m10_01_statistics_command.rs` (6 tests); 4, 6 and 7 on screen are `statistics.test.tsx` (11 tests) on generated `fixtures/ipc/f1_statistics.json`, `f2_statistics.json` and `f2_target_statistics.json`. On the seed: F1 expected value +$50.64 ± 1.17 against +$47.94, POP 0.7499 ± 0.0031 against 0.743703, touch 0.3756 and 0.3862. Check 8: F4 with a target, median 59 ms when run alone. `verify --full` passed, Vitest 146. **Changed.** `cargo xtask unit` refused two-digit milestones (`M10-01`); it takes them now. **Differs from the check as written.** Check 1's CVaR is compared within 4 SE + $0.0001, since its standard error is zero. **Not good enough yet.** On a live chain the grids are priced on the Leisen–Reimer tree: F4's legs on the F3 chain take about 1.9 s in release (`m10_01_release_…`), against the design's 200 ms, and it is asked again at every 30-second reload. An American call with no positive carry is its European value, which would make F4's grids closed-form; not done here since it changes M2-02's tree values. **Not built.** Expected value after costs; IV noise along a path; stops, time exits and exit cost on screen (the engine has them); paths from L2's own dynamics (L2 is GBM paths reweighted). A newer request makes the screen drop an older answer, but the older simulation still runs to its end. **Not checked.** A first expiry on the chain's own date is refused as `expires_today`, untested. Not run in the app. |
| 2026-12-02 | M10-02 | Done. **Port.** `vega_app::ports::History`: `daily_bars(symbol, from, to)`, as traded, and `splits(symbol, from, to)`; a shared `Arc` of a source is a source. `vega_app::history::fetch` asks for the days wanted and every split since 2016-01-01, and `price_history(symbol, bars, splits)` adjusts with M3-04's `DailyBars::adjusted` and runs the HAR filter, giving a `PriceHistory` (dates, closes, returns, filtered) or a reason. **The request's history is now a `Stat`**, not an `Option`: `no_history` (no bars), `history_unusable` (out of order, a close that is not a positive price, too few days, or a filter or model that does not come out), and the shell's own `history_failed` (the fetch or the cache failed; asked again at the next analysis). The comparison row carries the code, and choosing L2 is refused in words that say which. **Alpaca.** `GET /v2/stocks/{symbol}/bars` with `timeframe=1Day`, `adjustment=raw` by name, `sort=asc`, limit 10,000, the range as instants (`…T00:00:00Z` to `…T23:59:59Z`, since a bare end date would leave that day's bar out), all pages, then sorted by date; a bar's day is its timestamp's New York date; `bars: null` is an empty page. `GET /v1/corporate-actions` with `types=reverse_split,forward_split` through M3-04's mapper, kept to the symbol asked. Both on the data host. **Cache.** Schema 5 adds `bars`, `splits` and `bar_fetches` to the archive's file (`crate::bars::BarCache`): bars are kept as traded and adjusted when read, so a split reported later reaches bars already held; `bar_fetches` is the day each underlying was last asked up to. **Shell.** A history source is attached to the shell apart from the account (`attach_history`; in the app a second REST client on the same keys), so no fake broker had to change. A live underlying's history is its closes before the chain's own date, loaded by the first `analyze` of that date and held for the day; `statistics` and later analyses read what is held. With a cache, a later day asks only for the days since. **Scoreboard.** A live analysis with a history long enough to hold a scored origin carries a scoreboard of L0 and L2 on the underlying's adjusted closes, labelled `UVXY's daily closes from <first day>, split-adjusted`; no L1 row, there being no past surfaces. L0 is the lognormal at the vol the analysis is drawn with today, at every past origin, on the rate table's rate with no carry: what the fixtures' boards do, and not what L0 would have said then (M11-06). **Checks.** 1 and the payload half of 2 are `crates/vega-alpaca/tests/m10_02_bars.rs` (7 tests) on hand-written `fixtures/alpaca/bars_page_1.json` and `bars_page_2.json`; 2, and where 3 and 5's reasons come from, are `crates/vega-app/tests/m10_02_history.rs` (4 tests); 3, 4, 5 and 6 on a live shell are `apps/desktop/src-tauri/tests/m10_02_live_history.rs` (8 tests and one release-only), with seeded bars and a fixed source from `vega_testkit::bars`. Check 6 recomputes L0's CRPS on the adjusted closes (±1e-12) and shows the bars as traded give another number. `verify --full` passed, Vitest 146; the generated IPC fixtures are unchanged. In release, the first live analysis on 2,700 bars takes about 43 ms with the filter and L2's scoring, later ones about 21 ms. **Found.** M3-06's HAR filter refuses about one seeded 20%-vol history in seven (25 to 27 of 30 seeds pass at 600 to 2,700 days): the fitted coefficients give some day a variance of zero or less. Such a history reads `history_unusable` here, so on real underlyings L2 will sometimes be missing until M11-04's guarded HAR. A series ending in a stormy month can also fit coefficients that sum above one and forecast 73% vol from a 20% history. The test bars are chosen from seeds the filter accepts that end in an ordinary month, and say so. **Not known until M10-07's probe.** Whether Alpaca's bars and corporate-actions calls take these parameters as written (the end instant, `sort`, the date range's length on corporate actions, the `sip` feed on a free plan for days before today); the payloads are from the documented schema. **Not built.** Dividends are not adjusted for: bars are raw but for splits, so an ex-dividend day shows as a small loss. Today's bar is never used, even after the close. The history view of DESIGN's `option_bars`. Nothing on screen says why L2 is blank beyond the code in the reply (the row shows a dash). Two analyses racing on a day's first load both fetch. **Differs.** vega-alpaca cannot reach vega-analytics (M0-02), so its check 2 applies the split's factor by hand and the real adjustment is exercised in vega-app's test. Not run in the app. |
| 2026-12-02 | M10-03 | Done. **Per-leg fill prices.** `vega_domain::Execution` gains `legs: Vec<LegPrice>` (the instrument as the broker names it, and its own price per share); empty where the broker gives none. Alpaca's trade stream fills them from what the M7-07 probe recorded: a multi-leg fill's `legs` entries each carry `symbol` and `price`, and a single-leg fill's price is its leg's. `OrderReport` gains `leg_prices`, the legs' `filled_avg_price`, for rereads. **Journal.** Schema 6 adds `journal_lots.price` and `journal_parked.leg_prices`; existing single-leg lots take their execution's price, and existing multi-leg lots stay null, since a net price cannot be split. A reread's lots take the price that makes each leg's average the broker's. `Lot` carries `price: Option<Decimal>`. **Positions.** `crate::positions`: commands `positions` and `group_lots`. Each strategy's lots go through M4-07's `Ledger` in fill order; open legs are marked on the live chain last loaded for the underlying (`Quote::mark`, 15 minutes), shares at the chain's spot. Reasons a leg has no mark: the quote's own (`quote_one_sided`, …), `no_chain`, `not_in_chain`. A strategy with a lot whose price is not known shows what it holds and `no_fill_price` in place of cost and P&L; nothing is guessed from the net. Amounts are decimal text. Closed strategies stay listed with what they realised. **Close and roll.** `TicketRequest.position` is `Close { strategy }` or `Roll { strategy, leg, to }`: the draft is M4-08's `tickets::close` or `tickets::roll` on the journal's position, priced on the live chain, after `check_held` against the account's holdings. The review remembers the strategy and `submit_order` journals the order as joining it (`record_pending`'s `into`, there since M4-08 and unused until now), so the fills net in the same strategy. Max loss is not stated on such a ticket. **Entry prices.** `LegRequest.entry` (optional decimal text): when every leg of a live source has one, the legs carry them and the analysis is `Entry::LegPrices`; when none has, `Entry::Mid` as before; some and not others is refused. **Drawer.** `Positions` button in the top bar; `screen/Positions.tsx` lists open positions (cost, unrealised, realised, each leg's entry, mark and unrealised, when the marks were fetched), fills that belong to no strategy with a Group button, and closed positions. Opening it loads the chain of every open position's underlying, and again every 30 seconds and when the fill count moves. Analyse loads the legs into the strategy bar with their entry prices; any edit of the legs drops the prices. Close and each leg's Roll (same strike at other expiries, other strikes of its expiry, from the chain loaded) open a ticket of their own. **Checks.** 1 to 5 on the shell are `apps/desktop/src-tauri/tests/m10_03_positions.rs` (11 tests: also a roll, a close refused when the account does not hold the position, a multi-leg fill without leg prices, a reread, a position across sessions, and the schema 5 file); the recorded fills' leg prices are `crates/vega-alpaca/tests/m10_03_leg_prices.rs` (4 tests); the drawer is `apps/desktop/ui/tests/positions.test.tsx` (11 tests), check 3 on the whole screen. `verify --full` passed, Vitest 157; the generated IPC fixtures are unchanged, `bindings.ts` regenerated. **Differs.** Check 1's zero before the marks move is only near zero: F3's mids are 1.62 and 1.46 to the cent, not exactly. The drawer's figures in the Vitest checks are typed in from the shell test's, not generated. **Not built.** Ungrouping from the drawer (the journal can). Roll targets beyond the loaded chain's standard series. A position holding shares cannot be loaded into the strategy bar. Fills recorded before this unit on multi-leg orders (the M7-07 probe's, in the app's own file) read `no_fill_price`; nothing asks Alpaca for their leg prices again. Review on a position loaded into the strategy bar still opens more of it, as for any live legs: close from the drawer. A journal position against the account's holdings is checked only when a ticket is made (M4-06's reconciliation is not shown). Day P&L and expiry warnings are M10-04. **Not known until M10-07's probe.** Whether a multi-leg partial fill's `legs` carry prices as the full fills recorded do, and whether a `fill` for a closing 2:1 order always lists every leg. Not run in the app. |
| 2026-12-02 | M10-04 | Done. **Port.** `AccountSource::activities(since)`: the option events dated `since` or later, oldest first; a broker that reports none says so (the default). **Alpaca.** `GET /v2/account/activities` with `after` (the day before `since`; what comes back is cut to `since` here, so it does not matter whether Alpaca counts the day named), `direction=asc`, `page_size=100`, and the next page asked for by the id of the last entry of the one before; a page that is not full is the last, and a full page ending where the last did is `PageLoop`. No `activity_types` filter is sent: the filter refuses a code it does not know and the docs spell exercise two ways, so every kind is read and the fills passed over. **Schedule.** `vega_app::reconcile::poll_due(last, now, expiries)`: a read is due when a weekday's 09:30 New York, or 21:15 New York on a day a held contract expires, lies after the last read and no later than now. The journal keeps when the activities were last read, so a time that passed while the app was closed is answered once at the first look after, and a journal never read from starts at today's midnight. The app looks every minute (`activities::poll_if_due`). A read that fails is not counted and is asked again at the next look; with no option held nothing is asked of the broker. Each read asks from the day the oldest option still held was first filled. **Journal.** Schema 7: `journal_activities` (every activity applied, by Alpaca's id), `journal_activity_polls` (one row), and `journal_lots` rebuilt so a lot comes from an execution or from an activity, one or the other. `Lot` gains `activity` and `at_ns`. **Applying.** `activities::apply` builds M4-06's `Book` from the journal's strategies (each holding at the ledger's cost) and the ungrouped lots, reconciles one activity at a time, and writes whatever changed in the book as lots: the option leaving at a price of 0, shares arriving or closing at the strike, each in the strategy the book put it in. M4-07's ledger over those lots then gives the drawer the book's holdings and realised P&L with no second arithmetic. An activity that matches nothing held is not recorded and is tried at every read. **Warnings.** `vega_app::prompts::expiry_day_warnings(now, expiries)`: on a day a leg expires, `ExerciseInstructionsClosed` from 15:00 New York, `OpeningStopped` from 15:15, `LiquidationStarted` from 15:30, each for the rest of that day. The strip carries them in `prompts` as `expiryExerciseClosed`, `expiryOpeningStopped` and `expiryLiquidation`, by the shell's clock and not the chain's time, and the UI says each in words with its time. Domain: `new_york_time(date, hour, minute)` and `is_weekday(date)`. **Checks.** 1: `m10_04_activities_are_read_at_the_open_and_at_2115_…`, a table of nineteen moments from Friday 18 December (the Dec 25 calls' expiry) to the Tuesday after, four reads in all: Friday's open, Friday 21:15, Monday's open, Tuesday's open; and `crates/vega-app/tests/m10_04_schedule.rs` for the function alone, summer and winter. 2: F4 filled at 1.62 and 1.46, then `OPASN` of the two Dec 25 calls → the same position holds the three Jan 30 calls and −200 shares at 25.00 (cost −$5,000), realised +$324; then `OPEXC` of the Jan 30 calls → +100 shares costing $3,000.00, realised −$1,114: −$1,000 on the shares as M7-06 check 2 has it, +$324 and −$438 on the premiums. 3: the same page at the next two reads, and handed to the journal twice more in a new session, leaves the drawer's view and the lot count as they were. 4: `m10_04_on_an_expiry_day_the_strip_raises_its_warnings_at_1500_1515_and_1530`, a table of eight moments on a held position with a leg expiring that day, and none at any of them for one with January legs only. All in `apps/desktop/src-tauri/tests/m10_04_activities.rs` (12 tests), with `crates/vega-alpaca/tests/m10_04_activities.rs` (5) and `apps/desktop/ui/tests/expiry-day.test.tsx` (3). `verify --full` passed, Vitest 160; the generated IPC fixtures are unchanged. **Changed in an older test.** M10-03's version-5 migration test now takes the activity tables away too when it winds a file back. **Read as.** "At the open" is every weekday's open, not only an expiry day's: in paper an event appears the day after, so the day after an expiry is where it is found. The warnings show on any strip whose strategy has a leg expiring today, held or proposed. **Not known until a probe.** Whether `after`, `direction` and `page_size` are taken as written, whether the last entry's id is the page token for a mixed page, and the real payloads of `OPASN`, `OPEXP` and exercise (M7-07 recorded none). **Not built.** Holidays and early closes: a holiday's open reads and finds nothing, and on a 13:00 close the warnings come at their usual times, too late. The strip is redrawn when the analysis is, so a warning appears at the next refresh after its time, not on the minute. Nothing on screen says an activity was applied, or that one matched nothing; the app logs both counts. Shares an activity delivers into a position make it one the drawer cannot load into the strategy bar (M10-03). An adjusted contract's activity stays unmatched (M4-06). Not run in the app. |
| 2026-12-02 | M10-06 | Done, ahead of M10-05, which waits for M11-03. **Shell.** The account is no longer fixed at start: `Shell::account()` hands out an `Arc`, `Shell::connect(account)` puts one in place of any before and forgets the holdings read from the old one, and `replace_history` does the same for the bars connection. `crate::settings`: `settings`, `save_keys`, `choose_environment` and `startup_environment`, on any `SecretStore`, with a `Connector` that turns keys into an account and starts the trade stream. `save_keys` trims the pair, refuses half of one, calls `Credentials::save`, and for the session's own environment connects the account and starts the stream; a pair for the other environment is only kept. In the app a stream running on keys since replaced is stopped first. Commands `settings`, `save_keys`, `choose_environment`. **DTOs.** `SettingsView { environment, paperKeys, liveKeys, connected, nextEnvironment, needsKeys }` says of a key only whether a pair is saved. `SaveKeysRequest` is `Deserialize` only (a compile-fail doctest) and prints as `SaveKeysRequest(Paper, ***)`. **Environment.** Still fixed for a session. Choosing one in the drawer is kept in the keychain as `settings.environment` and read at the next start: live only when it was chosen and a live pair is saved, paper otherwise and whenever the keychain cannot be read. A session on live sends nothing until M4-09's enable. Live has its own data file, `vega-live.sqlite`, so the journal, positions and activity polling of one environment never appear in the other; paper keeps `vega.sqlite`. **UI.** A Settings button at the end of the top bar and a drawer: a form per environment (key ID, secret in a password field, cleared once saved), whether each pair is saved, and the environment for the next start, Live disabled with its reason until live keys are saved. The app opens on the drawer when the shell says no account is connected. The badge names an environment only once the shell has: it reads `…` until the account answers and `Unknown` when the call fails. **Checks.** 1: `m10_06_saving_keys_saves_them_connects_the_account_and_starts_the_trade_stream` on one shell never rebuilt: the pair is in the store through `Credentials::load`, one stream started on those keys, balances and holdings then read; and the UI's half, the account's figures arriving after Save. 2: every settings reply and every error (half a pair, a locked keychain, an account that cannot be connected) serialised, displayed and debug-printed, with the request and `Credentials` as a log line would print them, searched for all four test keys; over the generated bindings the only type with a key field is `SaveKeysRequest`; and no generated IPC reply holds one. 3: choosing live is refused with no live keys, offered with them, kept for the next start, dropped again if the live keys are forgotten; a session started on live has `liveTrading` false until `enable_live_trading` with the exact words. 4: `M10-06 4` in `settings.test.tsx`, and M1-06's failed-account test now expects `Unknown` where it expected `Paper`. 5: `m10_06_release_build_with_no_keys_opens_on_the_settings_drawer`, run in release by `verify --full` with a `.env` beside it that a release build does not read; the debug counterpart connects on the file's keys and does not open on Settings. `apps/desktop/src-tauri/tests/m10_06_settings.rs` (11 tests and one release-only), `apps/desktop/ui/tests/settings.test.tsx` (7). `verify --full` passed, Vitest 167; the generated IPC fixtures are unchanged. **Read as.** "Nothing needs a restart" is about keys. Changing environment does need one: everything that trades assumes the session's environment is fixed, and a restart is what keeps a paper review, holding or journal from being carried onto live. **Not built.** Saving does not test the keys: wrong ones are saved and connected, and the account bar then says the account is unavailable. No button forgets a saved pair. "No log line contains a key" is checked by what the request and `Credentials` print as, not by capturing the app's output. Nothing moves a paper journal to live or back. A debug build connected on `.env` keys shows "None saved" for paper, which is true of the keychain. **Not run.** Not run in the app, and the real keychain was not written to. |
