# Vega

Desktop options risk-profile and trading platform. Rust engine, Tauri 2 shell, React UI.

## Read first

- `docs/PLAN.md` is the single source of truth for what is built and what is next. Take the first unticked unit on its status board whose `Needs` are ticked. Tick a unit only when every numbered check under it passes.
- `docs/DESIGN.md` explains what is being built and why.

## Commands

- `cargo xtask verify` — the gate: format check, clippy with warnings denied, all tests. Later units add steps to it.
- `cargo xtask verify --full` — the gate plus the golden regeneration check and the release checks: ignored tests named `…_budget_…` (speed budgets) or `…_release_…` (release-only behaviour), run in release mode.
- `cargo xtask unit M0-08` — run only the checks of one plan unit.
- `cargo xtask goldens` — regenerate the files under `fixtures/` from `tools/goldens/generate.py`. Never edit those files by hand; `goldens --check` (part of `verify --full`) fails if they drift.
- `cargo xtask bindings` — regenerate `apps/desktop/ui/src/bindings.ts` and `fixtures/ipc/` from the desktop shell. Never edit them by hand; `bindings --check` (part of `verify`) fails if they drift.
- `cargo xtask icons` — remake every icon file under `apps/desktop/src-tauri/icons/` from `source.png`. Never edit them by hand; the tests fail if they drift.
- `cargo xtask package` — build this platform's installer (NSIS on Windows, `.dmg` on macOS) into `target/release/bundle/`. Not part of the gate.
- UI: `npm run dev`, `npm test` and `npm run typecheck` in `apps/desktop/ui`; `npm run tauri dev` from `apps/desktop/ui` runs the desktop app.

## Rules

- Every check in PLAN.md is a test whose name starts with its unit ID (`m0_08_…`).
- Dependencies point inward: domain ← quant ← analytics ← app ← adapters and shell. `vega-testkit` is a dev-dependency only.
- Tests use no network, no wall clock and no unseeded randomness.
- `.env` holds API keys. Never read it into logs, fixtures, commits or chat. Units labelled "Probe" are run by the account owner.
