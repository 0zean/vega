# Vega — design

Draft 0.1 · 27 Nov 2026 · Nothing here is built yet. Items marked **Decision** are choices to confirm before code is written; they are collected in section 14.

## 1. Purpose and scope

Vega is a desktop app for one job: take an options position, proposed or live, and show what it can do — clearly enough that structuring, entering, hedging and closing it all happen from one screen.

**In scope**

- Chains, quotes, positions and balances from Alpaca.
- Strategies built from templates (iron condor, straddle, calendar back ratio, …) or leg by leg.
- A risk profile: P&L against underlying price at any date up to the nearest expiry, with breakevens, ±1σ lines, expected move and the price distribution on the same axis.
- Decision statistics: POP, P50, expected value, CVaR, max profit and loss, IV, IV percentile, Greeks, capital used.
- Multi-expiry structures (calendars, diagonals, ratio time spreads) as first-class citizens, with their volatility assumptions visible rather than buried.
- Hedge guidance through the life of a position.
- Order entry and close, position P&L, account balance.
- Historical performance of a strategy.

**Out of scope**: price charts, technical indicators, scanners, news, multiple brokers, unattended automated trading.

## 2. The screen

One window, one primary view. Everything else is a drawer over it.

```
┌──────────────────────────────────────────────────────────────────────────┐
│ UVXY 23.41 +2.7%   IV 104% · IV pct 71        Net liq · BP · Day P&L  ▣ │  symbol + account
├──────────────────────────────────────────────────────────────────────────┤
│ [Template ▾]  −2 Dec18 25C   +3 Jan15 30C   + Leg          [Review order]│  strategy bar
├───────────────────────────────────────────────────┬──────────────────────┤
│                                                   │ Prob. of profit      │
│   Risk profile                                    │ P50 / P(target)      │
│   · P&L at horizon (solid)                        │ Expected value       │
│   · P&L today (dashed)                            │ CVaR 95%             │
│   · back-month IV band                            │ ──────────────       │
│   · breakevens, spot, ±1σ, expected move          │ Max profit / loss    │
│   · price distribution on the same x-axis         │ Breakevens           │
│                                                   │ Debit · buying power │
│   Evaluate at  ●────────────  [date]              │ ──────────────       │
│   Model: [distribution ▾] [vol dynamics ▾]        │ Δ  Γ  Θ  Vega        │
├───────────────────────────────────────────────────┴──────────────────────┤
│ Hedge   net Δ vs no-trade band · next trigger prices · [Suggest]         │  hedge strip
└──────────────────────────────────────────────────────────────────────────┘
  Drawers: Chain · Positions · History · Settings
```

Rules that keep it simple:

- The chart is the product. Stats sit beside it, never over it.
- Every number can explain itself: hovering a statistic shows its definition and the model assumptions behind it.
- Model choice is two dropdowns with sensible defaults, not a settings maze. The default view matches what tastytrade or thinkorswim would show, so numbers are comparable; the better models are one click away and shown side by side.
- A live position and a proposed one use the same screen. Selecting a position loads it into the strategy bar with entry prices filled in.
- Keyboard first: symbol search, template pick, leg nudge (strike/expiry/quantity), date scrub.
- Strikes are draggable along the chart's price axis, with everything recalculating as they move.
- An adjustment or what-if is drawn against a grey ghost of the current position, so before and after are always on the same axes.
- Your own profit target and loss limit are horizontal lines on the chart, and the today line changes colour where it crosses them.
- Legs with wide or stale markets carry a liquidity warning in the strategy bar.
- One colour convention throughout: ink for the horizon curve, blue for now, a second hue for what-if.

### How it compares

From the vendors' own documentation (27 Nov 2026):

- **Surviving-leg IV.** tastytrade, thinkorswim, OptionStrat and OptionNET Explorer all hold implied vol constant when drawing a multi-expiry position. The best on offer is a manual per-expiration offset (one global offset in OptionNET Explorer). None models how back-month vol responds to spot or time. Section 6.4 is Vega's answer.
- **Distribution.** tastytrade draws a bell curve with one and two standard deviations at implied vol; OptionStrat derives chance of profit from the implied move; thinkorswim and OptionNET Explorer do not document their model. None compares models or reports calibration. Section 7.
- **Hedging.** None documents a hedge suggestion. What exists is what-if comparison: OptionNET Explorer's position-against-model rows, OptionStrat's ghost curve, tastytrade's ticket analysed with existing positions, and beta-weighted delta. Section 8.
- **Pricing.** Black-Scholes in tastytrade and OptionNET Explorer; Bjerksund–Stensland in OptionStrat; unstated for thinkorswim.
- **History.** Volatility (getvolatility.com) is primarily a backtester, with two modes worth copying: today's pricing over historical moves, and historical strategy pricing. Section 10 maps to both.

## 3. Stack

**Decided 27 Nov 2026:** Rust engine, Tauri 2 shell, TypeScript + React UI, custom canvas chart.

