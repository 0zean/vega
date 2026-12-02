import { useCallback, useEffect, useState } from "react";
import type { OpenOrdersView, OpenOrderView } from "../bindings";
import { describeError, type TradingIpc } from "../ipc";

const SIDE: Record<string, string> = { buy: "Buy", sell: "Sell" };
const INTENT: Record<string, string> = { open: "to open", close: "to close" };
const STATE: Record<string, string> = {
  pending: "sent, no answer yet",
  working: "working",
  partiallyFilled: "partly filled",
};

/** How often the open orders are asked for. */
const ORDERS_EVERY_MS = 5000;

/** Why an order with no broker id cannot be cancelled yet. */
export const NOT_ANSWERED = "The broker has not answered for this order yet.";

/** An order in one line: its legs, its limit, and how far it has filled. */
function describe(order: OpenOrderView): string {
  const legs = order.legs
    .map((leg) => `${SIDE[leg.side]} ${leg.ratio * order.quantity} ${leg.symbol} ${INTENT[leg.intent]}`)
    .join(", ");
  return `${legs} at ${order.limit}: ${STATE[order.state] ?? order.state}, ${order.filled} of ${order.quantity} filled`;
}

/**
 * The orders that can still change, from this session or an earlier one,
 * each with a cancel; and the journal's problem, if its record of orders
 * and fills is in doubt. Shows nothing while there is neither.
 */
export function OpenOrders({
  trading,
  refresh,
  onFills,
}: {
  trading: TradingIpc;
  /** Told the session's fill count each time the orders are read. */
  onFills?: (fills: number) => void;
  /** Changes when an order may have been sent, so the list is asked for again. */
  refresh?: unknown;
}) {
  const [view, setView] = useState<OpenOrdersView | null>(null);
  const [open, setOpen] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const load = useCallback(() => {
    trading.openOrders().then(
      (orders) => {
        setView(orders);
        setError(null);
        onFills?.(orders.fills);
      },
      (e: unknown) => setError(describeError(e)),
    );
  }, [trading, onFills]);

  // `refresh` is not read: a change in it is the signal to ask again.
  useEffect(() => {
    load();
    const timer = setInterval(load, ORDERS_EVERY_MS);
    return () => clearInterval(timer);
  }, [load, refresh]);

  const cancel = useCallback(
    (brokerId: string) => {
      trading.cancelOrder(brokerId).then(load, (e: unknown) => setError(describeError(e)));
    },
    [trading, load],
  );

  const orders = view?.orders ?? [];
  const problem = error ?? view?.journalProblem ?? null;
  if (orders.length === 0 && !problem) return null;
  return (
    <section className="open-orders" aria-label="Open orders">
      {orders.length > 0 && (
        <button type="button" aria-expanded={open} onClick={() => setOpen((o) => !o)}>
          {orders.length} open {orders.length === 1 ? "order" : "orders"}
        </button>
      )}
      {problem && (
        <span role="alert" className="journal-problem">
          {problem}
        </span>
      )}
      {open && orders.length > 0 && (
        <ul>
          {orders.map((order) => (
            <li key={order.clientOrderId} data-order={order.brokerId ?? order.clientOrderId}>
              <span>{describe(order)}</span>
              <button
                type="button"
                disabled={order.brokerId === null}
                title={order.brokerId === null ? NOT_ANSWERED : undefined}
                onClick={() => order.brokerId && cancel(order.brokerId)}
              >
                Cancel order
              </button>
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}
