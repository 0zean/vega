import { useCallback, useEffect, useReducer, useRef, useState } from "react";
import type {
  AnalysisSource,
  MaxLossView,
  PositionTicket,
  TicketRequest,
  TradeRequest,
} from "../bindings";
import { formatMoney } from "../format";
import { describeError, refusalCode, type TradingIpc } from "../ipc";
import { canEditLimit, canSubmit, INITIAL, reduce } from "../ticket/state";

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

/** Said when the broker turns out to hold no order for an unanswered submission. */
export const NOT_SENT =
  "The broker holds no such order: nothing was sent. Review the order again to send it.";

/** Nothing to reload: the ticket prices from the chain as it is. */
const NO_RELOAD = () => Promise.resolve();

/**
 * The review ticket: the order, its market three ways, the limit and what
 * review will check, then Review, and only after review, Submit.
 *
 * Prices are fetched, not remembered: the chain is loaded again when the
 * ticket opens and when Review is pressed, and once more if the shell says
 * the chain it priced from has gone stale.
 */
export function Ticket({
  trading,
  source,
  trades,
  position,
  reloadChain = NO_RELOAD,
  onClose,
}: {
  trading: TradingIpc;
  source: AnalysisSource;
  /** A trade against the position held, such as an adjustment, instead of opening it. */
  trades?: TradeRequest[];
  /** A close or a roll of one of the journal's positions, whose fills join
   * it, instead of an order on `source`'s strategy. */
  position?: PositionTicket;
  /** Loads the source's chain again, so the ticket prices from fresh quotes. */
  reloadChain?: () => Promise<unknown>;
  onClose: () => void;
}) {
  const [state, dispatch] = useReducer(reduce, INITIAL);
  // What the shell is asked to price and to review, at a limit.
  const requestAt = useCallback(
    (limit: string | null): TicketRequest => ({
      source,
      limit,
      trades: trades ?? null,
      ...(position ? { position } : {}),
    }),
    [source, trades, position],
  );
  const [error, setError] = useState<string | null>(null);
  // Why the journal's record of this order may be incomplete, as the
  // shell last said with the order or its status.
  const [journalProblem, setJournalProblem] = useState<string | null>(null);
  // What asking the broker settled, kept until the next review: pricing
  // clears errors, and this must outlast it.
  const [notice, setNotice] = useState<string | null>(null);
  const latest = useRef(0);
  // How many times the chain has been loaded for this ticket. Nothing is
  // priced before the first, and each later one prices again.
  const [loads, setLoads] = useState(0);
  // Where the reload for a stale chain stands: tried once, and not again
  // until a pricing comes back fresh, so a chain that stays stale cannot
  // make the ticket reload forever.
  const staleReload = useRef<"idle" | "loading" | "tried">("idle");

  // Opening the ticket loads the chain. A failure is shown, and the ticket
  // still prices from what the shell holds, which says if that is stale.
  useEffect(() => {
    let current = true;
    reloadChain()
      .catch((e: unknown) => {
        if (current) setError(describeError(e));
      })
      .then(() => {
        if (current) setLoads((n) => n + 1);
      });
    return () => {
      current = false;
    };
  }, [reloadChain]);

  // Price the ticket for the limit as typed; only the latest answer counts.
  const { limit, step } = state;
  useEffect(() => {
    if (loads === 0) return;
    if (step !== "pricing" && step !== "draft") return;
    const id = ++latest.current;
    trading.ticket(requestAt(limit === "" ? null : limit)).then(
      (ticket) => {
        if (id !== latest.current) return;
        dispatch({ kind: "priced", ticket });
        setError(null);
        // Left open past the chain's age limit: fetch it and price again.
        if (ticket.problemCode !== "stale_chain") {
          if (staleReload.current === "tried") staleReload.current = "idle";
        } else if (staleReload.current === "idle") {
          staleReload.current = "loading";
          reloadChain()
            .catch((e: unknown) => setError(describeError(e)))
            .then(() => {
              staleReload.current = "tried";
              setLoads((n) => n + 1);
            });
        }
      },
      (e: unknown) => {
        if (id === latest.current) setError(describeError(e));
      },
    );
  }, [trading, requestAt, limit, step, loads, reloadChain]);

  const review = useCallback(() => {
    if (state.step !== "draft") return;
    // The limit asked for travels with the reply, so a reply for any other
    // limit than the one then on screen is dropped.
    const asked = state.limit;
    setNotice(null);
    dispatch({ kind: "review" });
    // Review checks the order against the market as it is now.
    reloadChain()
      .then(() => trading.reviewOrder(requestAt(asked)))
      .then(
        (reviewed) => {
          dispatch({
            kind: "reviewed",
            limit: asked,
            ticket: reviewed.ticket,
            reviewId: reviewed.reviewId,
          });
          setError(null);
        },
        (e: unknown) => {
          dispatch({ kind: "reviewFailed" });
          setError(describeError(e));
        },
      );
  }, [trading, requestAt, state, reloadChain]);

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
        // No clear answer: the order may exist, so this is not a failure
        // to retry but a question for the broker.
        dispatch({ kind: refusalCode(e) === "unanswered" ? "unanswered" : "submitFailed" });
        setError(describeError(e));
      },
    );
  }, [trading, state]);

  const resolve = useCallback(() => {
    if (state.step !== "unresolved") return;
    trading.resolveOrder(state.reviewId).then(
      (found) => {
        dispatch({ kind: "resolved", brokerId: found.brokerId });
        setJournalProblem(found.journalProblem);
        setError(null);
        setNotice(found.brokerId === null ? NOT_SENT : null);
      },
      (e: unknown) => setError(describeError(e)),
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
          {live ? "Live" : "Paper"}{" "}
          {position ? (position.kind === "close" ? "close" : "roll") : trades ? "adjustment" : "order"}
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
      {notice && (
        <p role="alert" className="warning" data-warning="notSent">
          {notice}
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
              disabled={!canEditLimit(state)}
              onChange={(e) => dispatch({ kind: "limit", limit: e.target.value })}
            />
          </label>
          {ticket.quotesAsOf && (
            <p className="muted" data-ticket="quotesAsOf">
              Quotes as of {ticket.quotesAsOf}
            </p>
          )}
          {ticket.sessionNote && (
            <p className="warning" data-warning="session">
              {ticket.sessionNote}
            </p>
          )}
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
          {ticket.plan && (
            <section className="ticket-plan" aria-label="Sequenced plan">
              <p>{ticket.plan.warning}</p>
              <ol>
                {ticket.plan.orders.map((order, i) => (
                  // A plan is a fixed sequence, so the position is the key.
                  <li key={i}>
                    {order.legs
                      .map(
                        (leg) =>
                          `${SIDE[leg.side]} ${leg.ratio * order.quantity} ${leg.symbol} ${INTENT[leg.intent]}`,
                      )
                      .join(", ")}
                  </li>
                ))}
              </ol>
            </section>
          )}
          <div className="ticket-actions">
            {state.step === "draft" && (
              <button
                type="button"
                onClick={review}
                // A stale chain is what Review reloads, so it does not block it.
                disabled={ticket.problem !== null && ticket.problemCode !== "stale_chain"}
              >
                Review
              </button>
            )}
            {canSubmit(state) && (
              <button type="button" className="submit" onClick={submit}>
                Submit
              </button>
            )}
            {state.step === "reviewing" && <span className="muted">Reviewing…</span>}
            {state.step === "submitting" && <span className="muted">Sending…</span>}
            {state.step === "unresolved" && (
              <button type="button" onClick={resolve}>
                Ask the broker
              </button>
            )}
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