| Concern | Choice | Why |
|---|---|---|
| Engine | Rust (stable) | Monte Carlo with repricing at interactive speed; no GC pauses; small memory footprint; enums and newtypes make illegal states unrepresentable; crate boundaries enforce dependency direction at compile time |
| Shell | Tauri 2 (2.12 is current stable) | Windows and macOS from one codebase using the OS webview; a fraction of Electron's memory; Rust backend is the natural home for the engine. Streaming goes over Tauri channels and curves return as raw bytes, since Tauri's JSON events are not built for throughput. macOS uses the system WKWebView, so the oldest supported macOS must be tested |
| UI | TypeScript + React + Vite | Easiest route to a polished, custom layout. Holds no financial logic |
| Chart | Hand-written canvas renderer, `d3-scale` for axes only | The risk profile is one bespoke chart with about ten layers; a general charting library fights you on every overlay |
| Types across IPC | Generated from Rust (`specta`/`ts-rs`) | One contract, checked on both sides |
| Local storage | SQLite | IV history, chain snapshots, trade journal, settings |
| Secrets | OS keychain via `keyring` | API keys never touch disk in plaintext, logs, or the repo |
| Research | Python notebooks over PyO3 bindings to the same engine (later) | Research and production share one pricing path, so results cannot drift |

Alternatives considered: all-Python (fastest research loop, weakest desktop packaging and latency), .NET + Avalonia (viable, thinner numerical ecosystem), Rust-native GUI (fast, but slower to reach a polished custom chart).

## 4. Architecture

Ports and adapters. Dependencies point inward; the centre knows nothing about Alpaca, Tauri, SQLite or async runtimes.

```
ui (TypeScript)             renders arrays and stats it is given
   │  typed IPC
vega-desktop                Tauri shell, composition root, SQLite store
   │
vega-app                    use cases + port traits (async orchestration)
   │            ▲
   │            └── vega-alpaca     adapter: REST + websocket → domain types
   ▼
vega-analytics              position level: risk profile, stats, hedge advisor, backtest
   ▼
vega-quant                  primitives: pricers, IV solver, vol surface, densities, Monte Carlo
   ▼
vega-domain                 contracts, legs, strategies, quotes, money. No I/O
```

### Crates

| Crate | Owns | May depend on |
|---|---|---|
| `vega-domain` | Types and invariants | nothing (std, decimal, date) |
| `vega-quant` | Pure numerics | domain |
| `vega-analytics` | `analyze(strategy, snapshot, models) → Analysis` and friends | domain, quant |
| `vega-app` | Use cases (`load_chain`, `analyze_strategy`, `review_order`, `submit_order`, `suggest_hedge`), port traits | domain, analytics |
| `vega-alpaca` | Alpaca DTOs, mapping, rate limiting, reconnects | domain, app (ports) |
| `vega-desktop` | Wiring, IPC commands, store, logging | everything |

A CI check on `cargo metadata` fails the build if an inner crate gains an outward dependency.

### Ports (in `vega-app`)

Small, capability-sized traits rather than one broker interface:

```rust
trait ChainSource  { async fn chain(&self, u: &Symbol, exp: &[Expiry]) -> Result<ChainSnapshot>; }
trait QuoteStream  { fn subscribe(&self, ids: &[ContractId]) -> Subscription<QuoteUpdate>; }
trait History      { async fn underlying_bars(..) -> Result<Bars>; async fn option_bars(..) -> Result<Bars>; }
trait Account      { async fn balances(&self) -> Result<Balances>; async fn positions(&self) -> Result<Vec<PositionLeg>>; }
trait OrderGateway { async fn submit(&self, o: ReviewedOrder) -> Result<OrderId>; async fn cancel(&self, id: OrderId) -> Result<()>;
                     fn updates(&self) -> Subscription<OrderEvent>; }
trait Clock        { fn now(&self) -> Timestamp; }
```

Tests run the whole app layer against in-memory fakes of these. A second data vendor for history is a new adapter, not a refactor.

### Model seams (in `vega-analytics`)

The four places where the maths is expected to change are traits from day one, because each has at least two implementations immediately:

```rust
trait Pricer            { fn value(&self, c: &Terms, m: &Point) -> f64; fn greeks(&self, c: &Terms, m: &Point) -> Greeks; }
trait VolDynamics       { fn vol(&self, c: &Terms, spot: f64, at: Date, surface: &VolSurface) -> f64; }
trait DistributionModel { fn terminal(&self, horizon: Date) -> Density; fn paths(&self, spec: &PathSpec, rng: &mut Rng) -> Paths; }
trait HedgePolicy       { fn decide(&self, risk: &PositionRisk, costs: &Costs) -> HedgeDecision; }
```

Things with one implementation (the store, the template list) stay concrete until a second appears.

### The central function

```rust
fn analyze(strategy: &Strategy, snapshot: &MarketSnapshot, models: &ModelSet, at: Horizon) -> Analysis
```

