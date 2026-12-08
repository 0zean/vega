// The risk-profile chart: a pure function of a model and a viewport, drawing
// into any ChartContext. Layout (scales, marker positions) is computed
// separately so it can be tested and hit-tested without drawing.

import { formatMoney, formatPrice, formatSigned, formatTick } from "../format";
import type { ChartContext } from "./context";
import type { ChartModel, Exits, PlanMarker, StrikeHandle, Viewport } from "./model";
import { type LinearScale, linearScale } from "./scale";

export const MARGIN = { left: 64, right: 16, top: 16, bottom: 32 } as const;

/** Share of the plot's height the distribution may fill. */
const DENSITY_HEIGHT = 0.22;
/** Space added above and below the data, as a share of its span. */
const Y_PADDING = 0.08;
const MARKER_RADIUS = 3.5;

export const THEME = {
  background: "#ffffff",
  grid: "#e7e9ef",
  label: "#6b7385",
  zero: "#9aa1b2",
  distribution: "rgba(99, 102, 241, 0.10)",
  expectedMove: "rgba(234, 179, 8, 0.12)",
  percentile: "#8b93a7",
  spot: "#64748b",
  band: "rgba(37, 99, 235, 0.12)",
  ghost: "#b4bac7",
  candidate: "#16a34a",
  horizon: "#1b1f2a",
  evaluated: "#2563eb",
  profit: "#15803d",
  loss: "#dc2626",
  plan: "#7c3aed",
  planHighlight: "#4c1d95",
  handle: "#1b1f2a",
  handleHeld: "#2563eb",
  crosshair: "#475569",
  font: "11px system-ui, sans-serif",
} as const;

export interface Plot {
  left: number;
  top: number;
  right: number;
  bottom: number;
}

export interface Frame {
  plot: Plot;
  x: LinearScale;
  y: LinearScale;
}

function extent(values: Iterable<number>, start: [number, number]): [number, number] {
  let [low, high] = start;
  for (const v of values) {
    if (!Number.isFinite(v)) continue;
    if (v < low) low = v;
    if (v > high) high = v;
  }
  return [low, high];
}

/** Scales and plot area for a model at a viewport size. */
export function layout(model: ChartModel, viewport: Viewport): Frame {
  const plot: Plot = {
    left: MARGIN.left,
    top: MARGIN.top,
    right: Math.max(MARGIN.left + 1, viewport.width - MARGIN.right),
    bottom: Math.max(MARGIN.top + 1, viewport.height - MARGIN.bottom),
  };
  const n = model.grid.length;
  let x0 = n > 0 ? (model.grid[0] ?? 0) : 0;
  let x1 = n > 0 ? (model.grid[n - 1] ?? 1) : 1;
  if (model.domain) [x0, x1] = model.domain;
  if (!(x1 > x0)) [x0, x1] = [x0 - 1, x0 + 1];

  // Zero is always on the chart, so profit and loss read against it.
  let range = extent(model.horizon, [0, 0]);
  range = extent(model.evaluated, range);
  if (model.band) range = extent(model.band.high, extent(model.band.low, range));
  if (model.ghost) range = extent(model.ghost.values, range);
  if (model.candidate) range = extent(model.candidate.values, range);
  let [y0, y1] = range;
  if (!(y1 > y0)) [y0, y1] = [y0 - 1, y1 + 1];
  const pad = (y1 - y0) * Y_PADDING;

  return {
    plot,
    x: linearScale([x0, x1], [plot.left, plot.right]),
    y: linearScale([y0 - pad, y1 + pad], [plot.bottom, plot.top]),
  };
}

/** Sizes a canvas's backing store for the device pixel ratio. */
export function sizeCanvas(
  canvas: { width: number; height: number; style: { width: string; height: string } },
  viewport: Viewport,
): void {
  canvas.width = Math.round(viewport.width * viewport.dpr);
  canvas.height = Math.round(viewport.height * viewport.dpr);
  canvas.style.width = `${viewport.width}px`;
  canvas.style.height = `${viewport.height}px`;
}

