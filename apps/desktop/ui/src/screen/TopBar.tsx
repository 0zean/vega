import { type ReactNode, useState } from "react";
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

/** The badge when the account call failed: which account the keys reach is
 * then not known, so it is not called Paper. */
export const UNKNOWN_ENVIRONMENT = "Unknown";

/**
 * Net liquidation, day P&L and the environment badge. The badge names the
 * environment only once the shell has said which it is: until it answers
 * the badge waits, and when the account call fails it reads "Unknown". While
 * live trading is enabled the bar says so, for as long as it is; on the
 * live environment with it off, enabling it takes a second, explicit click.
 */
export function TopBar({
  state,
  onEnableLive,
  orders,
  settings,
}: {
  state: AccountState;
  onEnableLive?: () => void;
  /** The open orders, shown after the account's figures. */
  orders?: ReactNode;
  /** The Settings button, at the end of the bar. */
  settings?: ReactNode;
}) {
  const environment = state.status === "loaded" ? state.account.environment : null;
  const liveTrading = state.status === "loaded" && state.account.liveTrading;
  return (
    <header className="top-bar" aria-label="Account">
      {environment ? (
        <span className={`badge ${environment}`}>{ENVIRONMENT_LABEL[environment]}</span>
      ) : (
        <span className="badge unknown" data-badge={state.status}>
          {state.status === "failed" ? UNKNOWN_ENVIRONMENT : "…"}
        </span>
      )}
      {liveTrading && (
        <span className="badge live-trading" role="status">
          Live trading on
        </span>
      )}
      {environment === "live" && !liveTrading && onEnableLive && (
        <EnableLive onEnable={onEnableLive} />
      )}
      <Figures state={state} />
      {orders}
      {settings}
    </header>
  );
}

/** Two clicks: one to ask, one to confirm. */
function EnableLive({ onEnable }: { onEnable: () => void }) {
  const [asking, setAsking] = useState(false);
  return asking ? (
    <>
      <button type="button" className="enable-live confirm" onClick={onEnable}>
        Confirm: enable live trading
      </button>
      <button type="button" onClick={() => setAsking(false)}>
        Keep it off
      </button>
    </>
  ) : (
    <button type="button" className="enable-live" onClick={() => setAsking(true)}>
      Enable live trading…
    </button>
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