Pure, deterministic for a given seed, no clock, no network. `MarketSnapshot` is immutable and timestamped. The same function serves the live screen, the backtester (fed historical snapshots) and research notebooks. `Analysis` carries its `ModelAssumptions`, so the UI can always say how a number was produced.

### Data flow and concurrency

- I/O on Tokio; compute on a Rayon pool; the UI thread never computes.
- One task owns `MarketState` (latest chain and quotes). Stream ticks update it; the UI receives coalesced snapshots at about 10 Hz, not every tick.
- Each analysis request carries a generation number. A newer request cancels older ones; stale results are dropped rather than rendered.
- Curves cross IPC as binary `Float64Array` payloads, not JSON.

### Memory and speed

- Chain held as struct-of-arrays per expiry (strikes, bids, asks, IVs as contiguous `Vec<f64>`).
- No allocation in hot loops: scratch buffers are reused per worker.
- Per-leg price grids (spot × time × vol shift) are built once per analysis and interpolated during simulation, so repricing inside Monte Carlo is a table lookup.
- Bounded LRU caches for surfaces and grids; ring buffers for stream data.

| Budget | Target |
|---|---|
| Leg edit or date scrub → curves redrawn | < 16 ms |
| Full statistics (20k paths, daily steps) | < 200 ms, off-thread, progressively refined |
| Full chain load | < 1 s |
| Resident memory, typical | < 150 MB |
| Cold start | < 1.5 s |

Criterion benchmarks in CI guard the first two.

### CARDS mapping

| Force | How the design serves it | Trade-off accepted |
|---|---|---|
| Clarity | One crate per responsibility; use cases named after user intents; each statistic defined in exactly one function, and the UI tooltip text comes from that function's docs | More crates and files than a single binary |
| Alignment | Dependencies point inward. Alpaca, Tauri and SQLite are leaves. Enforced by manifests and CI | Port traits and DTO mapping for what is today a single broker |
| Resilience | Pricer, vol dynamics, distribution and hedge policy are swappable; an Alpaca API change touches one crate; templates are data | Indirection at four seams; discipline needed not to add more before a second implementation exists |
| Domain Integrity | Illegal states cannot be built (section 5); quotes are validated at the adapter boundary; unbounded and unavailable are values, not `∞` or `NaN` | Constructors return `Result`; more types |
| Separation | Pricing knows nothing of positions; analytics nothing of I/O; UI nothing of finance; order workflow is separate from analysis | An IPC boundary and some DTO duplication |

## 5. Domain model

| Type | Invariant it guarantees |
|---|---|
| `Symbol`, `OccSymbol` | Parsed and validated once, at the edge |
| `Price`, `Money` | Decimal at the boundaries (orders, P&L display); `f64` only inside numerics, with explicit conversion points |
| `Quantity` | Signed, non-zero. Side is the sign; there is no separate `side` field to disagree with it |
| `Contract` | Underlying, expiry, strike, right, exercise style, multiplier and `Deliverable`. Adjusted contracts (after a reverse split, common on UVXY) are distinguishable and excluded from chains by default |
| `Leg` | An instrument (option or shares), a `Quantity`, an optional entry price |
| `Strategy` | At least one leg; a single underlying; no duplicate contracts (quantities are netted); ratio stored in lowest terms |
| `Quote` | `bid ≤ ask`, non-negative, timestamped. Anything else becomes `QuoteQuality::{Crossed, OneSided, Stale}` and is handled explicitly |
| `MaxLoss`, `MaxProfit` | `Bounded(Money) \| Unbounded \| ModelDependent { low, high }` |
| `Stat<T>` | `Value(T) \| Unavailable(Reason)` — never a silent `NaN` |
| `OrderDraft → ReviewedOrder → SubmittedOrder` | Typestate: only a `ReviewedOrder` (carrying the risk summary the user confirmed) can be passed to `OrderGateway::submit` |
| `Environment` | `Paper \| Live`, part of the gateway's type; live is opt-in per session |

Templates are pure functions `(chain, params) → Result<Strategy>`. Adding one does not touch the engine.

## 6. Risk engine

### 6.1 Normalising the market

Before anything is priced, each expiry gets:

- **An implied forward and borrow rate**, from near-the-money put-call pairs, solved jointly with the American pricer (parity is only an inequality for American options). This absorbs dividends and borrow cost. Apparent parity violations on single names are mostly borrow fees, so zero borrow is never assumed. It matters most exactly where you want it: UVXY is often hard to borrow, so its forward sits below spot and a spot-based model misprices every leg.
- **Our own implied vols**, solved from quotes with the American pricer and weighted by quote quality. Vendor IVs are a cross-check, not the source of truth.
- **An arbitrage-free smile** per expiry: quotes are first repaired inside their bid-ask (linear-programming repair, Cohen–Reisinger–Wang 2020), then fitted with eSSVI slices using the anchored one-dimensional calibration of Corbetta et al. (2019), which is free of butterfly and calendar arbitrage by construction. The fit targets the bid-ask band, not the mid.
- **A quality gate.** Smiles ahead of earnings can be concave or W-shaped, which no SVI-family curve can represent. When the fit fails its tolerance, Vega falls back to interpolated quotes and says so on screen.

