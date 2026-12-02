// Editing legs in place (plan unit M9-03): what each edit turns a leg into
// on the contracts a chain lists, and which chips to flag for their quotes.
//
// Everything here is a pure function of the legs and the listing, so a
// button, a key and a test all reach the same answer.

import type { LegView, QuoteCellView, RightView, StrikeRowView } from "../bindings";
import type { DraftLeg } from "./rows";

/** One expiry's listed contracts, strikes ascending. Both a live chain's
 * expiries and a fixture's are this. */
export interface Listed {
  /** `YYYY-MM-DD`. */
  expiry: string;
  strikes: StrikeRowView[];
}

/** The edits a leg chip takes. */
export type LegEdit =
  | "strikeUp"
  | "strikeDown"
  | "expiryLater"
  | "expiryEarlier"
  | "quantityUp"
  | "quantityDown"
  | "flip"
  | "remove";

export const LEG_EDITS: LegEdit[] = [
  "strikeUp",
  "strikeDown",
  "expiryEarlier",
  "expiryLater",
  "quantityUp",
  "quantityDown",
  "flip",
  "remove",
];

/** What each edit is called on its button. */
export const EDIT_LABEL: Record<LegEdit, string> = {
  strikeUp: "Strike up",
  strikeDown: "Strike down",
  expiryEarlier: "Expiry earlier",
  expiryLater: "Expiry later",
  quantityUp: "Quantity up",
  quantityDown: "Quantity down",
  flip: "Flip side",
  remove: "Remove leg",
};

/** The key that does each edit on a focused chip, for the button's hint. */
export const EDIT_KEY: Partial<Record<LegEdit, string>> = {
  strikeUp: "↑",
  strikeDown: "↓",
  expiryLater: "Shift+↑",
  expiryEarlier: "Shift+↓",
  quantityUp: "+",
  quantityDown: "−",
  remove: "Delete",
};

/** The edit a key press on a focused chip asks for, if any. */
export function editForKey(key: string, shift: boolean): LegEdit | null {
  switch (key) {
    case "ArrowUp":
      return shift ? "expiryLater" : "strikeUp";
    case "ArrowDown":
      return shift ? "expiryEarlier" : "strikeDown";
    case "+":
    case "=":
      return "quantityUp";
    case "-":
    case "_":
      return "quantityDown";
    case "Delete":
    case "Backspace":
      return "remove";
    default:
      return null;
  }
}

function cellOf(row: StrikeRowView, right: RightView): QuoteCellView | null {
  return right === "call" ? row.call : row.put;
}

/** The quote of the contract a leg names, if the listing has it. */
export function quoteOf(listing: Listed[], leg: LegView): QuoteCellView | null {
  if (leg.expiry === null || leg.strike === null || leg.right === null) return null;
  const row = listing
    .find((e) => e.expiry === leg.expiry)
    ?.strikes.find((r) => r.strike === leg.strike);
  return row ? cellOf(row, leg.right) : null;
}

/**
 * Legs as an analysis shows them, named by the listing's OCC symbols so
 * they can be edited. Null when any leg is not an option the listing has.
 */
export function legsFromView(listing: Listed[], legs: LegView[]): DraftLeg[] | null {
  const named: DraftLeg[] = [];
  for (const leg of legs) {
    const cell = quoteOf(listing, leg);
    if (!cell) return null;
    named.push({ symbol: cell.symbol, leg });
  }
  return named;
}

/** The contract `edit` moves `leg` onto, for the edits that move it; null
 * when the listing has no such contract. */
