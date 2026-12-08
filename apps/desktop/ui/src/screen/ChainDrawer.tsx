import { type FormEvent, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import type { ChainView, ExpiryView, IvStandingView, QuoteCellView, RightView, StrikeRowView } from "../bindings";
import { type QuotesMoved, applyQuotes } from "../chain/quotes";
import { type ChainRow, chainRows, visibleRange } from "../chain/rows";
import { describeError, type Ipc } from "../ipc";
import { shortDate } from "./stats";

/** Height of one row, in CSS pixels; the stylesheet uses the same. */
export const ROW_HEIGHT = 26;
/** Rows rendered beyond each edge of the viewport, so fast scrolls stay filled. */
const OVERSCAN = 8;
/** The viewport assumed before it can be measured (and under jsdom, which has no layout). */
const FALLBACK_VIEWPORT = 480;
/** How often an open drawer refreshes its chain. */
const REFRESH_MS = 30_000;

/** What clicking a price adds: the contract, and +1 from an ask or −1 from a bid. */
export interface LegClick {
  underlying: string;
  expiry: string;
  strike: number;
  right: RightView;
  cell: QuoteCellView;
  quantity: 1 | -1;
}

const timeInNewYork = new Intl.DateTimeFormat("en-US", {
  timeZone: "America/New_York",
  hour: "2-digit",
  minute: "2-digit",
  second: "2-digit",
  hour12: false,
});

/** A vol as a percentage to one decimal, or a dash when there is none. */
export function formatVol(vol: number | null): string {
  return vol === null ? "—" : `${(vol * 100).toFixed(1)}%`;
}

/** `IVP 71% · IVR 44`: percentile first, since one spike distorts rank for a year. */
export function standingText(standing: IvStandingView): string {
  return `IVP ${Math.round(standing.percentile * 100)}% · IVR ${Math.round(standing.rank * 100)}`;
}

/** `2026-12-18 · 21d · IV 100.5% · EM ±3.99 · 41 strikes`. */
export function expiryHeading(expiry: ExpiryView): string {
  const move = expiry.expectedMove === null ? "—" : `±${expiry.expectedMove.toFixed(2)}`;
  // An expiry the model's surface does not hold reads its vol from the two
  // quotes around its forward instead, and is marked.
  const from = expiry.atmFromQuotes && expiry.atmIv !== null ? " (quotes)" : "";
  return `${expiry.expiry} · ${expiry.days}d · IV ${formatVol(expiry.atmIv)}${from} · EM ${move} · ${expiry.strikes.length} strikes`;
}

function contractLabel(expiry: string, strike: number, right: RightView): string {
  return `${shortDate(expiry)} ${strike}${right === "call" ? "C" : "P"}`;
}

/**
 * The chain drawer: an underlying's live chain, calls left and puts right.
 * Clicking an ask adds a long leg, clicking a bid a short one. It refreshes
 * itself while open; a refresh replaces quotes in place, so rows never move.
 */
export function ChainDrawer({
  ipc,
  onLeg,
  onClose,
  onLoaded,
  streamed = null,
  initialSymbol = "UVXY",
}: {
  ipc: Pick<Ipc, "loadChain">;
  /** The underlying the drawer opens on. */
  initialSymbol?: string;
  /** Told each chain as it arrives, so the screen can follow it. */
  onLoaded?: (chain: ChainView) => void;
  /** The quotes the stream last said moved: they replace the ones shown,
   * in place, when they are for the chain shown. */
  streamed?: QuotesMoved | null;
  onLeg: (click: LegClick) => void;
  onClose: () => void;
}) {
  const [symbol, setSymbol] = useState(initialSymbol);
  const [includeAdjusted, setIncludeAdjusted] = useState(false);
  const [chain, setChain] = useState<ChainView | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [loading, setLoading] = useState(false);
  const latest = useRef(0);

  const load = useCallback(
    (underlying: string, adjusted: boolean) => {
      const id = ++latest.current;
      setLoading(true);
      ipc.loadChain({ underlying: underlying.trim().toUpperCase(), includeNonstandard: adjusted }).then(
        (view) => {
          if (id !== latest.current) return;
          setChain(view);
          setError(null);
          setLoading(false);
          onLoaded?.(view);
        },
        (e: unknown) => {
          if (id !== latest.current) return;
          setError(describeError(e));
          setLoading(false);
        },
      );
    },
    [ipc, onLoaded],
  );

  useEffect(() => {
    if (!streamed) return;
    setChain((held) => {
      if (!held || held.underlying !== streamed.underlying) return held;
      const expiries = applyQuotes(held.expiries, streamed.quotes);
      return expiries === held.expiries ? held : { ...held, asOf: streamed.asOf, expiries };
    });
  }, [streamed]);

  // Load once on opening. Typing a symbol loads nothing until it is submitted.
  const opening = useRef({ symbol, includeAdjusted });
  useEffect(() => load(opening.current.symbol, opening.current.includeAdjusted), [load]);

  const shown = chain?.underlying;
  useEffect(() => {
    if (!shown) return;
    const timer = setInterval(() => load(shown, includeAdjusted), REFRESH_MS);
    return () => clearInterval(timer);
  }, [shown, includeAdjusted, load]);

  const submit = (e: FormEvent) => {
    e.preventDefault();
    load(symbol, includeAdjusted);
  };

  return (
    <aside className="drawer" aria-label="Chain">
      <form className="drawer-controls" onSubmit={submit}>
        <input
          aria-label="Underlying"
          value={symbol}
          spellCheck={false}
          onChange={(e) => setSymbol(e.target.value)}
        />
        <button type="submit">Load</button>
        <label className="check">
          <input
            type="checkbox"
            checked={includeAdjusted}
            onChange={(e) => {
              setIncludeAdjusted(e.target.checked);
              load(chain?.underlying ?? symbol, e.target.checked);
            }}
          />
          Adjusted series
        </label>
        <button type="button" onClick={() => load(chain?.underlying ?? symbol, includeAdjusted)}>
          Refresh
        </button>
        <button type="button" className="close" aria-label="Close chain" onClick={onClose}>
          ×
        </button>
      </form>
      {error && (
        <p role="alert" className="error">
          {error}
        </p>
      )}
      {chain && (
        <p className="drawer-status" aria-label="Chain status">
          <span className="symbol">{chain.underlying}</span> <span className="spot">{chain.spot.toFixed(2)}</span>{" "}
          <span
            className="iv30"
            title={`30-day constant-maturity implied vol, interpolated in total variance between expiries. Forwards assume a ${(chain.assumedRate * 100).toFixed(2)}% rate.`}
          >
            IV30 {formatVol(chain.iv30)}
          </span>{" "}
          {chain.ivStanding && (
            <>
              <span
                className="iv-standing"
                title={`IV percentile: the share of the last ${chain.ivStanding.lookbackDays} archived trading days with a lower IV30. IV rank: where IV30 sits between their low and high.`}
              >
                {standingText(chain.ivStanding)}
              </span>{" "}
            </>
          )}
          <span className="muted">
            quotes as of {timeInNewYork.format(new Date(chain.asOf))} ET{loading ? " · refreshing…" : ""}
          </span>
        </p>
      )}
      {chain && <ChainTable chain={chain} onLeg={onLeg} />}
    </aside>
  );
}

/** The chain as a virtualised grid: only rows near the viewport exist in the DOM. */
export function ChainTable({ chain, onLeg }: { chain: ChainView; onLeg: (click: LegClick) => void }) {
  const rows = useMemo(() => chainRows(chain), [chain]);
  const scroller = useRef<HTMLDivElement>(null);
  const [scrollTop, setScrollTop] = useState(0);
  const [viewport, setViewport] = useState(FALLBACK_VIEWPORT);

  useLayoutEffect(() => {
    const element = scroller.current;
    if (!element) return;
    const measure = () => setViewport(element.clientHeight || FALLBACK_VIEWPORT);
    measure();
    if (typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(measure);
    observer.observe(element);
    return () => observer.disconnect();
  }, []);

  const { start, end } = visibleRange(scrollTop, viewport, ROW_HEIGHT, rows.length, OVERSCAN);
  return (
    <>
      <div className="chain-head" aria-hidden="true">
        <span>Call bid</span>
        <span>Call ask</span>
        <span>Strike</span>
        <span>Put bid</span>
        <span>Put ask</span>
      </div>
      <div
        ref={scroller}
        className="chain-scroll"
        role="grid"
        aria-label="Option chain"
        aria-rowcount={rows.length}
        onScroll={(e) => setScrollTop(e.currentTarget.scrollTop)}
      >
        <div className="chain-body" style={{ height: rows.length * ROW_HEIGHT }}>
          {rows.slice(start, end).map((row, i) => (
            <Row
              key={row.key}
              row={row}
              index={start + i}
              underlying={chain.underlying}
              spot={chain.spot}
              onLeg={onLeg}
            />
          ))}
        </div>
      </div>
    </>
  );
}

function Row({
  row,
  index,
  underlying,
  spot,
  onLeg,
}: {
  row: ChainRow;
  index: number;
  underlying: string;
  spot: number;
  onLeg: (click: LegClick) => void;
}) {
  const style = { transform: `translateY(${index * ROW_HEIGHT}px)` };
  switch (row.kind) {
    case "expiry":
      return (
        <div role="row" aria-rowindex={index + 1} className="chain-row expiry" style={style}>
          <span role="columnheader">{expiryHeading(row.expiry)}</span>
        </div>
      );
    case "adjustedHeader":
      return (
        <div role="row" aria-rowindex={index + 1} className="chain-row expiry adjusted" style={style}>
          <span role="columnheader">Adjusted series · close only</span>
        </div>
      );
    case "adjusted": {
      const { item } = row;
      return (
        <div
          role="row"
          aria-rowindex={index + 1}
          className="chain-row adjusted"
          data-symbol={item.symbol}
          style={style}
          title="Delivers something other than 100 shares; Alpaca accepts closing orders only"
        >
          <span role="gridcell" className="flag">
            {item.symbol}
          </span>
          <span role="gridcell">{item.bid.toFixed(2)}</span>
          <span role="gridcell">{item.ask.toFixed(2)}</span>
        </div>
      );
    }
    case "strike":
      return (
        <StrikeRow
          row={row.row}
          expiry={row.expiry}
          index={index}
          underlying={underlying}
          spot={spot}
          onLeg={onLeg}
          style={style}
        />
      );
  }
}

function StrikeRow({
  row,
  expiry,
  index,
  underlying,
  spot,
  onLeg,
  style,
}: {
  row: StrikeRowView;
  expiry: string;
  index: number;
  underlying: string;
  spot: number;
  onLeg: (click: LegClick) => void;
  style: { transform: string };
}) {
  const price = (right: RightView, cell: QuoteCellView | null, side: "bid" | "ask") => {
    if (!cell) return <span role="gridcell" className="empty" />;
    const value = side === "bid" ? cell.bid : cell.ask;
    const quantity = side === "ask" ? 1 : -1;
    const verb = side === "ask" ? "Buy" : "Sell";
    const itm = right === "call" ? row.strike < spot : row.strike > spot;
    return (
      <span role="gridcell" className={itm ? "itm" : undefined}>
        <button
          type="button"
          className={`price ${side}`}
          aria-label={`${verb} ${contractLabel(expiry, row.strike, right)} at ${value.toFixed(2)}`}
          onClick={() => onLeg({ underlying, expiry, strike: row.strike, right, cell, quantity })}
        >
          {value.toFixed(2)}
        </button>
      </span>
    );
  };
  return (
    <div role="row" aria-rowindex={index + 1} className="chain-row" style={style}>
      {price("call", row.call, "bid")}
      {price("call", row.call, "ask")}
      <span role="rowheader" className="strike">
        {row.strike}
      </span>
      {price("put", row.put, "bid")}
      {price("put", row.put, "ask")}
    </div>
  );
}
