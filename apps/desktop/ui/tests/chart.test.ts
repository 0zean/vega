import { describe, expect, test } from "vitest";
import { type ChartModel, type Viewport, chartModel } from "../src/chart/model";
import { breakevenMarkers, hitTest, layout, renderChart, sizeCanvas } from "../src/chart/render";
import { linearScale } from "../src/chart/scale";
import { decodeAnalysis } from "../src/payload";
import { readBinary } from "./fixtures";
import { RecordingContext } from "./recording";

const VIEWPORT: Viewport = { width: 880, height: 560, dpr: 1 };

function f1(crosshair?: number): ChartModel {
  return chartModel(decodeAnalysis(readBinary("f1_analysis.bin")), crosshair);
}

function draw(model: ChartModel, viewport: Viewport = VIEWPORT): RecordingContext {
  const ctx = new RecordingContext();
  renderChart(ctx, model, viewport);
  return ctx;
}

describe("chart", () => {
  test("M0-16 1: x scale maps 25 to 190 and inverts 190 to 25 exactly", () => {
    const x = linearScale([10, 50], [40, 440]);
    expect(x(25)).toBe(190);
    expect(x.invert(190)).toBe(25);
    expect(x(10)).toBe(40);
    expect(x(50)).toBe(440);
  });

  test("M0-16 2: y scale maps 0 to 200 exactly", () => {
    const y = linearScale([-500, 1000], [280, 40]);
    expect(y(0)).toBe(200);
    expect(y(-500)).toBe(280);
    expect(y(1000)).toBe(40);
  });

  test("M0-16 3: F1 draws the committed call list", async () => {
    const text = draw(f1()).text();
    await expect(text).toMatchFileSnapshot("__snapshots__/m0_16_f1_draw_calls.txt");
  });

  test("M0-16 4: breakeven markers sit on the zero line at 93.50 and 106.50", () => {
    const model = f1();
    const ctx = draw(model);
    const frame = layout(model, VIEWPORT);
    const expected = [93.5, 106.5].map((b) => ({ x: frame.x(b), y: frame.y(0) }));
    expect(breakevenMarkers(model, frame)).toEqual(expected);
    const arcs = ctx.calls.filter((c) => c.op === "arc").map((c) => ({ x: c.args[0], y: c.args[1] }));
    expect(arcs).toEqual(expected);
  });

  test("M0-16 5: hit test at spot returns spot's grid index and both curves there", () => {
    const model = f1();
    const frame = layout(model, VIEWPORT);
    const hit = hitTest(model, VIEWPORT, frame.x(100));
    const index = model.grid.indexOf(100);
    expect(index).toBeGreaterThan(0);
    expect(hit).toEqual({
      index,
      spot: 100,
      horizon: model.horizon[index],
      evaluated: model.evaluated[index],
    });
    // F1 at spot: +150 at expiry, about +47.94 today.
    expect(hit?.horizon).toBeCloseTo(150, 9);
    expect(hit?.evaluated).toBeCloseTo(47.9424, 4);
  });

  test("M0-16 6: device pixel ratio 2 doubles the backing store, not the drawing", () => {
    const canvas = { width: 0, height: 0, style: { width: "", height: "" } };
    sizeCanvas(canvas, { ...VIEWPORT, dpr: 2 });
    expect([canvas.width, canvas.height]).toEqual([1760, 1120]);
    expect([canvas.style.width, canvas.style.height]).toEqual(["880px", "560px"]);

    const one = draw(f1(), VIEWPORT).calls;
    const two = draw(f1(), { ...VIEWPORT, dpr: 2 }).calls;
    expect(one[0]).toEqual({ op: "setTransform", args: [1, 0, 0, 1, 0, 0] });
    expect(two[0]).toEqual({ op: "setTransform", args: [2, 0, 0, 2, 0, 0] });
    expect(two.slice(1)).toEqual(one.slice(1));
  });

  test("M0-16 7: 200 seeded synthetic analyses draw only finite numbers", () => {
    const random = mulberry32(20261127);
    for (let i = 0; i < 200; i++) {
      const model = synthetic(random, i);
      const viewport = { width: 200 + random() * 1200, height: 150 + random() * 800, dpr: 1 + (i % 3) };
      const numbers = draw(model, viewport).numbers();
      const bad = numbers.filter((n) => !Number.isFinite(n));
      expect(bad, `case ${i}`).toEqual([]);
    }
  });

  test("M0-16 the crosshair draws a line, two dots and a label", () => {
    const model = f1();
    const index = model.grid.indexOf(100);
    const calls = draw(f1(index)).calls;
    const plain = draw(model).calls;
    const extra = calls.slice(plain.length);
    expect(extra.filter((c) => c.op === "arc")).toHaveLength(2);
    expect(extra.find((c) => c.op === "fillText")?.args[0]).toBe(
      "100.00   horizon +150.00   now +47.94",
    );
  });
});

function mulberry32(seed: number): () => number {
  let a = seed >>> 0;
  return () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = a;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

/**
 * A random but plausible analysis: payoffs built from random calls, puts
 * and shares (so some are unbounded), sometimes flat, sometimes with a band,
 * a missing expected move or breakevens off the chart.
 */
function synthetic(random: () => number, i: number): ChartModel {
  const spot = 1 + random() * 500;
  const width = 0.05 + random() * 1.5;
  const points = 3 + Math.floor(random() * 400);
  const grid = Float64Array.from({ length: points }, (_, k) =>
    spot * Math.exp(width * (2 * k / (points - 1) - 1)),
  );
  const legs = Array.from({ length: 1 + Math.floor(random() * 6) }, () => ({
    kind: Math.floor(random() * 3),
    strike: spot * (0.5 + random()),
    size: Math.round((random() - 0.5) * 20) * 100,
  }));
  const cost = (random() - 0.5) * spot * 100;
  const flat = i % 17 === 0;
  const payoff = (s: number) =>
    flat
      ? 0
      : legs.reduce(
          (sum, leg) =>
            sum +
            leg.size *
              (leg.kind === 0
                ? Math.max(s - leg.strike, 0)
                : leg.kind === 1
                  ? Math.max(leg.strike - s, 0)
                  : s),
          -cost,
        );
  const horizon = Float64Array.from(grid, payoff);
  const evaluated = Float64Array.from(grid, (s) => payoff(s) * (0.5 + random() * 0.5));
  const density = Float64Array.from(grid, (s) => (i % 5 === 0 ? 0 : Math.exp(-((Math.log(s / spot) / width) ** 2))));
  const band =
    i % 4 === 0
      ? {
          low: Float64Array.from(horizon, (v) => v - random() * 100),
          high: Float64Array.from(horizon, (v) => v + random() * 100),
        }
      : undefined;
  return {
    grid,
    horizon,
    evaluated,
    density,
    spot,
    breakevens: [spot * (0.3 + random()), spot * (0.8 + random() * 2)],
    percentiles: { low: spot * 0.9, median: spot, high: spot * 1.1 },
    expectedMove: i % 3 === 0 ? undefined : spot * random() * 0.3,
    band,
    crosshair: i % 2 === 0 ? Math.floor(random() * points) : undefined,
  };
}