export interface Hit {
  index: number;
  spot: number;
  horizon: number;
  evaluated: number;
}

/** The grid point nearest to horizontal position `px`, and both curves there. */
export function hitTest(model: ChartModel, viewport: Viewport, px: number): Hit | null {
  const grid = model.grid;
  if (grid.length === 0) return null;
  const { x, plot } = layout(model, viewport);
  const price = x.invert(Math.min(Math.max(px, plot.left), plot.right));
  let lo = 0;
  let hi = grid.length - 1;
  while (hi - lo > 1) {
    const mid = (lo + hi) >> 1;
    if ((grid[mid] ?? 0) <= price) lo = mid;
    else hi = mid;
  }
  const index =
    Math.abs((grid[hi] ?? 0) - price) < Math.abs((grid[lo] ?? 0) - price) ? hi : lo;
  return {
    index,
    spot: grid[index] ?? Number.NaN,
    horizon: model.horizon[index] ?? Number.NaN,
    evaluated: model.evaluated[index] ?? Number.NaN,
  };
}

function inside(frame: Frame, price: number): boolean {
  const [d0, d1] = frame.x.domain;
  return Number.isFinite(price) && price >= d0 && price <= d1;
}

function verticalLine(ctx: ChartContext, frame: Frame, price: number): void {
  const px = frame.x(price);
  ctx.beginPath();
  ctx.moveTo(px, frame.plot.top);
  ctx.lineTo(px, frame.plot.bottom);
  ctx.stroke();
}

function polyline(ctx: ChartContext, frame: Frame, grid: Float64Array, values: Float64Array): void {
  ctx.beginPath();
  let started = false;
  for (let i = 0; i < grid.length; i++) {
    const v = values[i];
    const g = grid[i];
    if (v === undefined || g === undefined || !Number.isFinite(v)) {
      started = false;
      continue;
    }
    if (started) ctx.lineTo(frame.x(g), frame.y(v));
    else ctx.moveTo(frame.x(g), frame.y(v));
    started = true;
  }
  ctx.stroke();
}

function drawGrid(ctx: ChartContext, frame: Frame): void {
  const { plot, x, y } = frame;
  ctx.strokeStyle = THEME.grid;
  ctx.lineWidth = 1;
  ctx.setLineDash([]);
  ctx.fillStyle = THEME.label;
  ctx.font = THEME.font;

  ctx.textAlign = "center";
  ctx.textBaseline = "top";
  for (const tick of x.ticks(8)) {
    verticalLine(ctx, frame, tick);
    ctx.fillText(formatTick(tick), x(tick), plot.bottom + 8);
  }
  ctx.textAlign = "right";
  ctx.textBaseline = "middle";
  for (const tick of y.ticks(6)) {
    const py = y(tick);
    ctx.beginPath();
    ctx.moveTo(plot.left, py);
    ctx.lineTo(plot.right, py);
    ctx.stroke();
    ctx.fillText(formatMoney(tick, { sign: false, cents: false }), plot.left - 8, py);
  }
}

function drawZero(ctx: ChartContext, frame: Frame): void {
  const py = frame.y(0);
  ctx.strokeStyle = THEME.zero;
  ctx.lineWidth = 1;
  ctx.setLineDash([]);
  ctx.beginPath();
  ctx.moveTo(frame.plot.left, py);
  ctx.lineTo(frame.plot.right, py);
  ctx.stroke();
}