function moved(listing: Listed[], leg: LegView, edit: LegEdit): DraftLeg | null {
  const { expiry, strike, right } = leg;
  if (expiry === null || strike === null || right === null) return null;
  const at = listing.findIndex((e) => e.expiry === expiry);
  const here = listing[at];
  if (!here) return null;
  if (edit === "strikeUp" || edit === "strikeDown") {
    // The next strike that lists this right: a strike with only the other
    // right at it is not a contract this leg can be.
    const rows = here.strikes.filter((r) => cellOf(r, right) !== null);
    const index = rows.findIndex((r) => r.strike === strike);
    const next = index < 0 ? undefined : rows[index + (edit === "strikeUp" ? 1 : -1)];
    const cell = next ? cellOf(next, right) : null;
    return next && cell ? { symbol: cell.symbol, leg: { ...leg, strike: next.strike } } : null;
  }
  // The next listed expiry, at the same strike. If it does not list that
  // strike the edit is refused, not carried to some other strike.
  const next = listing[at + (edit === "expiryLater" ? 1 : -1)];
  const row = next?.strikes.find((r) => r.strike === strike);
  const cell = row ? cellOf(row, right) : null;
  return next && cell ? { symbol: cell.symbol, leg: { ...leg, expiry: next.expiry } } : null;
}

/** The leg after `edit`: the changed leg, `"removed"`, or null when the
 * edit would name a contract the listing does not have. */
function edited(listing: Listed[], leg: DraftLeg, edit: LegEdit): DraftLeg | "removed" | null {
  const quantity = leg.leg.quantity;
  switch (edit) {
    case "remove":
      return "removed";
    case "flip":
      return { ...leg, leg: { ...leg.leg, quantity: -quantity } };
    case "quantityUp":
      return { ...leg, leg: { ...leg.leg, quantity: quantity + Math.sign(quantity) } };
    case "quantityDown": {
      // One contract fewer; the last one going takes the leg with it.
      const fewer = quantity - Math.sign(quantity);
      return fewer === 0 ? "removed" : { ...leg, leg: { ...leg.leg, quantity: fewer } };
    }
    default:
      return moved(listing, leg.leg, edit);
  }
}

/** Whether `edit` can be made to `leg`: false when it would name a contract
 * the listing does not have. */
export function canEdit(listing: Listed[], leg: DraftLeg, edit: LegEdit): boolean {
  return edited(listing, leg, edit) !== null;
}

/**
 * `legs` after `edit` to the leg at `index`, and where that leg now is
 * (null when it is gone). Null when the edit cannot be made.
 *
 * A leg edited onto a contract another leg already holds nets with it, at
 * the earlier of their two places; netting to nothing removes both. No leg
 * is ever left at zero.
 */
export function applyEdit(
  listing: Listed[],
  legs: DraftLeg[],
  index: number,
  edit: LegEdit,
): { legs: DraftLeg[]; index: number | null } | null {
  const leg = legs[index];
  if (!leg) return null;
  const result = edited(listing, leg, edit);
  if (result === null) return null;
  if (result === "removed") {
    return { legs: legs.filter((_, i) => i !== index), index: null };
  }
  const other = legs.findIndex((l, i) => i !== index && l.symbol === result.symbol);
  if (other < 0) {
    return { legs: legs.map((l, i) => (i === index ? result : l)), index };
  }
  const held = legs[other] as DraftLeg;
  const net = held.leg.quantity + result.leg.quantity;
  const rest = legs.filter((_, i) => i !== index && i !== other);
  if (net === 0) return { legs: rest, index: null };
  const place = Math.min(index, other);
  const merged: DraftLeg = { symbol: result.symbol, leg: { ...result.leg, quantity: net } };
  return { legs: [...rest.slice(0, place), merged, ...rest.slice(place)], index: place };
}

/** A quote wider than this share of its mid is flagged. */
export const WIDE_SHARE = 0.2;

/** Why a chip is flagged for its quote. */
export type LiquidityFlag = "oneSided" | "stale" | "wide";

export const FLAG_TEXT: Record<LiquidityFlag, string> = {
  oneSided: "One-sided quote: no bid or no ask, so there is no mid to trade near",
  stale: "Stale quote: older than the chain's 15-minute limit",
  wide: "Wide quote: the spread is more than 20% of the mid",
};

/** The first reason a leg's quote should be flagged, or null. */
export function liquidityFlag(listing: Listed[], leg: LegView): LiquidityFlag | null {
  const quote = quoteOf(listing, leg);
  if (!quote) return null;
  if (quote.bid <= 0 || quote.ask <= 0) return "oneSided";
  if (quote.stale) return "stale";
  const mid = (quote.bid + quote.ask) / 2;
  return quote.ask - quote.bid > WIDE_SHARE * mid ? "wide" : null;
}
