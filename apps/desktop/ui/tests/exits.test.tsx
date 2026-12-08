// @vitest-environment jsdom
// Plan unit M10-08: the target and stop lines. Check numbers refer to
// docs/PLAN.md. The managed figures are the shell's own, generated through
// its `statistics` command into fixtures/ipc/; the engine's and the
// journal's halves of checks 4, 7 and 8 are the Rust tests of the same name.
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { App, defaultTarget } from "../src/App";
import type {
  AccountView,
  AnalyzeRequest,
  ChainView,
  FixtureView,
  HedgeRequest,
  HedgeView,
  PositionView,
  StatisticsRequest,
  StatisticsView,
} from "../src/bindings";
import { STAT_DEFINITIONS } from "../src/bindings";
import { chartModel, type Viewport } from "../src/chart/model";
import { exitAt, exitLevelAt, exitLines, layout, renderChart, stretches } from "../src/chart/render";
import type { Ipc, TradingIpc } from "../src/ipc";
import { decodeAnalysis } from "../src/payload";
import { LIMIT_BELOW_ZERO, TARGET_ABOVE_ZERO } from "../src/screen/StatsColumn";
import { readBinary, readJson } from "./fixtures";
import { RecordingContext } from "./recording";

const F1_MANAGED = readJson<StatisticsView>("f1_managed_statistics.json");
const F2_STATS = readJson<StatisticsView>("f2_statistics.json");
const F2_TARGET_STATS = readJson<StatisticsView>("f2_target_statistics.json");
const F4_HEDGE = readJson<HedgeView>("f4_hedge.json");
const UVXY: ChainView = { ...readJson<ChainView>("chain.json"), nonstandard: [] };

/** The chart's size where nothing measures it, as in these tests. */
const VIEWPORT: Viewport = { width: 880, height: 520, dpr: 1 };

const FIXTURE: FixtureView = {
  id: "test",
  fixtures: [{ id: "test", underlying: "TEST" }],
  underlying: "TEST",
  spot: 100,
  asOf: "2026-11-18T21:00:00Z",
  asOfDate: "2026-11-18",
  presets: [
    { id: "iron_condor", label: "Iron condor", template: false, reason: null },
    { id: "straddle", label: "Long straddle", template: false, reason: null },
  ],
  expiries: [],
};

const ACCOUNT: AccountView = { environment: "paper", balances: null, liveTrading: false };

const DEC_25 = "UVXY261218C00025000";
const JAN_30 = "UVXY270115C00030000";

/** F4 held, with a target of $60 and a limit of a $90 loss kept with it. */
const HELD: PositionView = {
  id: 1,
  underlying: "UVXY",
  origin: "order",
  open: true,
  legs: [
    {
      symbol: DEC_25,
      leg: { quantity: -2, expiry: "2026-12-18", strike: 25, right: "call" },
      entry: "1.62",
      cost: "-324",
      mark: "1.2",
      markProblem: null,
      unrealised: "84",
    },
    {
      symbol: JAN_30,
      leg: { quantity: 3, expiry: "2027-01-15", strike: 30, right: "call" },
      entry: "1.46",
      cost: "438",
      mark: "1.6",
      markProblem: null,
      unrealised: "42",
    },
  ],
  cost: "114",
  realised: "0",
  unrealised: "126",
  missing: [],
  problem: null,
  marksAsOf: "15:59:30 ET",
  target: 60,
  limit: -90,
};

const f1 = () => decodeAnalysis(readBinary("f1_analysis.bin"));
const f2 = () => decodeAnalysis(readBinary("f2_analysis.bin"));
const f4 = () => decodeAnalysis(readBinary("f4_analysis.bin"));

function presetOf(request: AnalyzeRequest): string {
  return request.source.kind === "fixture" ? request.source.preset : "";
}

/**
 * A shell on the `test` fixture: F1 or F2 by preset, their statistics as
 * the shell generated them (F1's with its target of $75 and limit of −$150).
 * With `held` it also has that position, on UVXY's chain.
 */