### 6.2 Pricing

Equity and ETF options are American, so the pricer has to handle early exercise (puts always; calls whenever carry is negative, which includes hard-to-borrow names). Start with a Leisen–Reimer binomial tree as the reference implementation; move IV inversion and grid building to the Andersen–Lake–Offengenden method behind the same `Pricer` trait when profiling asks for it. European Black-76 on the forward is kept for cross-checks.

### 6.3 Building the profile

1. Horizon `H` runs from now to the nearest option expiry. Beyond that the position is a different position; the screen offers "roll forward" to view what remains.
2. Spot grid: about 300 log-spaced points across ±3.5σ, with every strike inserted exactly so kinks stay sharp.
3. Each leg is valued at `H`: intrinsic if it expires at `H`, otherwise model price with remaining time `expiry − H`, the expiry's forward, and a vol supplied by `VolDynamics`.
4. P&L is the quantity- and multiplier-weighted sum against entry (or against current mid for a proposed trade).
5. Outputs: curve at `H`, curve today, optional in-between dates, breakevens (bracketed root-finding on sign changes), extrema, and tail slopes. Net call-plus-share quantity gives the slope as price → ∞, which classifies max profit and loss as bounded or unbounded without guessing from the grid.

### 6.4 Multi-expiry positions: making the vol assumption explicit

At the front expiry of a calendar or back ratio, the long legs are still alive, so their value depends on an implied vol nobody knows yet. Most platforms silently hold today's IV fixed, which is the single biggest reason calendar risk graphs mislead. Vega makes the assumption a visible, switchable model:

| `VolDynamics` | Meaning |
|---|---|
| Sticky strike | Each contract keeps today's IV. The platform default; kept for comparability |
| Sticky moneyness | The smile travels with spot |
| Spot-vol beta | ATM IV moves with spot by an estimated `β(tenor)`: negative for equities, strongly positive for volatility ETPs. Longer tenors move less |
| Term roll | As time passes, a leg's IV rolls along today's term structure to its new, shorter tenor |
| Manual | Per-expiry vol offsets set by hand |

The chart draws the baseline curve under the chosen dynamics plus a shaded band for the surviving legs' IV at plus and minus a historically typical move over the horizon. Max loss for such positions is reported as a range (`ModelDependent`), not a falsely precise number.

Greeks for these positions are bucketed by expiry. Net vega across expiries is shown alongside a tenor-weighted vega, since front and back vols do not move one-for-one.

### 6.5 Statistics

Computed under the selected `DistributionModel` (section 7) at horizon `H` unless stated.

| Statistic | Definition |
|---|---|
| Probability of profit | P(P&L at `H` > 0) |
| P50 | P(P&L reaches 50% of max profit at any daily close before `H`). Needs path simulation with repricing. For unbounded-profit structures it generalises to P(target) with a target you set |
| Probability of touch | Per short strike, P(spot trades through it before `H`) |
| Expected value | Mean P&L at `H`, shown before and after estimated costs |
| CVaR 95% | Mean P&L in the worst 5% of outcomes |
| Max profit / max loss | Exact for single-expiry payoffs; a range for multi-expiry |
| Breakevens | At `H` and today |
| ±1σ lines | The 15.9th and 84.1st percentiles of the selected distribution, so they are asymmetric when the distribution is |
| Expected move | Market-implied, using tastytrade's published formula for comparability: 0.6 × ATM straddle + 0.3 × first OTM strangle + 0.1 × second OTM strangle |
| IV, IV rank, IV percentile | 30-day constant-maturity ATM IV. Rank = (IV − 52-week low) / (52-week high − low). Percentile = share of the last 252 trading days with lower IV. Percentile leads on screen because one spike distorts rank for a year; some platforms label rank as percentile, so both are shown and named precisely |
| Greeks | Delta in share equivalents, gamma, theta per day, vega per vol point; per expiry and net |
| Capital | Debit or credit, estimated buying-power effect, return on capital, theta per dollar of buying power |

Probabilities under each available distribution are shown side by side on demand (for example "57% model · 61% lognormal · 52% market-implied"), so model risk is visible instead of hidden behind one number.

## 7. Price distributions

The lognormal-at-ATM-IV curve that most platforms draw is wrong in two separate ways. Its shape ignores skew and fat tails. And it is a risk-neutral distribution: option prices embed a variance risk premium, so implied densities are systematically wider than what is later realised. Probability of profit computed from it is biased, and for some assets badly so.

Vega treats the distribution as a model you choose, behind `DistributionModel`:

| Level | Model | Measure | Needs | Role |
|---|---|---|---|---|
| L0 | Lognormal at ATM IV, centred on the forward | Risk-neutral | Chain | What other platforms show. Kept for comparability |
| L1 | Market-implied: second derivative of the fitted call-price curve (Breeden–Litzenberger on the arbitrage-free smile) | Risk-neutral | Chain | The skew and tails the market is pricing |
| L2 | Historical: HAR realised-vol forecast for scale, filtered historical residuals for shape | Real-world | Underlying bars (2016 on) | The asset's own tails and asymmetry. Strongest at short horizons |
| L3 | Calibrated: L1 moved to the real-world measure, then pooled with L2 | Real-world | Chain, bars, our own archive | Intended default, once it has earned it (below) |
| L4 | Volatility-ETP model: mean-reverting log-price, upward jumps, drift conditioned on term-structure slope | Real-world | Bars, a term-structure proxy | UVXY, VXX and similar |

The L1 → L3 transform starts as simple as possible: rescale the implied variance by the ratio of forecast realised vol to implied vol. Once the archive holds enough history it becomes a two-parameter calibration of the implied CDF, re-estimated recursively.

**What the evidence says.** Raw lognormal, Heston and Breeden–Litzenberger densities are statistically rejected as real-world forecasts. Implied densities transformed to the real-world measure tend to beat historical ones at two to four weeks; historical ones win at one day. Results across studies are mixed, and at least one finds historical densities ahead for indices. Machine-learning density models have not shown robust out-of-sample gains over a carefully fitted HAR. The honest conclusion is that no model deserves trust by default.

**So Vega keeps score.** For each underlying, every model's past forecasts are scored on realised outcomes (log score, CRPS, PIT histogram, on non-overlapping horizons to avoid serial dependence). The screen shows which model has been best calibrated for this ticker and by how much. L3 becomes the default for an underlying only when the scoreboard supports it. One limit to state plainly: implied-based models can only be scored from 2024 onward, because that is where option history begins.

### Paths, P50 and touch

Path-dependent statistics need dynamics, not only a terminal density. Paths are simulated from L2 or L4 (or GBM for L0) and importance-weighted so their terminal distribution matches the selected density (weighted Monte Carlo, Avellaneda et al. 2001). Implied vol along each path follows the `VolDynamics` model plus noise. Daily monitoring is corrected for intraday crossings (Broadie–Glasserman–Kou).

P50 comes in two modes:

- **Comparable**: GBM, constant IV, no exit rules. This matches how tastytrade's figure is generally described; their exact method is not published.
- **Managed**: the selected model, joint spot and IV moves, your exit rules (profit target, stop, time exit), net of the exit spread. Reports P(target before stop or time exit) and median days to target.

### Volatility ETPs

- UVXY is tradable, so its risk-neutral forward is just spot times carry. The well-known decay from rolling futures in contango is a real-world drift that option prices do not contain. An implied density therefore says nothing about decay; the real-world models must carry it. This is where the gap between L0/L1 and L2–L4 is largest.
- Spot and implied vol rise together, and front-month IV moves far more than back-month. For a calendar or back ratio, marking the position with parallel, sticky-strike vol shifts understates how it behaves in a spike. The spot-vol beta dynamics in 6.4, with tenor-dependent response, exist for this.
- History must be adjusted for reverse splits, and adjusted option series filtered out of every fit.
- Term-structure slope needs VIX futures data, which Alpaca does not carry. Options are a tradable proxy (the price ratio of short-term to mid-term VIX futures ETFs) or an external source. Open **Decision**.
- No peer-reviewed option model specific to UVXY was found. L4 is our own construction from the VXX literature and must prove itself on the scoreboard before anyone leans on it.

## 8. Hedging

At retail trading costs, the largest hedging decision is the structure chosen at entry. Ongoing hedging should be infrequent, cost-aware and rule-based. The hedge strip is built around that.

### 8.1 What is measured

- Greeks by expiry and net, with delta in share equivalents.
- A scenario grid of P&L across spot moves and tenor-dependent IV shocks.
- Two deltas side by side: Black-Scholes, and an adjusted delta that accounts for vol moving with spot.

### 8.2 Adjusted delta

`Δ_adj = Δ_BS + Vega × (expected IV change per unit move in spot)`

The coefficient is estimated per underlying by regression on its own history, in the form of Hull and White (2017), and shrunk toward zero when history is short. Simple regressions of this kind match neural-network hedges out of sample (Ruf and Wang 2022). For equities the adjustment lowers call deltas. For volatility ETPs it raises them, so a Black-Scholes delta-neutral UVXY position is not actually neutral.

### 8.3 No-trade band

Hedge only when net adjusted delta leaves a band around zero. The half-width follows the Whalley–Wilmott form:

`H = ( 3 · k · S · Γ² · e^(−r(T−t)) / (2γ) )^(1/3)`

