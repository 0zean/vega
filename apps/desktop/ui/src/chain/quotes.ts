// Streamed quotes (plan unit M8-06): the cells of a chain replaced by the
// quotes the shell says have moved.

import type { QuoteCellView, StrikeRowView } from "../bindings";

/** The shell's event when quotes moved. */
export interface QuotesMoved {
  underlying: string;
  /** RFC 3339, UTC: the latest moment any quote of the chain describes now. */
  asOf: string;
  quotes: QuoteCellView[];
}

/**
 * `expiries` with each cell a quote names replaced by it. Rows and
 * expiries no quote touches are the same objects as before, and so is the
 * whole list when none does, so nothing that shows them is drawn again.
 * A quote for a contract the chain does not list changes nothing.
 */
export function applyQuotes<E extends { strikes: StrikeRowView[] }>(
  expiries: E[],
  quotes: QuoteCellView[],
): E[] {
  if (quotes.length === 0) return expiries;
  const moved = new Map(quotes.map((q) => [q.symbol, q]));
  let any = false;
  const next = expiries.map((expiry) => {
    let touched = false;
    const strikes = expiry.strikes.map((row) => {
      const call = row.call ? moved.get(row.call.symbol) : undefined;
      const put = row.put ? moved.get(row.put.symbol) : undefined;
      if (!call && !put) return row;
      touched = true;
      return { ...row, call: call ?? row.call, put: put ?? row.put };
    });
    if (!touched) return expiry;
    any = true;
    return { ...expiry, strikes };
  });
  return any ? next : expiries;
}

/** Streamed snapshots re-run the analysis no more often than this. */
export const REANALYSE_EVERY_MS = 1000;
