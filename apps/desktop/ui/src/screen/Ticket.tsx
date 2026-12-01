import { useCallback, useEffect, useReducer, useRef, useState } from "react";
import type { AnalysisSource, MaxLossView, TradeRequest } from "../bindings";
import { formatMoney } from "../format";
import { describeError, type TradingIpc } from "../ipc";
import { canSubmit, INITIAL, reduce } from "../ticket/state";

const SIDE: Record<string, string> = { buy: "Buy", sell: "Sell" };
const INTENT: Record<string, string> = { open: "to open", close: "to close" };

/** What a loss bound is, for a strategy spanning several expiries. */
const LOSS_BOUND =
  "The most it could lose by the first expiry if the later legs were worth only their intrinsic value: what buying power is held against. The statistics show the loss on the model.";

/** The max loss as the shell states it: exact, a bound, unlimited, or not shown. */
function MaxLoss({ view }: { view: MaxLossView }) {
  switch (view.kind) {
    case "exact":
      return (
        <div>
          <dt>Max loss</dt>
          <dd>{dollars(view.amount)}</dd>
        </div>
      );
    case "bound":
      return (
        <div title={LOSS_BOUND}>
          <dt>Loss bound</dt>
          <dd>{dollars(view.amount)}</dd>
        </div>
      );
    case "unbounded":
      return (
        <div>
          <dt>Max loss</dt>
          <dd>Unlimited</dd>
        </div>
      );
    case "notShown":
      return null;
  }
}

/** Decimal text from the shell as dollars, `$1,114.00`. */
function dollars(text: string): string {
  return formatMoney(Number(text), { sign: false });
}

/** How often a sent order's state is asked for. */
const STATUS_EVERY_MS = 2000;

/** States after which an order can change no more. */
const FINAL = new Set(["filled", "canceled", "expired", "rejected", "replaced"]);

/**
 * The review ticket: the order, its market three ways, the limit and what
 * review will check, then Review, and only after review, Submit.
 */