with `k` the proportional cost of trading the hedge, `Γ` portfolio gamma and `γ` risk aversion. Higher costs or lower gamma widen the band. One control ("tight ↔ loose") sets `γ`. The strip shows the band as a delta range and as the two spot prices at which the position would leave it. Learned hedging policies largely rediscover this band structure, which is the reason to use the closed form directly.

### 8.4 Adjustment explorer

When the position is outside the band, or on request, Vega evaluates a bounded set of candidates: trade shares, roll a short strike, add or remove a unit of a long leg, close part of the position. Each is scored on cost at a realistic fill (between mid and the quoted spread, configurable), change in CVaR and variance, resulting Greeks, and drawn as a before-and-after overlay on the chart. Candidates are ranked by risk removed per dollar. It is a small exhaustive search, deterministic and explainable, not a learned policy.

Shares are offered as a hedge only when the borrow status allows a short. For hard-to-borrow names the explorer falls back to option-based candidates.

### 8.5 Policy simulation

The chosen band and candidate rules are replayed over simulated paths, and historical ones where data exists, giving the distribution of hedged against unhedged P&L and the total cost of hedging. Band width is then chosen from evidence rather than taste.

### 8.6 Lifecycle prompts

The strip raises a prompt when: delta leaves the band; the profit target is reached; the front expiry approaches with short legs near the money (gamma, assignment, and for hard-to-borrow names the risk of being assigned short stock); or surviving-leg IV moves outside the band drawn at entry.

### 8.7 Deliberately not in the first version

Deep hedging and reinforcement learning. They need a credible market simulator and cost model, their out-of-sample gains over simple baselines are weak and regime-dependent, and no evidence was found for multi-leg single-name books. They remain a research track through the Python bindings.

## 9. Alpaca: what it gives and what it does not

Checked against Alpaca's documentation on 27 Nov 2026.

| Need | What Alpaca provides | Consequence for the design |
|---|---|---|
| Chain with quotes | `GET /v1beta1/options/snapshots/{underlying}`, 1,000 contracts per page, OPRA feed on Algo Trader Plus, 10,000 data calls per minute | REST snapshot polling is the backbone |
| Greeks and IV | In snapshots, Black-Scholes, missing for 0DTE, zero-bid and non-converged contracts | Compute our own (6.1); vendor values are a cross-check |
| Streaming | Websocket, msgpack only, trades and quotes, at most 1,000 quote subscriptions | Stream the legs on screen plus a window of near-the-money strikes; refresh the rest of the chain by polling |
| Contract terms | `/v2/options/contracts` with `deliverables`; adjusted contracts are close-only | `Deliverable` in the domain; adjusted contracts hidden by default |
| Option history | Bars and trades only, from February 2024. No historical quotes, IV, greeks or open interest | Section 10 |
| Underlying history | Daily and intraday since 2016; corporate-actions endpoint covers splits, reverse splits and dividends | Enough for realised-vol models and bootstraps. UVXY history must be adjusted for reverse splits |
| Rates and borrow | None (a hard-to-borrow flag only) | Forward from put-call parity; risk-free curve from a small config table or a public Treasury source |
| Multi-leg orders | `order_class=mleg`, at most 4 legs, ratios in lowest terms, every short leg covered inside the same order, mixed expiries allowed on equity options | Larger structures are split into sequenced orders with a warning. A 2:3 calendar back ratio passes every documented rule but its acceptance is unconfirmed: prove it in paper first |
| Uncovered shorts | Not supported | Rejected locally before review, with the reason |
| Order preview or margin what-if | None | Buying-power effect is estimated locally, labelled as an estimate, and reconciled against the account after the fill |
| Order events | `trade_updates` websocket for fills. Assignment, exercise and expiry appear only in account activities | Poll activities and reconcile positions at the open and after 9 pm ET on expiry days |
| Trading rate limit | 200 requests per minute, independent of the data plan | Adapter-side limiter; balances and positions cached and refreshed on events |
| Rust SDK | None usable for options (`apca` has no option types; the community crate has no websockets) | `vega-alpaca` is a thin hand-written client (`reqwest`, `tokio-tungstenite`, `rmp-serde`) |
| Paper trading | Options and multi-leg enabled at Level 3; fills ignore quote size; activities appear next day | Paper proves the workflow, not fill quality |

Expiry-day mechanics surfaced as warnings: opening orders on expiring contracts stop at 3:15 pm ET, auto-liquidation of at-risk positions starts about 3:30 pm, do-not-exercise instructions close at 3:00 pm, assignments post around 9 pm.

## 10. Historical performance and IV history

Alpaca cannot supply historical quotes or implied vols, so history is assembled from three sources and labelled on screen by fidelity.

