// @vitest-environment jsdom
// Plan unit M3-13: the distribution overlay, the model comparison and the
// scoreboard, on F4 (the calendar back ratio on F3's UVXY chain).
import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { App } from "../src/App";
import type { AccountView, AnalyzeRequest, FixtureView } from "../src/bindings";
import { type Viewport, chartModel } from "../src/chart/model";
import {
  drawDistribution,
  drawPercentiles,
  layout,
  renderChart,
} from "../src/chart/render";
import type { Ipc } from "../src/ipc";
import { decodeAnalysis } from "../src/payload";
import { comparisonText, scoreboardRows } from "../src/screen/stats";
import { readBinary } from "./fixtures";
import { RecordingContext } from "./recording";

const VIEWPORT: Viewport = { width: 880, height: 560, dpr: 1 };

const UVXY: FixtureView = {
  id: "uvxy",
  fixtures: [
    { id: "test", underlying: "TEST" },
    { id: "uvxy", underlying: "UVXY" },
  ],
  underlying: "UVXY",
  spot: 23.41,
  asOf: "2026-11-27T21:00:00Z",
  asOfDate: "2026-11-27",
  presets: [{ id: "calendar_back_ratio", label: "Calendar back ratio 2:3", template: false, reason: null }],
  expiries: [],
};

const ACCOUNT: AccountView = { environment: "paper", balances: null, liveTrading: false };

const f4 = () => decodeAnalysis(readBinary("f4_analysis.bin"));
const f4L2 = () => decodeAnalysis(readBinary("f4_l2_analysis.bin"));

/** Answers L2 requests with F4 under L2, everything else with F4 under L0. */
function fakeIpc() {
  const requests: AnalyzeRequest[] = [];
  const ipc: Ipc = {
    loadFixture: async () => UVXY,
    loadAccount: async () => ACCOUNT,
    loadChain: () =>
      Promise.reject({ kind: "data", message: "no chain in these tests" }),
    analyze: async (request) => {
      requests.push(request);
      return request.model.distribution === "l2" ? f4L2() : f4();
    },
  };
  return { ipc, requests };
}

function stat(key: string): HTMLElement {
  const element = document.querySelector<HTMLElement>(`[data-stat="${key}"]`);
  if (!element) throw new Error(`no stat ${key}`);
  return element;
}

/** The x of every vertical line the percentile layer draws, left to right. */
function percentileLines(model: ReturnType<typeof chartModel>): number[] {
  const ctx = new RecordingContext();
  drawPercentiles(ctx, layout(model, VIEWPORT), model);
  return ctx.calls
    .filter((c) => c.op === "moveTo")
    .map((c) => c.args[0] as number);
}

let renders: RecordingContext[] = [];

beforeEach(() => {
  renders = [];
  HTMLCanvasElement.prototype.getContext = function () {
    const ctx = new RecordingContext();
    renders.push(ctx);
    return ctx;
  } as unknown as typeof HTMLCanvasElement.prototype.getContext;
});

afterEach(cleanup);

async function showF4() {
  const fake = fakeIpc();
  render(<App ipc={fake.ipc} fixtureId="uvxy" />);
  await waitFor(() =>
    expect(stat("pop").querySelector("dd")?.textContent).toBe("41.7%"),
  );
  return fake;
}

