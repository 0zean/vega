import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type {
  LegView,
  LotView,
  PositionLegView,
  PositionTicket,
  PositionView,
  PositionsView,
} from "../bindings";
import type { Listed } from "../chain/edit";
import { formatMoney, formatPrice } from "../format";
import { describeError, type TradingIpc } from "../ipc";

/** How often the drawer loads its positions' chains again for fresh marks. */
export const MARKS_EVERY_MS = 30_000;

/** Why a leg has no mark, in words. */
export const MARK_PROBLEM: Record<string, string> = {
  quote_one_sided: "one-sided quote",
  quote_stale: "stale quote",
  quote_empty: "no quote",
  quote_crossed: "crossed quote",
  no_chain: "no chain loaded",
  not_in_chain: "not in the chain",
};

/** Said of a position whose fills did not all report each leg's price. */
export const NO_FILL_PRICE =
  "Cost and P&L are not known: a fill of this position reported only its net price, not each leg's.";

/** Why a position with shares in it cannot be loaded into the strategy bar. */
export const SHARES_NOT_ANALYSED = "A position holding shares is not analysed from here yet.";

/** Why lots on different underlyings cannot be grouped. */
export const ONE_UNDERLYING = "A strategy is on one underlying: pick fills of the same one.";

const RIGHT: Record<string, string> = { call: "C", put: "P" };

/** A leg in a line: `−2 2026-12-18 25 C`, or `+100 shares`. */
export function legLabel(leg: LegView): string {
  const sign = leg.quantity < 0 ? "−" : "+";
  const size = `${sign}${Math.abs(leg.quantity)}`;
  if (leg.expiry === null || leg.strike === null || leg.right === null) return `${size} shares`;
  return `${size} ${leg.expiry} ${leg.strike} ${RIGHT[leg.right]}`;
}

/** Decimal text from the shell as signed dollars. */
function dollars(text: string | null, sign = true): string {
  return text === null ? "—" : formatMoney(Number(text), { sign });
}

/** One contract a leg could be rolled to. */
export interface RollTarget {
  symbol: string;
  label: string;
}

/**
 * Where `leg` can be rolled on the contracts `listing` holds: the same
 * strike at the other expiries, then the other strikes of its own expiry,
 * always the same right, never a contract the position already holds.
 */
export function rollTargets(
  listing: Listed[],
  position: PositionView,
  leg: PositionLegView,
): RollTarget[] {
  const { expiry, strike, right } = leg.leg;
  if (expiry === null || strike === null || right === null) return [];
  const held = new Set(position.legs.map((l) => l.symbol));
  const out: RollTarget[] = [];
  const add = (at: string, row: Listed["strikes"][number]) => {
    const cell = right === "call" ? row.call : row.put;
    if (!cell || held.has(cell.symbol)) return;
    out.push({ symbol: cell.symbol, label: `${at} ${row.strike} ${RIGHT[right]}` });
  };
  for (const listed of listing) {
    if (listed.expiry === expiry) continue;
    const row = listed.strikes.find((r) => r.strike === strike);
    if (row) add(listed.expiry, row);
  }
  const own = listing.find((l) => l.expiry === expiry);
  for (const row of own?.strikes ?? []) {
    if (row.strike !== strike) add(expiry, row);
  }
  return out;
}

function Leg({
  position,
  leg,
  targets,
  onRoll,
}: {
  position: PositionView;
  leg: PositionLegView;
  targets: RollTarget[];
  onRoll?: (to: string) => void;
}) {
  const problem = leg.markProblem ? (MARK_PROBLEM[leg.markProblem] ?? leg.markProblem) : null;
  return (
    <tr data-leg={leg.symbol}>
      <th scope="row">{legLabel(leg.leg)}</th>
      <td data-cell="entry">{leg.entry === null ? "—" : formatPrice(Number(leg.entry))}</td>
      <td data-cell="mark" className={leg.mark === null ? "unavailable" : undefined}>
        {leg.mark === null ? `unavailable (${problem ?? "no mark"})` : formatPrice(Number(leg.mark))}
      </td>
      <td data-cell="unrealised">{dollars(leg.unrealised)}</td>
      <td>
        {onRoll && targets.length > 0 && (
          <select
            aria-label={`Roll ${leg.symbol} of position ${position.id}`}
            value=""
            onChange={(e) => e.target.value && onRoll(e.target.value)}
          >
            <option value="">Roll to…</option>
            {targets.map((t) => (
              <option key={t.symbol} value={t.symbol}>
                {t.label}
              </option>
            ))}
          </select>
        )}
      </td>
    </tr>
  );
}