| Source | Reach | Fidelity | Use |
|---|---|---|---|
| Recorded snapshots | From the day Vega is installed | High (real quotes) | A scheduled job archives the chain for watched underlyings. Builds our own IV history and surfaces, and supports quote-based backtests going forward |
| Reconstructed from Alpaca bars | February 2024 onward | Medium (trade-based, noisy) | Daily ATM IV solved from near-the-money closing bars, filtered by volume and time of last trade. Backfills IV rank and percentile; supports approximate backtests with conservative fill assumptions |
| Model replay | 2016 onward | Low (synthetic option prices) | Replays a strategy across the underlying's history with option prices from a vol model driven by realised vol. Answers "how did this structure behave through February 2018 or March 2020" approximately |

A paid options-history vendor would plug into the `History` port as another adapter. Whether to pay for one is an open **Decision** (section 14).

What the history view shows for a rule such as "enter at 45 DTE, exit at 50% of max profit or 21 DTE":

- Outcome distribution, win rate, average P&L, worst drawdown, and results bucketed by IV percentile at entry.
- Predicted against realised: were the POP and P50 shown at entry borne out? This is the calibration check on the models themselves.
- The effect of a hedge policy on the same trades.

Backtests run through the same `analyze` function as the live screen, fed historical snapshots.

A trade journal stores the `Analysis` shown at entry for every live trade, so over time your own realised results can be compared with what the screen predicted.

## 11. Trading

Flow: strategy → review ticket (net bid, mid and ask; limit price nudger; estimated buying-power effect; max loss; the statistics) → explicit confirm → submit → fills from the trade stream → position grouped as a strategy.

- Every order is initiated and confirmed by you. Hedge suggestions pre-fill a ticket; nothing submits itself.
- Paper by default. Live is enabled per session, with separate keys and a permanent on-screen indicator.
- Limit orders by default, with a sanity check of the limit against the current net market.
- Client order IDs make retries idempotent.
- Local validation mirrors Alpaca's rules (leg count, lowest-terms ratio, covered shorts, approval level) so rejections are caught before review, with a readable reason.
- Alpaca reports positions per contract. Vega keeps a local journal mapping fills to strategies, so a calendar stays a calendar. Legs it cannot attribute appear as ungrouped and can be grouped by hand.
- Close and roll tickets are generated from the position.
- P&L: unrealised from mid marks (with quote quality shown), realised from fills; balances and day P&L from the account endpoint.
- API keys are typed into the app's settings and stored in the OS keychain. In development they live in a gitignored `.env`. They are never logged.

## 12. Testing and quality

| Layer | Tests |
|---|---|
| Numerics | Property tests (put-call parity, bounds, monotonicity in strike, convexity); golden values generated from QuantLib; IV round-trips |
| Domain | Every illegal state is rejected by a constructor; property-based strategy generation |
| Analytics | Closed-form cross-checks (lognormal POP against simulation; exact max loss for single-expiry payoffs); convergence; seed determinism |
| Adapter | Contract tests against recorded Alpaca payloads, including missing greeks and adjusted contracts; reconnect and backoff |
| App | Use cases against in-memory fakes; compile-fail tests proving an unreviewed order cannot be submitted |
| UI | Chart renderer snapshot tests on fixed data |
| End to end | Opt-in paper-trading smoke test, never part of default CI |

A diagnostics panel shows data age, smile-fit quality and compute timings, so a suspicious number can be traced to its inputs.

## 13. Roadmap

Vertical slices. Each ends in something you can use.

| Milestone | Delivers | Proves |
|---|---|---|
| M0 Skeleton | Workspace, CI with the dependency check, domain types, Black-76, a recorded chain fixture, the risk-profile chart for single-expiry strategies, offline | The architecture and the chart |
| M1 Live data | Alpaca chain and stream, templates, baseline statistics (L0 POP, breakevens, max profit and loss, expected move, Greeks), balances. The snapshot archive starts recording here, because IV history only accumulates from the day it is switched on. Paper test of the 2:3 calendar order | The data path end to end |
| M2 Multi-expiry | American pricer, implied forwards, own IVs, eSSVI, vol dynamics and the IV band. A UVXY calendar back ratio rendered properly | The differentiator |
| M3 Distributions | L1 and L2, Monte Carlo, P50, touch, EV, CVaR, IV rank and percentile, the scoreboard | Honest probabilities |
| M4 Trading | Review ticket, paper orders, strategy-grouped positions, P&L, close and roll. Live after paper sign-off | The lifecycle through close |
| M5 Hedging | Adjusted delta, band, adjustment explorer, policy simulation, lifecycle prompts | Managing a position over time |
| M6 History and reach | Backtests, journal analytics, L3 and L4, macOS build and signing, Python bindings | |

## 14. Open decisions and risks

**Decisions**

Decision 1 is settled. Decisions 2 to 6 proceed on the working defaults recorded in [PLAN.md](PLAN.md) until changed there.