export function drawDistribution(ctx: ChartContext, frame: Frame, model: ChartModel): void {
  const density = model.density;
  if (!density) return;
  const peak = extent(density, [0, 0])[1];
  if (!(peak > 0)) return;
  const { plot, x } = frame;
  const height = (plot.bottom - plot.top) * DENSITY_HEIGHT;
  ctx.fillStyle = THEME.distribution;
  ctx.beginPath();
  ctx.moveTo(x(model.grid[0] ?? 0), plot.bottom);
  for (let i = 0; i < model.grid.length; i++) {
    const d = density[i] ?? 0;
    const value = Number.isFinite(d) && d > 0 ? d : 0;
    ctx.lineTo(x(model.grid[i] ?? 0), plot.bottom - (value / peak) * height);
  }
  ctx.lineTo(x(model.grid[model.grid.length - 1] ?? 0), plot.bottom);
  ctx.closePath();
  ctx.fill();
}

function drawExpectedMove(ctx: ChartContext, frame: Frame, model: ChartModel): void {
  const move = model.expectedMove;
  if (move === undefined || !Number.isFinite(move) || move <= 0) return;
  const { plot, x } = frame;
  const left = Math.max(plot.left, Math.min(plot.right, x(model.spot - move)));
  const right = Math.max(plot.left, Math.min(plot.right, x(model.spot + move)));
  if (!(right > left)) return;
  ctx.fillStyle = THEME.expectedMove;
  ctx.fillRect(left, plot.top, right - left, plot.bottom - plot.top);
}

export function drawPercentiles(ctx: ChartContext, frame: Frame, model: ChartModel): void {
  const lines = model.percentiles;
  if (!lines) return;
  ctx.strokeStyle = THEME.percentile;
  ctx.lineWidth = 1;
  ctx.setLineDash([4, 4]);
  for (const price of [lines.low, lines.high]) {
    if (inside(frame, price)) verticalLine(ctx, frame, price);
  }
  ctx.setLineDash([]);
}

function drawSpot(ctx: ChartContext, frame: Frame, model: ChartModel): void {
  if (!inside(frame, model.spot)) return;
  ctx.strokeStyle = THEME.spot;
  ctx.lineWidth = 1;
  ctx.setLineDash([]);
  verticalLine(ctx, frame, model.spot);
}

/** The IV band: the area between the horizon curves at its two edges. */
export function drawBand(ctx: ChartContext, frame: Frame, model: ChartModel): void {
  const band = model.band;
  if (!band) return;
  const n = Math.min(model.grid.length, band.low.length, band.high.length);
  if (n === 0) return;
  const { x, y } = frame;
  ctx.fillStyle = THEME.band;
  ctx.beginPath();
  for (let i = 0; i < n; i++) {
    const px = x(model.grid[i] ?? 0);
    const py = y(finiteOr(band.high[i], 0));
    if (i === 0) ctx.moveTo(px, py);
    else ctx.lineTo(px, py);
  }
  for (let i = n - 1; i >= 0; i--) {
    ctx.lineTo(x(model.grid[i] ?? 0), y(finiteOr(band.low[i], 0)));
  }
  ctx.closePath();
  ctx.fill();
}

/** The what-if's ghost: the compared position's horizon curve, in grey. */
export function drawGhost(ctx: ChartContext, frame: Frame, model: ChartModel): void {
  const ghost = model.ghost;
  if (!ghost) return;
  ctx.strokeStyle = THEME.ghost;
  ctx.lineWidth = 2;
  ctx.setLineDash([]);
  polyline(ctx, frame, ghost.grid, ghost.values);
}

/** An explorer candidate: the position's horizon curve after it, in green. */
export function drawCandidate(ctx: ChartContext, frame: Frame, model: ChartModel): void {
  const candidate = model.candidate;
  if (!candidate) return;
  ctx.strokeStyle = THEME.candidate;
  ctx.lineWidth = 2;
  ctx.setLineDash([]);
  polyline(ctx, frame, candidate.grid, candidate.values);
}

function finiteOr(value: number | undefined, fallback: number): number {
  return value !== undefined && Number.isFinite(value) ? value : fallback;
}

function drawCurve(
  ctx: ChartContext,
  frame: Frame,
  model: ChartModel,
  values: Float64Array,
  colour: string,
  dash: number[],
): void {
  ctx.strokeStyle = colour;
  ctx.lineWidth = 2;
  ctx.setLineDash(dash);
  polyline(ctx, frame, model.grid, values);
  ctx.setLineDash([]);
}

