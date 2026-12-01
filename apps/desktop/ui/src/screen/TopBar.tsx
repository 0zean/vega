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

/**
 * Net liquidation, day P&L and the environment badge. The badge shows even
 * before the account answers, so the environment is never in doubt. While
 * live trading is enabled the bar says so, for as long as it is; on the
 * live environment with it off, enabling it takes a second, explicit click.
 */
export function TopBar({
  state,
  onEnableLive,
  orders,
}: {
  state: AccountState;
  onEnableLive?: () => void;
  /** The open orders, shown after the account's figures. */
  orders?: ReactNode;
}) {
  const environment = state.status === "loaded" ? state.account.environment : "paper";
  const liveTrading = state.status === "loaded" && state.account.liveTrading;
  return (
    <header className="top-bar" aria-label="Account">
      <span className={`badge ${environment}`}>{ENVIRONMENT_LABEL[environment]}</span>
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