1. **Stack.** Confirmed 27 Nov 2026: Rust + Tauri 2 + React, as in section 3.
2. **Option history.** Alpaca only (IV history from 2024, synthetic before that), or add a paid historical vendor behind the `History` port.
3. **VIX term structure.** ETF-ratio proxy, or an external futures data source.
4. **Risk-free curve.** A hand-maintained table, or a public Treasury feed.
5. **Default stats panel.** Which of the proposed additions earn a permanent place beside POP, P50, max profit and loss, IV and IV percentile: expected value, CVaR, variance risk premium (IV minus forecast realised vol), term-structure slope, skew, tenor-weighted vega, borrow indicator, package spread as a share of mid, return on capital, median days to target.
6. **Structures over four legs.** Sequenced orders with a warning, or disallowed.

**Risks**

| Risk | Mitigation |
|---|---|
| IV percentile is shallow at first (history from 2024, trade-based) | Label the lookback actually available; archive from M1; vendor adapter if needed |
| L3 and L4 are unproven | Never default until the scoreboard supports them; L0 always shown for comparison |
| The 2:3 calendar back ratio may be rejected as one order | Test in paper at M1; fall back to sequenced orders |
| Streaming cap of 1,000 quotes | Stream what is on screen, poll the rest |
| Local buying-power estimate differs from Alpaca's | Label as estimate; reconcile after fill; tune rules against observed values |
| Alpaca API changes | Confined to `vega-alpaca`; contract tests on recorded payloads |
| Webview differences between Windows and macOS | Canvas rendering only; renderer snapshot tests on both |

## 15. References

Sources marked † were checked at abstract level only; 2025–26 preprints are unrefereed.

**Densities and calibration**
- Breeden, Litzenberger (1978). Prices of state-contingent claims implicit in option prices.
- Shackleton, Taylor, Yu (2010). A multi-horizon comparison of density forecasts for the S&P 500 using index returns and option prices.
- Liu, Shackleton, Taylor, Xu (2007). Closed-form transformations from risk-neutral to real-world distributions.
- Crisóstomo, Couso (2018). Financial density forecasts: a comprehensive comparison of risk-neutral and historical schemes. †
- Jackwerth, Menner (2020). Does the Ross recovery theorem work empirically?
- Corsi (2009). A simple approximate long-memory model of realized volatility.
- Barone-Adesi, Engle, Mancini (2008). A GARCH option pricing model with filtered historical simulation.
- Audrino, Chassot (2026). HARd to beat: the overlooked impact of rolling windows in the era of machine learning. †
- Knüppel (2015). Evaluating the calibration of multi-step-ahead density forecasts using raw moments.
- Duarte, Jones, Wang (2024). Very noisy option prices and inference regarding the volatility risk premium.

**Surfaces and pricing**
- Gatheral, Jacquier (2014). Arbitrage-free SVI volatility surfaces.
- Hendriks, Martini (2019). The extended SSVI volatility surface.
- Corbetta, Cohort, Laachir, Martini (2019). Robust calibration and arbitrage-free interpolation of SSVI slices.
- Cohen, Reisinger, Wang (2020). Detecting and repairing arbitrage in traded option prices.
- Andersen, Lake, Offengenden (2016). High-performance American option pricing.
- Muravyev, Pearson, Pollet (2022). Is there a risk premium in the stock lending market? Evidence from equity options.
- Glasserman, Pirjol (2023). W-shaped implied volatility curves and the Gaussian mixture model. †

**Volatility ETPs**
- Eraker, Wu (2017). Explaining the negative returns to VIX futures and ETNs.
- Bao, Li, Gong (2012). Pricing VXX option with default risk and positive volatility skew.
- Gehricke, Zhang (2018, 2020). Modeling VXX; the implied volatility smirk in the VXX options market. †
- Avellaneda, Zhang (2010). Path-dependence of leveraged ETF returns.
- Leung, Sircar (2015). Implied volatility of leveraged ETF options.

**Hedging**
- Whalley, Wilmott (1997). An asymptotic analysis of an optimal hedging model for option pricing with transaction costs.
- Zakamouline (2006). European option pricing and hedging with both fixed and proportional transaction costs.
- Hull, White (2017). Optimal delta hedging for options.
- Ruf, Wang (2022). Hedging with linear regressions and neural networks.
- Buehler, Gonon, Teichmann, Wood (2019). Deep hedging.
- Imaki, Imajo, Ito, Minami, Nakagawa (2021). No-transaction band network.
- Muravyev, Pearson (2020). Options trading costs are lower than you think.

**Simulation and statistics**
- Avellaneda et al. (2001). Weighted Monte Carlo: a new technique for calibrating asset-pricing models.
- Broadie, Glasserman, Kou (1997). A continuity correction for discrete barrier options.
- Goyal, Saretto (2009). Cross-section of option returns and volatility.
- Fissler, Ziegel (2016). Higher order elicitability and Osband's principle.
- Busseti, Ryu, Boyd (2016). Risk-constrained Kelly gambling.

**Alpaca** — docs.alpaca.markets: option chain and snapshots, historical option data, real-time option data, options trading and Level 3 multi-leg, account activities, market-data plans (all read 27 Nov 2026).