/** Where a stretch of the today curve lies against the target and limit. */
export type Zone = "profit" | "between" | "loss";

/** A stretch of a curve inside one zone, as (price, profit and loss) points. */
export interface Stretch {
  zone: Zone;
  points: [number, number][];
}

function zoneOf(value: number, exits: Exits): Zone {
  if (exits.target !== null && value > exits.target) return "profit";
  if (exits.limit !== null && value < exits.limit) return "loss";
  return "between";
}

/**
 * A curve cut where it crosses the target and the limit: beyond the target
 * it is `profit`, beyond the limit `loss`. Each crossing is found by
 * interpolating between the two grid points either side of it, and is the
 * last point of one stretch and the first of the next, so the stretches
 * join. A point that is not a number ends a stretch.
 */
export function stretches(grid: Float64Array, values: Float64Array, exits: Exits): Stretch[] {
  const levels = [exits.target, exits.limit].filter((l): l is number => l !== null);
  const out: Stretch[] = [];
  let current: Stretch | null = null;
  let before: [number, number] | null = null;
  for (let i = 0; i < grid.length; i++) {
    const g = grid[i];
    const v = values[i];
    if (g === undefined || v === undefined || !Number.isFinite(v)) {
      current = null;
      before = null;
      continue;
    }
    if (before && current) {
      const [g0, v0] = before;
      // Where the segment from the last point meets each level, in order.
      const cuts = levels
        .filter((level) => (v0 - level) * (v - level) < 0)
        .map((level) => (level - v0) / (v - v0))
        .sort((a, b) => a - b);
      for (let c = 0; c < cuts.length; c++) {
        const t = cuts[c] ?? 0;
        const next = cuts[c + 1] ?? 1;
        const at: [number, number] = [g0 + t * (g - g0), v0 + t * (v - v0)];
        current.points.push(at);
        // The zone past this cut is the one halfway to the next.
        const half = (t + next) / 2;
        current = { zone: zoneOf(v0 + half * (v - v0), exits), points: [at] };
        out.push(current);
      }
      const zone = zoneOf(v, exits);
      if (zone !== current.zone) {
        // Left a level it was exactly on: the point belongs to both.
        const [last] = current.points.slice(-1);
        current = { zone, points: last ? [last] : [] };
        out.push(current);
      }
      current.points.push([g, v]);
    } else {
      current = { zone: zoneOf(v, exits), points: [[g, v]] };
      out.push(current);
    }
    before = [g, v];
  }
  return out.filter((s) => s.points.length > 1);
}

const ZONE_COLOUR: Record<Zone, string> = {
  profit: THEME.profit,
  between: THEME.evaluated,
  loss: THEME.loss,
};

/**
 * The today curve. With a target or a limit set it takes the profit colour
 * beyond the target and the loss colour beyond the limit, changing exactly
 * where it crosses each.
 */
function drawEvaluated(ctx: ChartContext, frame: Frame, model: ChartModel): void {
  const exits = model.exits;
  if (!exits || (exits.target === null && exits.limit === null)) {
    drawCurve(ctx, frame, model, model.evaluated, THEME.evaluated, [6, 4]);
    return;
  }
  ctx.lineWidth = 2;
  ctx.setLineDash([6, 4]);
  for (const stretch of stretches(model.grid, model.evaluated, exits)) {
    ctx.strokeStyle = ZONE_COLOUR[stretch.zone];
    ctx.beginPath();
    stretch.points.forEach(([price, value], i) => {
      if (i === 0) ctx.moveTo(frame.x(price), frame.y(value));
      else ctx.lineTo(frame.x(price), frame.y(value));
    });
    ctx.stroke();
  }
  ctx.setLineDash([]);
}

/** Which exit line a level is. */
export type ExitLine = "target" | "limit";

