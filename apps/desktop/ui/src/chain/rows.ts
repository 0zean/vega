// The chain drawer's rows: a live chain flattened into one list, and the
// window of it that is on screen. Pure functions, so the virtualisation is
// tested without layout.

import type {
  AnalysisSource,
  ChainView,
  ExpiryView,
  FixtureView,
  LegView,
  NonstandardView,
  QuoteCellView,
  RightView,
  StrikeRowView,
} from "../bindings";

export type ChainRow =
  | { kind: "expiry"; key: string; expiry: ExpiryView }
  | { kind: "strike"; key: string; expiry: string; row: StrikeRowView }
  | { kind: "adjustedHeader"; key: string }
  | { kind: "adjusted"; key: string; item: NonstandardView };

/** One header per expiry, then its strikes; adjusted series last, flagged. */
export function chainRows(view: ChainView): ChainRow[] {
  const rows: ChainRow[] = [];
  for (const expiry of view.expiries) {
    rows.push({ kind: "expiry", key: `e:${expiry.expiry}`, expiry });
    for (const row of expiry.strikes) {
      rows.push({ kind: "strike", key: `s:${expiry.expiry}:${row.strike}`, expiry: expiry.expiry, row });
    }
  }
  if (view.nonstandard.length > 0) {
    rows.push({ kind: "adjustedHeader", key: "adjusted" });
    for (const item of view.nonstandard) rows.push({ kind: "adjusted", key: `a:${item.symbol}`, item });
  }
  return rows;
}

/** The rows `[start, end)` to render for a scroll position, with `overscan` rows either side. */
export function visibleRange(
  scrollTop: number,
  viewportHeight: number,
  rowHeight: number,
  count: number,
  overscan: number,
): { start: number; end: number } {
  const first = Math.floor(Math.max(0, scrollTop) / rowHeight);
  const shown = Math.ceil(viewportHeight / rowHeight);
  const start = Math.max(0, first - overscan);
  const end = Math.min(count, first + shown + overscan);
  return { start, end: Math.max(start, end) };
}

/** A leg added from the chain, identified by its OCC symbol. */
export interface DraftLeg {
  symbol: string;
  leg: LegView;
  /** What a held leg was entered at, per share, as the shell states it. */
  entry?: string;
}

/** Legs added from one underlying's chain. */
export interface Draft {
  underlying: string;
  legs: DraftLeg[];
}

export const EMPTY_DRAFT: Draft = { underlying: "", legs: [] };

/**
 * Adds `quantity` of one contract: +1 from an ask, −1 from a bid. A second
 * click on the same contract nets with the first; a leg that nets to zero
 * is removed. A leg from another underlying starts a new draft.
 */
export function addLeg(
  draft: Draft,
  underlying: string,
  expiry: string,
  strike: number,
  right: RightView,
  cell: QuoteCellView,
  quantity: number,
): Draft {
  const legs = draft.underlying === underlying ? draft.legs : [];
  const existing = legs.find((l) => l.symbol === cell.symbol);
  if (!existing) {
    return { underlying, legs: [...legs, { symbol: cell.symbol, leg: { quantity, expiry, strike, right } }] };
  }
  const netted = existing.leg.quantity + quantity;
  return {
    underlying,
    legs:
      netted === 0
        ? legs.filter((l) => l !== existing)
        : legs.map((l) => (l === existing ? { ...l, leg: { ...l.leg, quantity: netted } } : l)),
  };
}

/**
 * What to analyse: the live legs on their chain while there are any, or
 * else the fixture's preset; `null` until the fixture has loaded. Legs
 * that every one state an entry price, a held position's, are sent with
 * them, and are then analysed at that cost and not at the chain's mids.
 */
export function analysisSource(draft: Draft, fixture: FixtureView | null, preset: string): AnalysisSource | null {
  if (draft.legs.length > 0) {
    const held = draft.legs.every((l) => l.entry !== undefined);
    return {
      kind: "live",
      underlying: draft.underlying,
      legs: draft.legs.map(({ symbol, leg, entry }) =>
        held && entry !== undefined
          ? { symbol, quantity: leg.quantity, entry }
          : { symbol, quantity: leg.quantity },
      ),
    };
  }
  return fixture && preset ? { kind: "fixture", fixture: fixture.id, preset } : null;
}

/** The draft with no entry prices: once a leg is edited it is no longer
 * the position that was held, and is analysed at the chain's mids. */
export function withoutEntries(legs: DraftLeg[]): DraftLeg[] {
  return legs.map(({ symbol, leg }) => ({ symbol, leg }));
}

/** True when two sources name the same strategy. */
export function sameSource(a: AnalysisSource, b: AnalysisSource): boolean {
  return JSON.stringify(a) === JSON.stringify(b);
}