export function Ticket({
  trading,
  source,
  trades,
  onClose,
}: {
  trading: TradingIpc;
  source: AnalysisSource;
  /** A trade against the position held, such as an adjustment, instead of opening it. */
  trades?: TradeRequest[];
  onClose: () => void;
}) {
  const [state, dispatch] = useReducer(reduce, INITIAL);
  const [error, setError] = useState<string | null>(null);
  // Why the journal's record of this order may be incomplete, as the
  // shell last said with the order or its status.
  const [journalProblem, setJournalProblem] = useState<string | null>(null);
  const latest = useRef(0);

  // Price the ticket for the limit as typed; only the latest answer counts.
  const { limit, step } = state;
  useEffect(() => {
    if (step !== "pricing" && step !== "draft") return;
    const id = ++latest.current;
    trading.ticket({ source, limit: limit === "" ? null : limit, trades: trades ?? null }).then(
      (ticket) => {
        if (id !== latest.current) return;
        dispatch({ kind: "priced", ticket });
        setError(null);
      },
      (e: unknown) => {
        if (id === latest.current) setError(describeError(e));
      },
    );
  }, [trading, source, trades, limit, step]);

  const review = useCallback(() => {
    if (state.step !== "draft") return;
    trading.reviewOrder({ source, limit: state.limit, trades: trades ?? null }).then(
      (reviewed) => {
        dispatch({ kind: "reviewed", ticket: reviewed.ticket, reviewId: reviewed.reviewId });
        setError(null);
      },
      (e: unknown) => setError(describeError(e)),
    );
  }, [trading, source, trades, state]);

  const submit = useCallback(() => {
    if (!canSubmit(state)) return;
    dispatch({ kind: "submit" });
    trading.submitOrder(state.reviewId).then(
      (sent) => {
        dispatch({ kind: "submitted", brokerId: sent.brokerId });
        setJournalProblem(sent.journalProblem);
        setError(null);
      },
      (e: unknown) => {
        dispatch({ kind: "submitFailed" });
        setError(describeError(e));
      },
    );
  }, [trading, state]);

  // A sent order's state, from the trade stream, until it is final.
  const brokerId = state.step === "submitted" ? state.brokerId : null;
  const final =
    state.step === "submitted" && state.status !== null && FINAL.has(state.status.state);
  useEffect(() => {
    if (!brokerId || final) return;
    const ask = () => {
      trading.orderStatus(brokerId).then(
        (status) => {
          dispatch({ kind: "status", status });
          setJournalProblem(status.journalProblem);
        },
        () => {},
      );
    };
    ask();
    const timer = setInterval(ask, STATUS_EVERY_MS);
    return () => clearInterval(timer);
  }, [trading, brokerId, final]);

  const cancel = useCallback(() => {
    if (brokerId) trading.cancelOrder(brokerId).catch((e: unknown) => setError(describeError(e)));
  }, [trading, brokerId]);

  const ticket = state.step === "pricing" ? null : state.ticket;
  const live = ticket?.environment === "live";
  return (
    <aside className={`ticket${live ? " live" : ""}`} aria-label="Order ticket">
      <header>
        <h2>
          {live ? "Live" : "Paper"} {trades ? "adjustment" : "order"}
        </h2>
        <button type="button" onClick={onClose} aria-label="Close ticket">
          ×
        </button>
      </header>
      {error && (
        <p role="alert" className="error">
          {error}
        </p>
      )}
      {journalProblem && (
        <p role="alert" className="warning" data-warning="journal">
          {journalProblem}
        </p>
      )}
      {ticket && (
        <>
          <ul className="ticket-legs" aria-label="Legs">
            {ticket.legs.map((leg) => (
              <li key={leg.symbol}>
                {SIDE[leg.side]} {leg.ratio * ticket.quantity} {leg.symbol} {INTENT[leg.intent]}
              </li>
            ))}
          </ul>
          <dl className="ticket-prices">
            <div data-price="natural">
              <dt>Natural</dt>
              <dd>{ticket.natural}</dd>
            </div>
            <div data-price="mid">
              <dt>Mid</dt>
              <dd>{ticket.mid}</dd>
            </div>
            <div data-price="opposite">
              <dt>Opposite</dt>
              <dd>{ticket.opposite}</dd>
            </div>
          </dl>
          <label className="ticket-limit">
            Limit, net per unit (+ debit)
            <input
              value={state.limit}
              disabled={state.step === "submitting" || state.step === "submitted"}
              onChange={(e) => dispatch({ kind: "limit", limit: e.target.value })}
            />
          </label>
          {ticket.warning && (
            <p className="warning" role="alert" data-warning="limit">
              {ticket.warning}
            </p>
          )}
          <dl className="ticket-risk">
            <div>
              <dt>Buying power</dt>
              <dd>
                {ticket.buyingPower ? `≈ ${dollars(ticket.buyingPower)} (estimate)` : "—"}
              </dd>
            </div>
            <MaxLoss view={ticket.maxLoss} />
          </dl>
          {ticket.problem && <p className="problem">{ticket.problem}</p>}
          <div className="ticket-actions">
            {state.step === "draft" && (
              <button type="button" onClick={review} disabled={ticket.problem !== null}>
                Review
              </button>
            )}
            {canSubmit(state) && (
              <button type="button" className="submit" onClick={submit}>
                Submit
              </button>
            )}
            {state.step === "submitting" && <span className="muted">Sending…</span>}
            {state.step === "submitted" && (
              <>
                <span data-order={state.brokerId}>
                  Sent: {state.status?.state ?? "sent"}
                  {state.status?.detail ? ` (${state.status.detail})` : ""}
                </span>
                {!final && (
                  <button type="button" onClick={cancel}>
                    Cancel order
                  </button>
                )}
              </>
            )}
          </div>
        </>
      )}
    </aside>
  );
}