/** The exit lines on the chart: each one's level and where it is drawn. */
export function exitLines(model: ChartModel, frame: Frame): { line: ExitLine; level: number; y: number }[] {
  const [low, high] = frame.y.domain;
  return (["target", "limit"] as const).flatMap((line) => {
    const level = model.exits?.[line] ?? null;
    if (level === null || !Number.isFinite(level) || level < low || level > high) return [];
    return [{ line, level, y: frame.y(level) }];
  });
}

/** The target and the limit: a line each across the chart, named at its right end. */
function drawExits(ctx: ChartContext, frame: Frame, model: ChartModel): void {
  const { plot } = frame;
  for (const { line, level, y } of exitLines(model, frame)) {
    const colour = line === "target" ? THEME.profit : THEME.loss;
    ctx.strokeStyle = colour;
    ctx.lineWidth = 1;
    ctx.setLineDash([2, 3]);
    ctx.beginPath();
    ctx.moveTo(plot.left, y);
    ctx.lineTo(plot.right, y);
    ctx.stroke();
    ctx.setLineDash([]);
    ctx.fillStyle = colour;
    ctx.font = THEME.font;
    ctx.textAlign = "right";
    ctx.textBaseline = "bottom";
    const name = line === "target" ? "Target" : "Limit";
    ctx.fillText(`${name} ${formatMoney(level, { cents: !Number.isInteger(level) })}`, plot.right - 4, y - 3);
  }
}

/** How near a line, in pixels, a press must be to take hold of it. */
export const EXIT_GRAB = 5;

/** The exit line at a point of the chart, if the point is on one. */
export function exitAt(model: ChartModel, viewport: Viewport, px: number, py: number): ExitLine | null {
  const frame = layout(model, viewport);
  if (px < frame.plot.left || px > frame.plot.right) return null;
  let found: { line: ExitLine; gap: number } | null = null;
  for (const { line, y } of exitLines(model, frame)) {
    const gap = Math.abs(y - py);
    if (gap <= EXIT_GRAB && (!found || gap < found.gap)) found = { line, gap };
  }
  return found?.line ?? null;
}

/**
 * The level a line dragged to height `py` stands for: the dollar nearest
 * it, kept on the chart and on its own side of zero.
 */
export function exitLevelAt(model: ChartModel, viewport: Viewport, line: ExitLine, py: number): number {
  const { y } = layout(model, viewport);
  const [low, high] = y.domain;
  const dollars = Math.round(y.invert(py));
  return line === "target"
    ? Math.max(1, Math.min(dollars, Math.floor(high)))
    : Math.min(-1, Math.max(dollars, Math.ceil(low)));
}

/** The hedge plan's markers inside the chart's price range, with where each is drawn. */
export function planMarkers(model: ChartModel, frame: Frame): (PlanMarker & { x: number })[] {
  return (model.plan ?? [])
    .filter((marker) => inside(frame, marker.price))
    .map((marker) => ({ ...marker, x: frame.x(marker.price) }));
}

/** How near a plan marker, in pixels, the pointer must be to be on it. */
export const PLAN_GRAB = 5;
/** Rows the markers' labels are spread over, so neighbours do not overlap. */
const PLAN_LABEL_ROWS = 3;

/** The plan marker at a point of the chart, if the point is on one. */
export function planMarkerAt(model: ChartModel, viewport: Viewport, px: number): string | null {
  const frame = layout(model, viewport);
  let found: { key: string; gap: number } | null = null;
  for (const { key, x } of planMarkers(model, frame)) {
    const gap = Math.abs(x - px);
    if (gap <= PLAN_GRAB && (!found || gap < found.gap)) found = { key, gap };
  }
  return found?.key ?? null;
}

/**
 * The hedge plan: a vertical line at each step's price, with its trade
 * beside it. The step pointed at is drawn heavier.
 */