describe("distribution overlay, comparison and scoreboard", () => {
  test("M3-13 1: the distribution layer's draw calls for F4 equal the committed snapshot", async () => {
    const model = chartModel(f4());
    const ctx = new RecordingContext();
    const frame = layout(model, VIEWPORT);
    drawDistribution(ctx, frame, model);
    drawPercentiles(ctx, frame, model);
    await expect(ctx.text()).toMatchFileSnapshot(
      "__snapshots__/m3_13_f4_distribution_draw_calls.txt",
    );

    // The full chart draws exactly those layers, in that order.
    const full = new RecordingContext();
    renderChart(full, model, VIEWPORT);
    const one = new RecordingContext();
    drawDistribution(one, frame, model);
    const two = new RecordingContext();
    drawPercentiles(two, frame, model);
    expect(full.text()).toContain(one.text());
    expect(full.text()).toContain(two.text());
  });

  test("M3-13 2: the comparison row shows one probability per model, each labelled", async () => {
    const { view } = f4();
    // Five since M11-09 added L3 and L4; UVXY is a volatility ETP, so it
    // has an L4.
    expect(view.comparison.map((m) => m.key)).toEqual(["l0", "l1", "l2", "l3", "l4"]);
    expect(view.comparison.every((m) => m.pop !== null)).toBe(true);

    await showF4();
    const row = stat("popByModel");
    expect(row.querySelector("dt")?.textContent).toBe("POP by model");
    const text = row.querySelector("dd")?.textContent ?? "";
    expect(text).toBe(comparisonText(view));
    expect(text).toMatch(
      /^L0 \d+\.\d% · L1 \d+\.\d% · L2 \d+\.\d% · L3 \d+\.\d% · L4 \d+\.\d%$/,
    );
    // L0's matches the headline POP under L0.
    expect(text.startsWith("L0 41.7%")).toBe(true);

    // A model that cannot be built here shows a dash and is not offered.
    const missing = {
      ...view,
      comparison: view.comparison.map((m) =>
        m.key === "l2" ? { ...m, pop: null, reason: "no_history" } : m,
      ),
    };
    expect(comparisonText(missing)).toMatch(/ · L2 — · L3 /);
  });

  test("M3-13 3: L0's ±1σ lines sit at 17.94 and 28.98 on F3 and move when the model changes", async () => {
    const l0 = f4();
    expect(l0.view.assumptions.distribution).toBe("L0 lognormal");
    expect(l0.view.percentiles.low.toFixed(2)).toBe("17.94");
    expect(l0.view.percentiles.high.toFixed(2)).toBe("28.98");
    const model = chartModel(l0);
    const frame = layout(model, VIEWPORT);
    expect(percentileLines(model)).toEqual([
      frame.x(l0.view.percentiles.low),
      frame.x(l0.view.percentiles.high),
    ]);

    const l2 = f4L2();
    expect(l2.view.assumptions.distribution).toBe("L2 historical");
    const moved = percentileLines(chartModel(l2));
    expect(moved).toHaveLength(2);
    expect(moved).not.toEqual(percentileLines(model));

    // Choosing L2 on screen asks for it, and the chart redraws its lines.
    const { requests } = await showF4();
    expect(requests.at(-1)?.model.distribution).toBe("l0");
    fireEvent.change(screen.getByLabelText("Distribution"), {
      target: { value: "l2" },
    });
    await waitFor(() => expect(requests.at(-1)?.model.distribution).toBe("l2"));
    await waitFor(() =>
      expect(stat("percentiles").querySelector("dd")?.textContent).toBe(
        `${l2.view.percentiles.low.toFixed(2)} – ${l2.view.percentiles.high.toFixed(2)}`,
      ),
    );
  });

  test("M3-13 4: the scoreboard lists models by CRPS; implied-based ones are scored from 2024", async () => {
    const { view } = f4();
    const rows = scoreboardRows(view);
    expect(rows.map((r) => r.crps)).toEqual(
      [...rows.map((r) => r.crps)].sort((a, b) => a - b),
    );

    await showF4();
    const table = screen.getByRole("table", { name: "Scoreboard" });
    const shown = within(table)
      .getAllByRole("row")
      .slice(1)
      .map((r) => r.querySelector("th")?.textContent ?? "");
    expect(shown.map((t) => t.split(" scored")[0])).toEqual(
      rows.map((r) => r.label),
    );
    for (const text of shown) {
      // L1 and, since M11-09, L3: the models read from option prices.
      expect(text.includes("scored from 2024")).toBe(
        text.startsWith("L1") || text.startsWith("L3"),
      );
    }
  });
});
