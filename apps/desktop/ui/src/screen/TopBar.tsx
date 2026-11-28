import type { AccountView, IpcError } from "../bindings";
import { formatMoney } from "../format";

/** What the top bar knows about the account. */
export type AccountState =
  | { status: "loading" }
  | { status: "loaded"; account: AccountView }
  | { status: "failed"; message: string };

const ENVIRONMENT_LABEL = { paper: "Paper", live: "Live" } as const;

/** The message of a failed account call, for the tooltip. */
export function accountFailure(error: unknown): string {
  const e = error as IpcError | undefined;
  return e && "message" in e ? e.message : String(error);
}

/**
 * Net liquidation, day P&L and the environment badge. The badge shows even
 * before the account answers, so the environment is never in doubt.
 */
export function TopBar({ state }: { state: AccountState }) {
  const environment = state.status === "loaded" ? state.account.environment : "paper";
  return (
    <header className="top-bar" aria-label="Account">
      <span className={`badge ${environment}`}>{ENVIRONMENT_LABEL[environment]}</span>
      <Figures state={state} />
    </header>
  );
}

function Figures({ state }: { state: AccountState }) {
  switch (state.status) {
    case "loading":
      return <span className="muted">Account…</span>;
    case "failed":
      return (
        <span className="muted" title={state.message}>
          Account unavailable
        </span>
      );
    case "loaded": {
      const balances = state.account.balances;
      if (!balances) return <span className="muted">No API keys saved</span>;
      const day = balances.dayPnl;
      return (
        <>
          <span className="figure" data-figure="netLiquidation">
            Net liq {formatMoney(balances.netLiquidation, { sign: false })}
          </span>
          <span
            className={`figure ${day > 0 ? "long" : day < 0 ? "short" : ""}`}
            data-figure="dayPnl"
          >
            Day {formatMoney(day)}
          </span>
        </>
      );
    }
  }
}