function drawPlan(ctx: ChartContext, frame: Frame, model: ChartModel): void {
  const { plot } = frame;
  planMarkers(model, frame).forEach((marker, index) => {
    const colour = marker.highlighted ? THEME.planHighlight : THEME.plan;
    ctx.strokeStyle = colour;
    ctx.lineWidth = marker.highlighted ? 2 : 1;
    ctx.setLineDash([4, 3]);
    verticalLine(ctx, frame, marker.price);
    ctx.setLineDash([]);
    ctx.fillStyle = colour;
    ctx.font = THEME.font;
    ctx.textBaseline = "top";
    const right = marker.x > (plot.left + plot.right) / 2;
    ctx.textAlign = right ? "right" : "left";
    ctx.fillText(
      marker.label,
      marker.x + (right ? -4 : 4),
      plot.top + 20 + 14 * (index % PLAN_LABEL_ROWS),
    );
  });
}

/** Half the width and height of a handle's diamond, in pixels. */
export const HANDLE_SIZE = 6;
/** How far apart handles at one strike are stacked. */
const HANDLE_STACK = 14;
/** How near a handle's centre, in pixels, a press must be to take hold of it. */
export const HANDLE_GRAB = 7;

/**
 * The strike handles inside the chart's price range, with where each is
 * drawn: standing on the price axis at its strike. Handles at one strike
 * are stacked upwards in the legs' order, so each can be reached.
 */
export function handleMarkers(
  model: ChartModel,
  frame: Frame,
): (StrikeHandle & { x: number; y: number })[] {
  const stacked = new Map<number, number>();
  return (model.handles ?? []).flatMap((handle) => {
    if (!inside(frame, handle.strike)) return [];
    const slot = stacked.get(handle.strike) ?? 0;
    stacked.set(handle.strike, slot + 1);
    return [
      {
        ...handle,
        x: frame.x(handle.strike),
        y: frame.plot.bottom - HANDLE_SIZE - HANDLE_STACK * slot,
      },
    ];
  });
}

/** The leg whose handle is at a point of the chart, if the point is on one. */
export function handleAt(model: ChartModel, viewport: Viewport, px: number, py: number): number | null {
  const frame = layout(model, viewport);
  let found: { leg: number; gap: number } | null = null;
  for (const { leg, x, y } of handleMarkers(model, frame)) {
    const gap = Math.max(Math.abs(x - px), Math.abs(y - py));
    if (gap <= HANDLE_GRAB && (!found || gap < found.gap)) found = { leg, gap };
  }
  return found?.leg ?? null;
}

/** The price a pointer at `px` is over, kept inside the chart's range. */
export function priceAt(model: ChartModel, viewport: Viewport, px: number): number {
  const { x, plot } = layout(model, viewport);
  return x.invert(Math.min(Math.max(px, plot.left), plot.right));
}

/** The strike handles: a diamond on the price axis for each leg, named beside it. */
function drawHandles(ctx: ChartContext, frame: Frame, model: ChartModel): void {
  const { plot } = frame;
  for (const handle of handleMarkers(model, frame)) {
    const colour = handle.held ? THEME.handleHeld : THEME.handle;
    ctx.strokeStyle = colour;
    ctx.fillStyle = handle.held ? colour : THEME.background;
    ctx.lineWidth = 1.5;
    ctx.setLineDash([]);
    ctx.beginPath();
    ctx.moveTo(handle.x, handle.y - HANDLE_SIZE);
    ctx.lineTo(handle.x + HANDLE_SIZE, handle.y);
    ctx.lineTo(handle.x, handle.y + HANDLE_SIZE);
    ctx.lineTo(handle.x - HANDLE_SIZE, handle.y);
    ctx.closePath();
    ctx.fill();
    ctx.stroke();
    ctx.fillStyle = colour;
    ctx.font = THEME.font;
    ctx.textBaseline = "middle";
    const right = handle.x > (plot.left + plot.right) / 2;
    ctx.textAlign = right ? "right" : "left";
    ctx.fillText(handle.label, handle.x + (right ? -1 : 1) * (HANDLE_SIZE + 4), handle.y);
  }
}