function fakeIpc(held?: PositionView, hedge: HedgeView = F4_HEDGE) {
  const asked: StatisticsRequest[] = [];
  const kept: [number, number | null, number | null][] = [];
  const hedges: HedgeRequest[] = [];
  const refuse = async (): Promise<never> => {
    throw new Error("not part of these tests");
  };
  const trading: TradingIpc = {
    ticket: refuse,
    reviewOrder: refuse,
    submitOrder: refuse,
    cancelOrder: async () => {},
    orderStatus: refuse,
    openOrders: async () => ({ orders: [], journalProblem: null, fills: 0 }),
    resolveOrder: refuse,
    enableLiveTrading: async () => {},
    positions: async () => ({ positions: held ? [held] : [], ungrouped: [], journalProblem: null }),
    setPositionExits: async (id, target, limit) => {
      kept.push([id, target, limit]);
      return {
        positions: held ? [{ ...held, target, limit }] : [],
        ungrouped: [],
        journalProblem: null,
      };
    },
  };
  const ipc: Ipc = {
    loadFixture: async () => FIXTURE,
    loadAccount: async () => ACCOUNT,
    loadChain: held
      ? async () => UVXY
      : () => Promise.reject({ kind: "data", message: "no chain in these tests" }),
    analyze: async (request) => {
      if (request.source.kind === "live") return decodeAnalysis(readBinary("live_f4_analysis.bin"));
      return presetOf(request) === "straddle" ? f2() : f1();
    },
    statistics: async (request) => {
      asked.push(request);
      if (presetOf(request.analysis) !== "straddle") return F1_MANAGED;
      return request.target === null ? F2_STATS : F2_TARGET_STATS;
    },
    ...(held
      ? {
          hedge: async (request: HedgeRequest) => {
            hedges.push(request);
            return hedge;
          },
          trading,
        }
      : {}),
  };
  return { ipc, asked, kept, hedges };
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

function chart(): HTMLCanvasElement {
  const canvas = document.querySelector<HTMLCanvasElement>("canvas[data-target]");
  if (!canvas) throw new Error("no chart");
  return canvas;
}

/** The labels the chart last drew. */
function labels(): string[] {
  return (renders.at(-1)?.calls ?? [])
    .filter((c) => c.op === "fillText")
    .map((c) => String(c.args[0]));
}

function stat(key: string): HTMLElement | null {
  return document.querySelector<HTMLElement>(`[data-stat="${key}"]`);
}

const value = (key: string) => stat(key)?.querySelector("dd")?.textContent ?? "";
const detail = (key: string) => stat(key)?.querySelector("dd.detail")?.textContent ?? "";

const box = (name: "Profit target" | "Loss limit") =>
  screen.getByLabelText(name) as HTMLInputElement;

function enter(name: "Profit target" | "Loss limit", text: string): void {
  fireEvent.change(box(name), { target: { value: text } });
  fireEvent.blur(box(name));
}

/** The App on F1, once its chart has the default target. */
async function onF1() {
  const fake = fakeIpc();
  render(<App ipc={fake.ipc} />);
  await waitFor(() => expect(chart().dataset.target).toBe("75"));
  await waitFor(() => expect(fake.asked.length).toBe(1));
  return fake;
}

describe("target and stop lines", () => {
  test("M10-08 1: F1 opens with the target line at half max profit and no limit line", async () => {
    expect(defaultTarget(f1().view)).toBe(75);
    const fake = await onF1();
    expect(chart().dataset.limit).toBe("");
    expect(box("Profit target").value).toBe("75");
    expect(box("Loss limit").value).toBe("");
    // One line is drawn, and named.
    await waitFor(() => expect(labels().filter((l) => l.startsWith("Target"))).toEqual(["Target +$75"]));
    expect(labels().some((l) => l.startsWith("Limit"))).toBe(false);
    const model = chartModel(f1(), undefined, undefined, undefined, { target: 75, limit: null });
    const frame = layout(model, VIEWPORT);
    expect(exitLines(model, frame)).toEqual([{ line: "target", level: 75, y: frame.y(75) }]);
    expect(fake.asked[0]?.limit).toBeNull();
  });

  test("M10-08 2: on F4 the today curve changes colour exactly where it crosses each line", async () => {
    const exits = { target: 200, limit: -75 };
    const model = chartModel(f4(), undefined, undefined, undefined, exits);
    const { grid, evaluated } = model;
    const cut = stretches(grid, evaluated, exits);

    // The crossings, found here on their own: between two grid points
    // either side of a level, at the price a straight line between them
    // reaches it.
    const crossings: [number, number][] = [];
    for (let i = 1; i < grid.length; i++) {
      const [g0, g1, v0, v1] = [grid[i - 1]!, grid[i]!, evaluated[i - 1]!, evaluated[i]!];
      for (const level of [exits.target, exits.limit]) {
        if ((v0 - level) * (v1 - level) < 0) {
          crossings.push([g0 + ((level - v0) / (v1 - v0)) * (g1 - g0), level]);
        }
      }
    }
    crossings.sort((a, b) => a[0] - b[0]);
    // F4 crosses both: the limit on the way down and back, the target on the way up.
    expect(crossings.some(([, level]) => level === 200)).toBe(true);
    expect(crossings.some(([, level]) => level === -75)).toBe(true);

    // Each stretch ends on a crossing and the next starts on the same point.
    expect(cut.length).toBe(crossings.length + 1);
    cut.slice(0, -1).forEach((stretch, i) => {
      const [price, level] = crossings[i]!;
      const end = stretch.points.at(-1)!;
      expect(end[0]).toBeCloseTo(price, 12);
      expect(end[1]).toBeCloseTo(level, 9);
      expect(cut[i + 1]!.points[0]).toEqual(end);
      expect(cut[i + 1]!.zone).not.toBe(stretch.zone);
    });
    // Inside a stretch every point is on its side of the lines.
    for (const { zone, points } of cut) {
      for (const [, v] of points.slice(1, -1)) {
        expect(zone).toBe(v > 200 ? "profit" : v < -75 ? "loss" : "between");
      }
    }
    // Nothing of the curve is lost: every grid point is in a stretch.
    const drawn = new Set(cut.flatMap((s) => s.points.map(([g]) => g)));
    for (const g of grid) expect(drawn.has(g)).toBe(true);

    const ctx = new RecordingContext();
    renderChart(ctx, model, { width: 880, height: 560, dpr: 1 });
    await expect(ctx.text()).toMatchFileSnapshot("__snapshots__/m10_08_f4_exits_draw_calls.txt");
  });

  test("M10-08 3: setting the target asks for statistics with it and the panel shows P(target)", async () => {
    const fake = await onF1();
    // The default is asked for as a typed one would be.
    expect(fake.asked[0]?.target).toBe(75);
    await waitFor(() => expect(value("target")).toBe("89.3%"));
    expect(detail("target")).toBe("reaching +$75.00 at a daily close");

    enter("Profit target", "60");
    await waitFor(() => expect(fake.asked.at(-1)?.target).toBe(60));
    expect(chart().dataset.target).toBe("60");
    expect(fake.asked.at(-1)).toEqual({ ...fake.asked[0], target: 60 });

    // F2's profit is unlimited: no default, no line, and a dollar target.
    expect(defaultTarget(f2().view)).toBeNull();
    fireEvent.change(screen.getByLabelText("Template"), { target: { value: "straddle" } });
    await waitFor(() => expect(value("p50")).toBe("Set a target"));
    expect(chart().dataset.target).toBe("");
    expect(box("Profit target").value).toBe("");
    expect(fake.asked.at(-1)?.target).toBeNull();
    enter("Profit target", "200");
    await waitFor(() => expect(fake.asked.at(-1)?.target).toBe(200));
    await waitFor(() => expect(value("target")).toBe("12.6%"));
    expect(chart().dataset.target).toBe("200");
  });

  test("M10-08 4: with a target and a limit the panel shows the managed P50 and its median days", async () => {
    const fake = await onF1();
    // No limit, no managed figure.
    expect(stat("managed")).toBeNull();

    enter("Loss limit", "-150");
    await waitFor(() => expect(fake.asked.at(-1)?.limit).toBe(-150));
    expect(fake.asked.at(-1)).toEqual({ ...fake.asked[0], target: 75, limit: -150 });
    await waitFor(() => expect(value("managed")).toBe("86.7%"));
    expect(detail("managed")).toBe(
      "reaching +$75.00 before −$150.00 or the horizon · median 10 days",
    );
    expect(STAT_DEFINITIONS.managed).toBeTruthy();
    expect(chart().dataset.limit).toBe("-150");
    await waitFor(() => expect(labels()).toContain("Limit −$150"));

    // The limit taken away, the figure goes with it.
    enter("Loss limit", "");
    await waitFor(() => expect(stat("managed")).toBeNull());
    expect(fake.asked.at(-1)?.limit).toBeNull();
  });

  test("M10-08 5: a target at or below zero and a limit at or above zero are refused in the field", async () => {
    const fake = await onF1();
    for (const text of ["0", "-20"]) {
      enter("Profit target", text);
      expect(within(stat("target")!).getByRole("alert").textContent).toBe(TARGET_ABOVE_ZERO);
      expect(box("Profit target").getAttribute("aria-invalid")).toBe("true");
    }
    for (const text of ["0", "150"]) {
      enter("Loss limit", text);
      expect(
        within(stat("target")!)
          .getAllByRole("alert")
          .map((a) => a.textContent),
      ).toContain(LIMIT_BELOW_ZERO);
      expect(box("Loss limit").getAttribute("aria-invalid")).toBe("true");
    }
    await act(async () => {});
    // Nothing was set and nothing asked for.
    expect(fake.asked.length).toBe(1);
    expect(chart().dataset.target).toBe("75");
    expect(chart().dataset.limit).toBe("");

    // Put right, each is taken.
    enter("Profit target", "80");
    enter("Loss limit", "-150");
    await waitFor(() => expect(fake.asked.at(-1)).toMatchObject({ target: 80, limit: -150 }));
    expect(within(stat("target")!).queryByRole("alert")).toBeNull();
  });

  test("M10-08 6: dragging a line sets its value to the dollar and asks as typing does", async () => {
    const dragged = await onF1();
    const model = chartModel(f1(), undefined, undefined, undefined, { target: 75, limit: null });
    const frame = layout(model, VIEWPORT);
    const from = frame.y(75);
    // Let go a little off a whole dollar: the line lands on $100.
    const to = frame.y(100.3);
    expect(exitAt(model, VIEWPORT, 400, from + 3)).toBe("target");
    expect(exitAt(model, VIEWPORT, 400, from + 12)).toBeNull();
    expect(exitLevelAt(model, VIEWPORT, "target", to)).toBe(100);

    fireEvent.mouseDown(chart(), { clientX: 400, clientY: from + 3 });
    fireEvent.mouseMove(chart(), { clientX: 410, clientY: to });
    // The line follows the pointer; nothing is asked until it is let go.
    expect(chart().dataset.target).toBe("100");
    expect(dragged.asked.length).toBe(1);
    fireEvent.mouseUp(chart(), { clientX: 410, clientY: to });
    await waitFor(() => expect(dragged.asked.length).toBe(2));
    expect(box("Profit target").value).toBe("100");
    expect(chart().dataset.target).toBe("100");

    cleanup();
    const typed = await onF1();
    enter("Profit target", "100");
    await waitFor(() => expect(typed.asked.length).toBe(2));
    expect(dragged.asked[1]).toEqual(typed.asked[1]);
    expect(typed.asked[1]?.target).toBe(100);

    // A line cannot be dragged across zero or off the chart.
    const [low, high] = frame.y.domain;
    expect(exitLevelAt(model, VIEWPORT, "target", frame.y(-40))).toBe(1);
    expect(exitLevelAt(model, VIEWPORT, "target", 0)).toBe(Math.floor(high));
    expect(exitLevelAt(model, VIEWPORT, "limit", frame.y(40))).toBe(-1);
    expect(exitLevelAt(model, VIEWPORT, "limit", 5000)).toBe(Math.ceil(low));
  });

  test("M10-08 6: a drag that leaves the chart sets nothing", async () => {
    const fake = await onF1();
    const model = chartModel(f1(), undefined, undefined, undefined, { target: 75, limit: null });
    const frame = layout(model, VIEWPORT);
    fireEvent.mouseDown(chart(), { clientX: 400, clientY: frame.y(75) });
    fireEvent.mouseMove(chart(), { clientX: 400, clientY: frame.y(120) });
    expect(chart().dataset.target).toBe("120");
    fireEvent.mouseLeave(chart());
    await act(async () => {});
    expect(chart().dataset.target).toBe("75");
    expect(fake.asked.length).toBe(1);
  });

  test("M10-08 7: a held position loads with its target and limit, and what is set is saved with it", async () => {
    const fake = fakeIpc(HELD);
    render(<App ipc={fake.ipc} />);
    fireEvent.click(await screen.findByRole("button", { name: "Positions" }));
    const row = await waitFor(() => {
      const found = document.querySelector<HTMLElement>('.open-positions [data-position="1"]');
      if (!found) throw new Error("the position is not listed");
      return found;
    });
    fireEvent.click(within(row).getByRole("button", { name: "Analyse" }));

    await waitFor(() => expect(chart().dataset.target).toBe("60"));
    expect(chart().dataset.limit).toBe("-90");
    expect(box("Profit target").value).toBe("60");
    expect(box("Loss limit").value).toBe("-90");
    await waitFor(() =>
      expect(fake.asked.at(-1)).toMatchObject({
        analysis: { source: { kind: "live" } },
        target: 60,
        limit: -90,
      }),
    );
    // Loading it saves nothing.
    expect(fake.kept).toEqual([]);

    enter("Profit target", "80");
    await waitFor(() => expect(fake.kept).toEqual([[1, 80, -90]]));
    enter("Loss limit", "");
    await waitFor(() => expect(fake.kept.at(-1)).toEqual([1, 80, null]));
  });

  test("M10-08 7: a draft that is no position saves nothing", async () => {
    const fake = await onF1();
    enter("Profit target", "60");
    await waitFor(() => expect(fake.asked.at(-1)?.target).toBe(60));
    expect(fake.kept).toEqual([]);
  });

  test("M10-08 8: the strip is asked about the position held and says when its limit is reached", async () => {
    const fake = fakeIpc(HELD, { ...F4_HEDGE, prompts: ["stopReached"] });
    render(<App ipc={fake.ipc} />);
    fireEvent.click(await screen.findByRole("button", { name: "Positions" }));
    const row = await waitFor(() => {
      const found = document.querySelector<HTMLElement>('.open-positions [data-position="1"]');
      if (!found) throw new Error("the position is not listed");
      return found;
    });
    fireEvent.click(within(row).getByRole("button", { name: "Analyse" }));

    const strip = await screen.findByRole("region", { name: "Hedge" });
    await waitFor(() => expect(fake.hedges.at(-1)?.position).toBe(1));
    expect(within(strip).getByText("Loss limit reached")).toBeTruthy();
    expect(within(strip).queryByText("Profit target reached")).toBeNull();
  });

  test("M10-08 8: a strategy that is no position is asked about with none", async () => {
    const fake = fakeIpc(HELD);
    const ipc: Ipc = { ...fake.ipc, analyze: async () => f4() };
    render(<App ipc={ipc} />);
    await screen.findByRole("region", { name: "Hedge" });
    await waitFor(() => expect(fake.hedges.length).toBeGreaterThan(0));
    expect(fake.hedges.every((h) => h.position === null)).toBe(true);
  });
});