function Open({
  position,
  listing,
  onSelect,
  onTicket,
}: {
  position: PositionView;
  listing: Listed[];
  onSelect: (position: PositionView) => void;
  onTicket?: (position: PositionView, action: PositionTicket) => void;
}) {
  const partial = position.missing.length > 0;
  const shares = position.legs.some((l) => l.leg.expiry === null);
  return (
    <li data-position={position.id}>
      <header>
        <strong>{position.underlying}</strong>
        <span className="muted">
          {position.legs.map((l) => legLabel(l.leg)).join(" / ")}
          {position.origin === "manual" ? " · grouped by hand" : ""}
        </span>
      </header>
      {position.problem !== null && (
        <p className="warning" data-warning="noFillPrice">
          {position.problem === "no_fill_price" ? NO_FILL_PRICE : position.problem}
        </p>
      )}
      <dl>
        <div data-figure="cost">
          <dt>Cost</dt>
          <dd>{dollars(position.cost, false)}</dd>
        </div>
        <div data-figure="unrealised" data-partial={partial || undefined}>
          <dt>{partial ? "Unrealised (partial)" : "Unrealised"}</dt>
          <dd>
            {dollars(position.unrealised)}
            {partial && position.unrealised !== null && (
              <span className="muted"> without {position.missing.join(", ")}</span>
            )}
          </dd>
        </div>
        <div data-figure="realised">
          <dt>Realised</dt>
          <dd>{dollars(position.realised)}</dd>
        </div>
      </dl>
      <table>
        <thead>
          <tr>
            <th scope="col">Leg</th>
            <th scope="col">Entry</th>
            <th scope="col">Mark</th>
            <th scope="col">Unrealised</th>
            <th scope="col" />
          </tr>
        </thead>
        <tbody>
          {position.legs.map((leg) => (
            <Leg
              key={leg.symbol}
              position={position}
              leg={leg}
              targets={rollTargets(listing, position, leg)}
              onRoll={
                onTicket &&
                ((to) =>
                  onTicket(position, { kind: "roll", strategy: position.id, leg: leg.symbol, to }))
              }
            />
          ))}
        </tbody>
      </table>
      <p className="muted" data-position-marks>
        {position.marksAsOf ? `Marks as of ${position.marksAsOf}` : "No chain loaded: no marks."}
      </p>
      <div className="position-actions">
        <button
          type="button"
          disabled={shares}
          title={shares ? SHARES_NOT_ANALYSED : undefined}
          onClick={() => onSelect(position)}
        >
          Analyse
        </button>
        {onTicket && (
          <button
            type="button"
            onClick={() => onTicket(position, { kind: "close", strategy: position.id })}
          >
            Close position
          </button>
        )}
      </div>
    </li>
  );
}

function Ungrouped({
  lots,
  onGroup,
}: {
  lots: LotView[];
  onGroup: (ids: number[]) => void;
}) {
  const [picked, setPicked] = useState<number[]>([]);
  // A lot grouped or gone since it was ticked is no longer picked.
  const chosen = lots.filter((l) => picked.includes(l.id));
  const mixed = new Set(chosen.map((l) => l.underlying)).size > 1;
  return (
    <section aria-label="Ungrouped fills" className="ungrouped">
      <h3>Ungrouped fills</h3>
      <ul>
        {lots.map((lot) => (
          <li key={lot.id} data-lot={lot.id}>
            <label>
              <input
                type="checkbox"
                checked={picked.includes(lot.id)}
                onChange={(e) =>
                  setPicked((held) =>
                    e.target.checked ? [...held, lot.id] : held.filter((id) => id !== lot.id),
                  )
                }
              />
              {lot.quantity < 0 ? "−" : "+"}
              {Math.abs(lot.quantity)} {lot.symbol}
              {lot.price === null ? "" : ` at ${formatPrice(Number(lot.price))}`}
            </label>
          </li>
        ))}
      </ul>
      <button
        type="button"
        disabled={chosen.length === 0 || mixed}
        title={mixed ? ONE_UNDERLYING : undefined}
        onClick={() => {
          onGroup(chosen.map((l) => l.id));
          setPicked([]);
        }}
      >
        Group as one strategy
      </button>
    </section>
  );
}