/** Where breakeven markers go: on the zero line, inside the chart. */
export function breakevenMarkers(model: ChartModel, frame: Frame): { x: number; y: number }[] {
  return model.breakevens
    .filter((b) => inside(frame, b))
    .map((b) => ({ x: frame.x(b), y: frame.y(0) }));
}

function drawBreakevens(ctx: ChartContext, frame: Frame, model: ChartModel): void {
  ctx.fillStyle = THEME.background;
  ctx.strokeStyle = THEME.horizon;
  ctx.lineWidth = 1.5;
  ctx.setLineDash([]);
  for (const marker of breakevenMarkers(model, frame)) {
    ctx.beginPath();
    ctx.arc(marker.x, marker.y, MARKER_RADIUS, 0, 2 * Math.PI);
    ctx.fill();
    ctx.stroke();
  }
}

function drawCrosshair(ctx: ChartContext, frame: Frame, model: ChartModel): void {
  const i = model.crosshair;
  if (i === undefined || i < 0 || i >= model.grid.length) return;
  const price = model.grid[i] ?? 0;
  const atHorizon = model.horizon[i];
  const evaluated = model.evaluated[i];
  const { plot, x, y } = frame;
  ctx.strokeStyle = THEME.crosshair;
  ctx.lineWidth = 1;
  ctx.setLineDash([2, 3]);
  verticalLine(ctx, frame, price);
  ctx.setLineDash([]);
  for (const [value, colour] of [
    [atHorizon, THEME.horizon],
    [evaluated, THEME.evaluated],
  ] as const) {
    if (value === undefined || !Number.isFinite(value)) continue;
    ctx.fillStyle = colour;
    ctx.beginPath();
    ctx.arc(x(price), y(value), MARKER_RADIUS, 0, 2 * Math.PI);
    ctx.fill();
  }
  const label = [
    formatPrice(price),
    `horizon ${formatSigned(finiteOr(atHorizon, 0))}`,
    `now ${formatSigned(finiteOr(evaluated, 0))}`,
  ].join("   ");
  ctx.fillStyle = THEME.crosshair;
  ctx.font = THEME.font;
  ctx.textBaseline = "top";
  ctx.textAlign = x(price) > (plot.left + plot.right) / 2 ? "right" : "left";
  const offset = ctx.textAlign === "right" ? -6 : 6;
  ctx.fillText(label, x(price) + offset, plot.top + 4);
}

/** Draws the whole chart. Drawing is in CSS pixels; the device pixel ratio
 *  only sets the transform. */
export function renderChart(ctx: ChartContext, model: ChartModel, viewport: Viewport): Frame {
  const frame = layout(model, viewport);
  const { plot } = frame;
  ctx.setTransform(viewport.dpr, 0, 0, viewport.dpr, 0, 0);
  ctx.clearRect(0, 0, viewport.width, viewport.height);
  ctx.fillStyle = THEME.background;
  ctx.fillRect(0, 0, viewport.width, viewport.height);

  drawGrid(ctx, frame);
  drawZero(ctx, frame);

  ctx.save();
  ctx.beginPath();
  ctx.rect(plot.left, plot.top, plot.right - plot.left, plot.bottom - plot.top);
  ctx.clip();
  drawDistribution(ctx, frame, model);
  drawExpectedMove(ctx, frame, model);
  drawPercentiles(ctx, frame, model);
  drawSpot(ctx, frame, model);
  drawGhost(ctx, frame, model);
  drawCandidate(ctx, frame, model);
  drawBand(ctx, frame, model);
  drawCurve(ctx, frame, model, model.horizon, THEME.horizon, []);
  drawEvaluated(ctx, frame, model);
  ctx.restore();

  drawExits(ctx, frame, model);
  drawPlan(ctx, frame, model);

  drawBreakevens(ctx, frame, model);
  drawHandles(ctx, frame, model);
  drawCrosshair(ctx, frame, model);
  return frame;
}
