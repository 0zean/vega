// What the chart draws, independent of where the numbers came from.

import type { DecodedAnalysis } from "../payload";

export interface ChartModel {
  /** Underlying prices, strictly increasing. */
  grid: Float64Array;
  /** Profit and loss at the horizon (solid, ink). */
  horizon: Float64Array;
  /** Profit and loss on the evaluation date (dashed, blue). */
  evaluated: Float64Array;
  /** Density of the price distribution at the horizon, per $1. */
  density?: Float64Array;
  spot: number;
  /** Prices where horizon profit and loss is zero. */
  breakevens: number[];
  /** The ±1σ lines and median. */
  percentiles?: { low: number; median: number; high: number };
  /** Expected move either side of spot, per share. */
  expectedMove?: number;
  /** Profit and loss under a lower and a higher vol, for multi-expiry positions. */
  band?: { low: Float64Array; high: Float64Array };
  /** The position a what-if is compared against: its horizon curve, on its own grid (grey). */
  ghost?: Ghost;
  /** An adjustment the explorer suggests: the position's horizon curve after it (green). */
  candidate?: Ghost;
  /** Grid index the crosshair is on. */
  crosshair?: number;
  /** The profit target and loss limit, as profit and loss in dollars. */
  exits?: Exits;
  /** The hedge plan's steps: a vertical marker at each one's price. */
  plan?: PlanMarker[];
  /** A handle on the price axis for each leg that can be dragged to another strike. */
  handles?: StrikeHandle[];
  /**
   * The price range drawn, where it is not the grid's own: while a handle
   * is dragged the axis stays as it was when the drag began.
   */
  domain?: [number, number];
}

/** A leg's handle on the price axis. */
export interface StrikeHandle {
  /** The leg's place among the legs on screen. */
  leg: number;
  strike: number;
  /** The leg, as its chip names it. */
  label: string;
  /** Being dragged. */
  held?: boolean;
}

/** One step of the hedge plan on the chart. */
export interface PlanMarker {
  /** Its side and its place on it: `below:0`. */
  key: string;
  price: number;
  /** The trade, in a few words. */
  label: string;
  /** Pointed at, here or in the plan's table. */
  highlighted?: boolean;
}

/**
 * When the position is to be closed: profit at or above `target`, or a
 * loss at or beyond `limit`, which is below zero. Null where none is set.
 */
export interface Exits {
  target: number | null;
  limit: number | null;
}

/** A horizon curve kept to compare against. */
export interface Ghost {
  grid: Float64Array;
  values: Float64Array;
}

/** CSS pixels, plus the device pixel ratio of the backing store. */
export interface Viewport {
  width: number;
  height: number;
  dpr: number;
}

export function chartModel(
  { view, curves }: DecodedAnalysis,
  crosshair?: number,
  ghost?: Ghost,
  candidate?: Ghost,
  exits?: Exits,
  plan?: PlanMarker[],
): ChartModel {
  return {
    grid: curves.grid,
    horizon: curves.horizon,
    evaluated: curves.evaluated,
    density: curves.density,
    spot: view.spot,
    breakevens: view.breakevens,
    percentiles: view.percentiles,
    expectedMove: view.expectedMove.kind === "value" ? view.expectedMove.amount : undefined,
    band: curves.band,
    ghost,
    candidate,
    crosshair,
    exits,
    plan,
  };
}