/**
 * The Positions drawer: the journal's strategies with their cost and
 * profit and loss at the live marks, the closed ones with what they
 * realised, and the fills that belong to no strategy.
 *
 * Marks are fetched, not remembered: opening the drawer loads the chain of
 * every open position's underlying, and again every 30 seconds. A leg
 * without a fresh two-sided quote is shown unavailable and the total says
 * it is partial.
 */
export function Positions({
  trading,
  loadChain,
  listing = {},
  refresh,
  onSelect,
  onTicket,
  onClose,
}: {
  trading: TradingIpc;
  /** Loads one underlying's live chain again. */
  loadChain: (underlying: string) => Promise<unknown>;
  /** Each underlying's listed contracts, as last loaded: where a leg can roll. */
  listing?: Record<string, Listed[]>;
  /** Changes when a fill may have landed, so the positions are asked for again. */
  refresh?: unknown;
  /** Loads the position into the strategy bar. */
  onSelect: (position: PositionView) => void;
  /** Opens a close or roll ticket; absent where orders cannot be sent. */
  onTicket?: (position: PositionView, action: PositionTicket) => void;
  onClose: () => void;
}) {
  const [view, setView] = useState<PositionsView | null>(null);
  const [error, setError] = useState<string | null>(null);
  const latest = useRef(0);

  const show = useCallback((id: number, answer: Promise<PositionsView> | undefined) => {
    answer?.then(
      (positions) => {
        if (id !== latest.current) return;
        setView(positions);
        setError(null);
      },
      (e: unknown) => {
        if (id === latest.current) setError(describeError(e));
      },
    );
  }, []);

  // The positions as the shell has them now, then again once the chains of
  // the open ones have been loaded afresh.
  const load = useCallback(() => {
    const id = ++latest.current;
    const asked = trading.positions?.();
    show(id, asked);
    asked?.then(
      (positions) => {
        const underlyings = [
          ...new Set(positions.positions.filter((p) => p.open).map((p) => p.underlying)),
        ];
        if (underlyings.length === 0 || id !== latest.current) return;
        // A chain that will not load leaves its marks as they were; the
        // drawer says how old they are.
        Promise.all(underlyings.map((u) => loadChain(u).catch(() => {}))).then(() => {
          if (id === latest.current) show(id, trading.positions?.());
        });
      },
      () => {},
    );
  }, [trading, loadChain, show]);

  // `refresh` is not read: a change in it is the signal to ask again.
  useEffect(() => {
    load();
    const timer = setInterval(load, MARKS_EVERY_MS);
    return () => clearInterval(timer);
  }, [load, refresh]);

  const group = useCallback(
    (ids: number[]) => {
      const id = ++latest.current;
      show(id, trading.groupLots?.(ids));
    },
    [trading, show],
  );

  const open = useMemo(() => view?.positions.filter((p) => p.open) ?? [], [view]);
  const closed = useMemo(() => view?.positions.filter((p) => !p.open) ?? [], [view]);
  const problem = error ?? view?.journalProblem ?? null;
  return (
    <aside className="positions" aria-label="Positions">
      <header>
        <h2>Positions</h2>
        <button type="button" onClick={onClose} aria-label="Close positions">
          ×
        </button>
      </header>
      {problem && (
        <p role="alert" className="warning">
          {problem}
        </p>
      )}
      {view === null && !error && <p className="muted">Loading…</p>}
      {view !== null && open.length === 0 && (
        <p className="muted" data-positions="none">
          No open positions.
        </p>
      )}
      {open.length > 0 && (
        <ul className="open-positions" aria-label="Open positions">
          {open.map((position) => (
            <Open
              key={position.id}
              position={position}
              listing={listing[position.underlying] ?? []}
              onSelect={onSelect}
              onTicket={onTicket}
            />
          ))}
        </ul>
      )}
      {view !== null && view.ungrouped.length > 0 && (
        <Ungrouped lots={view.ungrouped} onGroup={group} />
      )}
      {closed.length > 0 && (
        <section aria-label="Closed positions" className="closed-positions">
          <h3>Closed</h3>
          <ul>
            {closed.map((position) => (
              <li key={position.id} data-position={position.id}>
                <strong>{position.underlying}</strong>{" "}
                {position.realised === null
                  ? "realised not known"
                  : `realised ${dollars(position.realised)}`}
              </li>
            ))}
          </ul>
        </section>
      )}
    </aside>
  );
}
