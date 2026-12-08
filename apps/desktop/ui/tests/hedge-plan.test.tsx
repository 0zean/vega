// @vitest-environment jsdom
// Plan unit M10-10: the hedge plan on screen. Check numbers refer to
// docs/PLAN.md. The plans are the shell's own, generated through its
// `hedge_plan` command into fixtures/ipc/.
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { App } from "../src/App";
import type {
  AccountView,
  ChainView,
  FixtureView,
  HedgePlanRequest,
  HedgePlanView,
  HedgeView,
  PlanStepView,
  PositionView,
  TicketRequest,
  TicketView,
} from "../src/bindings";
import { chartModel, type Viewport } from "../src/chart/model";
import { THEME, layout, planMarkerAt, planMarkers as drawnMarkers, renderChart } from "../src/chart/render";
import type { Ipc, TradingIpc } from "../src/ipc";
import { decodeAnalysis } from "../src/payload";
import { NO_HEDGE, isNow, planMarkers, planRowText, tradeText } from "../src/screen/HedgePlan";
import { DEFAULT_TIGHTNESS, riskAversionAt } from "../src/screen/HedgeStrip";
import { readBinary, readJson } from "./fixtures";
import { RecordingContext } from "./recording";

/** F4's plan at the strip's settings: one step down, none up. */
const F4_PLAN = readJson<HedgePlanView>("f4_hedge_plan.json");
/** F4's plan on a looser band: one step down, three up. */
const F4_LOOSE = readJson<HedgePlanView>("f4_loose_hedge_plan.json");
const F4_HEDGE = readJson<HedgeView>("f4_hedge.json");
const F4_TICKET = readJson<TicketView>("f4_ticket.json");
const UVXY = readJson<FixtureView>("uvxy_fixture.json");
const CHAIN: ChainView = { ...readJson<ChainView>("chain.json"), nonstandard: [] };
const ACCOUNT: AccountView = { environment: "paper", balances: null, liveTrading: false };

/** The chart's size where nothing measures it, as in these tests. */
const VIEWPORT: Viewport = { width: 880, height: 520, dpr: 1 };

const DEC_25 = "UVXY261218C00025000";
const JAN_30 = "UVXY270115C00030000";

/** F4 held in the journal. */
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
  target: null,
  limit: null,
};

const f4 = () => decodeAnalysis(readBinary("f4_analysis.bin"));
const liveF4 = () => decodeAnalysis(readBinary("live_f4_analysis.bin"));

/** A promise settled from outside, so a test decides when a reply arrives. */
function deferred<T>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>((res) => {
    resolve = res;
  });
  return { promise, resolve };
}

/**
 * A shell on the UVXY fixture showing F4. `plan` answers `hedgePlan`, and
 * a test may replace it. With `held` the shell also has that position, on
 * UVXY's live chain, and takes tickets.
 */
function fakeIpc(options: { held?: PositionView; hedge?: HedgeView } = {}) {
  const asked: HedgePlanRequest[] = [];
  const tickets: TicketRequest[] = [];
  const reviews: TicketRequest[] = [];
  const refuse = async (): Promise<never> => {
    throw new Error("not part of these tests");
  };
  const trading: TradingIpc = {
    ticket: async (request) => {
      tickets.push(request);
      return {
        ...F4_TICKET,
        legs: (request.trades ?? []).map((t) => ({
          symbol: t.symbol,
          side: t.quantity > 0 ? "buy" : "sell",
          intent: "open",
          ratio: Math.abs(t.quantity),
        })),
        quantity: 1,
        maxLoss: { kind: "notShown" },
      };
    },
    reviewOrder: async (request) => {
      reviews.push(request);
      throw new Error("review is not part of these tests");
    },
    submitOrder: refuse,
    cancelOrder: async () => {},
    orderStatus: refuse,
    openOrders: async () => ({ orders: [], journalProblem: null, fills: 0 }),
    resolveOrder: refuse,
    enableLiveTrading: async () => {},
    positions: async () => ({
      positions: options.held ? [options.held] : [],
      ungrouped: [],
      journalProblem: null,
    }),
  };
  const fake = {
    asked,
    tickets,
    reviews,
    plan: (_: HedgePlanRequest): Promise<HedgePlanView> => Promise.resolve(F4_LOOSE),
    ipc: {} as Ipc,
  };
  fake.ipc = {
    loadFixture: async () => UVXY,
    loadAccount: async () => ACCOUNT,
    loadChain: options.held
      ? async () => CHAIN
      : () => Promise.reject({ kind: "data", message: "no chain in these tests" }),
    analyze: async (request) => (request.source.kind === "live" ? liveF4() : f4()),
    hedge: async () => options.hedge ?? F4_HEDGE,
    hedgePlan: (request) => {
      asked.push(request);
      return fake.plan(request);
    },
    ...(options.held ? { trading } : {}),
  };
  return fake;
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

function side(name: "below" | "above"): HTMLElement {
  const found = document.querySelector<HTMLElement>(`[data-plan-side="${name}"]`);
  if (!found) throw new Error(`no ${name} side`);
  return found;
}

function rows(name: "below" | "above"): string[] {
  return [...side(name).querySelectorAll("li")].map(
    (li) => li.querySelector("button, span")?.textContent ?? "",
  );
}

function row(key: string): HTMLElement {
  const found = document.querySelector<HTMLElement>(`[data-plan="${key}"]`);
  if (!found) throw new Error(`no row ${key}`);
  return found;
}

function chart(): HTMLCanvasElement {
  const canvas = document.querySelector<HTMLCanvasElement>("canvas[data-target]");
  if (!canvas) throw new Error("no chart");
  return canvas;
}

/** What the chart last drew in `colour`: its strokes and its labels. */
function drawnIn(colour: string): { strokes: number; labels: string[] } {
  const calls = renders.at(-1)?.calls ?? [];
  let fill = "";
  const labels: string[] = [];
  for (const call of calls) {
    if (call.op === "fillStyle=") fill = String(call.args[0]);
    if (call.op === "fillText" && fill === colour) labels.push(String(call.args[0]));
  }
  return {
    strokes: calls.filter((c) => c.op === "strokeStyle=" && c.args[0] === colour).length,
    labels,
  };
}

/** F4 on the fixture with its plan on screen. */
async function shown(plan: HedgePlanView = F4_LOOSE) {
  const fake = fakeIpc();
  fake.plan = () => Promise.resolve(plan);
  render(<App ipc={fake.ipc} fixtureId="uvxy" />);
  await screen.findByRole("region", { name: "Hedge plan" });
  return fake;
}

/** F4 loaded from the journal on the live chain, with its plan on screen. */
async function held(plan: HedgePlanView, hedge?: HedgeView) {
  const fake = fakeIpc({ held: HELD, hedge });
  fake.plan = () => Promise.resolve(plan);
  render(<App ipc={fake.ipc} fixtureId="uvxy" />);
  fireEvent.click(await screen.findByRole("button", { name: "Positions" }));
  const listed = await waitFor(() => {
    const found = document.querySelector<HTMLElement>('.open-positions [data-position="1"]');
    if (!found) throw new Error("the position is not listed");
    return found;
  });
  fireEvent.click(within(listed).getByRole("button", { name: "Analyse" }));
  await waitFor(() => expect(fake.asked.at(-1)?.analysis.source.kind).toBe("live"));
  await screen.findByRole("region", { name: "Hedge plan" });
  return fake;
}

describe("the hedge plan on screen", () => {
  test("M10-10 1: F4 shows the golden plan under If it falls and If it rises, nearest first", async () => {
    const fake = await shown();
    expect(within(side("below")).getByRole("heading").textContent).toBe("If it falls");
    expect(within(side("above")).getByRole("heading").textContent).toBe("If it rises");
    expect(rows("below")).toEqual(["Falls to 21.68 (−7.4%) · sell 12 shares · costs $0.52 · P&L −$13"]);
    expect(rows("above")).toEqual([
      "Rises to 27.20 (+16.2%) · sell 12 shares · costs $0.65 · P&L +$17",
      "Rises to 30.54 (+30.5%) · sell 12 shares · costs $0.73 · P&L +$44",
      "Rises to 32.94 (+40.7%) · sell 12 shares · costs $0.79 · P&L +$85",
    ]);
    // Every row is its step, in the plan's order, and no side has more than three.
    for (const name of ["below", "above"] as const) {
      expect(rows(name)).toEqual(F4_LOOSE[name].steps.map((s) => planRowText(name, s)));
      expect(rows(name).length).toBeLessThanOrEqual(3);
      const distances = F4_LOOSE[name].steps.map((s) => Math.abs(s.price - F4_LOOSE.spot));
      expect(distances).toEqual([...distances].sort((a, b) => a - b));
    }
    // It was asked for with the analysis on screen and the strip's band.
    expect(fake.asked).toEqual([
      {
        analysis: {
          source: { kind: "fixture", fixture: "uvxy", preset: "calendar_back_ratio" },
          evaluateDays: 0,
          model: { dynamics: { kind: "stickyStrike" }, bandPoints: 15, distribution: "l0" },
        },
        cost: 0.002,
        riskAversion: riskAversionAt(DEFAULT_TIGHTNESS),
        spotVolPerDollar: 0,
        hardToBorrow: false,
      },
    ]);
  });

  test("M10-10 1: a trade that is not shares reads as its label", () => {
    const close: PlanStepView = {
      ...F4_LOOSE.above.steps[0]!,
      kind: "closeAll",
      label: "Close all",
      trades: [
        { symbol: DEC_25, quantity: 2 },
        { symbol: JAN_30, quantity: -3 },
      ],
      cost: 7.6242,
    };
    expect(tradeText(close)).toBe("close all");
    expect(planRowText("above", close)).toBe(
      "Rises to 27.20 (+16.2%) · close all · costs $7.62 · P&L +$17",
    );
    const buy = { ...F4_LOOSE.below.steps[0]!, trades: [{ symbol: "UVXY", quantity: 6 }] };
    expect(tradeText(buy)).toBe("buy 6 shares");
  });

  test("M10-10 2: each step in the chart's range has a marker at its price, labelled with its trade", async () => {
    const markers = planMarkers(F4_LOOSE, null);
    expect(markers.map((m) => m.key)).toEqual(["below:0", "above:0", "above:1", "above:2"]);
    const model = chartModel(f4(), undefined, undefined, undefined, undefined, markers);
    const viewport = { width: 880, height: 560, dpr: 1 };
    const frame = layout(model, viewport);
    const placed = drawnMarkers(model, frame);
    expect(placed.map((m) => [m.key, m.x, m.label])).toEqual(
      markers.map((m) => [m.key, frame.x(m.price), "sell 12 shares"]),
    );

    const ctx = new RecordingContext();
    renderChart(ctx, model, viewport);
    await expect(ctx.text()).toMatchFileSnapshot("__snapshots__/m10_10_f4_plan_draw_calls.txt");
    // A vertical line from the top of the plot to the bottom at each price.
    for (const marker of placed) {
      const at = ctx.calls.findIndex(
        (c) => c.op === "moveTo" && c.args[0] === marker.x && c.args[1] === frame.plot.top,
      );
      expect(at).toBeGreaterThan(0);
      expect(ctx.calls[at + 1]).toEqual({ op: "lineTo", args: [marker.x, frame.plot.bottom] });
    }
    // With no plan the chart draws as it did before there was one.
    const before = new RecordingContext();
    renderChart(before, chartModel(f4()), viewport);
    const none = new RecordingContext();
    renderChart(none, chartModel(f4(), undefined, undefined, undefined, undefined, []), viewport);
    expect(none.text()).toBe(before.text());
  });

  test("M10-10 2: a step outside the chart's range has a row and no marker", async () => {
    const grid = f4().curves.grid;
    const beyond = (grid.at(-1) ?? 0) * 1.5;
    const far: HedgePlanView = {
      ...F4_LOOSE,
      above: {
        ...F4_LOOSE.above,
        steps: [
          ...F4_LOOSE.above.steps.slice(0, 2),
          { ...F4_LOOSE.above.steps[2]!, price: beyond, change: beyond / F4_LOOSE.spot - 1 },
        ],
      },
    };
    await shown(far);
    expect(rows("above").length).toBe(3);
    expect(rows("above")[2]).toContain(`Rises to ${beyond.toFixed(2)}`);
    // Three markers are drawn, not four.
    await waitFor(() => expect(drawnIn(THEME.plan).labels.length).toBe(3));
    expect(drawnIn(THEME.plan).strokes).toBe(3);
    const model = chartModel(f4(), undefined, undefined, undefined, undefined, planMarkers(far, null));
    expect(drawnMarkers(model, layout(model, VIEWPORT)).map((m) => m.key)).toEqual([
      "below:0",
      "above:0",
      "above:1",
    ]);
  });

  test("M10-10 3: pointing at a row highlights its marker, and at a marker its row", async () => {
    await shown();
    await waitFor(() => expect(drawnIn(THEME.plan).strokes).toBe(4));
    expect(drawnIn(THEME.planHighlight).strokes).toBe(0);

    // A row, and its marker is the heavier one.
    fireEvent.mouseEnter(row("above:1"));
    await waitFor(() => expect(drawnIn(THEME.planHighlight).strokes).toBe(1));
    expect(drawnIn(THEME.plan).strokes).toBe(3);
    expect(row("above:1").dataset.highlighted).toBe("true");
    fireEvent.mouseLeave(row("above:1"));
    await waitFor(() => expect(drawnIn(THEME.planHighlight).strokes).toBe(0));
    expect(row("above:1").dataset.highlighted).toBeUndefined();

    // A marker, and its row is the marked one.
    const model = chartModel(f4(), undefined, undefined, undefined, undefined, planMarkers(F4_LOOSE, null));
    const frame = layout(model, VIEWPORT);
    const x = frame.x(F4_LOOSE.below.steps[0]!.price);
    expect(planMarkerAt(model, VIEWPORT, x + 3)).toBe("below:0");
    expect(planMarkerAt(model, VIEWPORT, x + 30)).toBeNull();
    fireEvent.mouseMove(chart(), { clientX: x + 3, clientY: 200 });
    await waitFor(() => expect(row("below:0").dataset.highlighted).toBe("true"));
    expect(row("above:0").dataset.highlighted).toBeUndefined();
    await waitFor(() => expect(drawnIn(THEME.planHighlight).strokes).toBe(1));
    // Off the marker, and off the chart, nothing is.
    fireEvent.mouseMove(chart(), { clientX: x + 30, clientY: 200 });
    await waitFor(() => expect(row("below:0").dataset.highlighted).toBeUndefined());
    fireEvent.mouseMove(chart(), { clientX: x, clientY: 200 });
    await waitFor(() => expect(row("below:0").dataset.highlighted).toBe("true"));
    fireEvent.mouseLeave(chart());
    await waitFor(() => expect(row("below:0").dataset.highlighted).toBeUndefined());
  });

  test("M10-10 4: a side with no steps reads No hedge needed in this range", async () => {
    await shown(F4_PLAN);
    // At the strip's settings F4 has one step down and none up.
    expect(rows("below")).toEqual([planRowText("below", F4_PLAN.below.steps[0]!)]);
    expect(rows("above")).toEqual([]);
    expect(within(side("above")).getByText(NO_HEDGE)).toBeTruthy();
    expect(NO_HEDGE).toBe("No hedge needed in this range");
    expect(within(side("below")).queryByText(NO_HEDGE)).toBeNull();
  });

  test("M10-10 5: a leg, the tightness, the evaluation date and the vol dynamics each ask for a new plan", async () => {
    const fake = await shown();
    expect(fake.asked.length).toBe(1);
    const last = () => fake.asked.at(-1)!;

    const strip = screen.getByRole("region", { name: "Hedge" });
    fireEvent.change(within(strip).getByRole("slider", { name: "Band tightness" }), {
      target: { value: "4" },
    });
    await waitFor(() => expect(fake.asked.length).toBe(2));
    expect(last().riskAversion).toBe(riskAversionAt(4));

    fireEvent.change(document.querySelector("#evaluate-at") as HTMLInputElement, {
      target: { value: "5" },
    });
    await waitFor(() => expect(fake.asked.length).toBe(3));
    expect(last().analysis.evaluateDays).toBe(5);
    expect(last().riskAversion).toBe(riskAversionAt(4));

    fireEvent.change(screen.getByLabelText("Vol dynamics"), { target: { value: "termRoll" } });
    await waitFor(() => expect(fake.asked.length).toBe(4));
    expect(last().analysis.model.dynamics).toEqual({ kind: "termRoll" });

    // A leg: the short call up a strike.
    const chips = within(screen.getByRole("list", { name: "Legs" })).getAllByRole("listitem");
    fireEvent.click(chips[0]!);
    fireEvent.click(
      within(screen.getByRole("toolbar", { name: "Edit leg" })).getByRole("button", {
        name: "Strike up",
      }),
    );
    await waitFor(() => expect(last().analysis.source.legs?.[0]?.symbol).toBe("UVXY261218C00026000"));
    // Another strategy starts again on today.
    expect(last().analysis.evaluateDays).toBe(0);
    await act(async () => {});
    // Each was asked for once.
    expect(new Set(fake.asked.map((r) => JSON.stringify(r))).size).toBe(fake.asked.length);
  });

  test("M10-10 5: a reply for an older request is dropped", async () => {
    const fake = fakeIpc();
    const first = deferred<HedgePlanView>();
    const second = deferred<HedgePlanView>();
    const replies = [first, second];
    fake.plan = () => replies.shift()?.promise ?? Promise.resolve(F4_LOOSE);
    render(<App ipc={fake.ipc} fixtureId="uvxy" />);
    await waitFor(() => expect(fake.asked.length).toBe(1));

    // The band is moved before the first plan arrives.
    const strip = await screen.findByRole("region", { name: "Hedge" });
    fireEvent.change(within(strip).getByRole("slider", { name: "Band tightness" }), {
      target: { value: "4" },
    });
    await waitFor(() => expect(fake.asked.length).toBe(2));

    // The older reply arrives late and is not shown.
    await act(async () => {
      first.resolve(F4_LOOSE);
    });
    expect(screen.queryByRole("region", { name: "Hedge plan" })).toBeNull();
    // The newer one is.
    await act(async () => {
      second.resolve(F4_PLAN);
    });
    await screen.findByRole("region", { name: "Hedge plan" });
    expect(rows("above")).toEqual([]);
    expect(rows("below")).toEqual([planRowText("below", F4_PLAN.below.steps[0]!)]);

    // And one that arrives after its plan was replaced changes nothing.
    await act(async () => {
      first.resolve(F4_LOOSE);
    });
    expect(rows("above")).toEqual([]);
  });

  test("M10-10 6: a held position whose spot is past the first step has that row marked now", async () => {
    const spot = liveF4().view.spot;
    // The plan on screen was drawn up before the price fell through its
    // first step down.
    const passed: HedgePlanView = {
      ...F4_LOOSE,
      below: {
        ...F4_LOOSE.below,
        steps: [{ ...F4_LOOSE.below.steps[0]!, price: spot + 0.4 }],
      },
    };
    expect(isNow(passed, "below", 0, spot)).toBe(true);
    expect(isNow(passed, "above", 0, spot)).toBe(false);
    expect(isNow(F4_LOOSE, "below", 0, spot)).toBe(false);
    // Only a side's first step can be the one to do now.
    expect(isNow(passed, "below", 1, spot)).toBe(false);

    await held(passed, { ...F4_HEDGE, prompts: ["hedgeDelta"] });
    expect(row("below:0").dataset.now).toBe("true");
    expect(within(row("below:0")).getByText("now")).toBeTruthy();
    for (const key of ["above:0", "above:1", "above:2"]) {
      expect(row(key).dataset.now).toBeUndefined();
      expect(within(row(key)).queryByText("now")).toBeNull();
    }
    // The strip says the same: delta is outside the band.
    const strip = screen.getByRole("region", { name: "Hedge" });
    expect(within(strip).getByText("Delta is outside the band")).toBeTruthy();
  });

  test("M10-10 6: a proposed position's row is never marked now", async () => {
    const spot = f4().view.spot;
    const passed: HedgePlanView = {
      ...F4_LOOSE,
      below: {
        ...F4_LOOSE.below,
        steps: [{ ...F4_LOOSE.below.steps[0]!, price: spot + 0.4 }],
      },
    };
    await shown(passed);
    expect(row("below:0").dataset.now).toBeUndefined();
    expect(screen.queryByText("now")).toBeNull();
  });

  test("M10-10 7: choosing a held position's row opens its trade as a ticket in draft", async () => {
    const fake = await held(F4_LOOSE);
    expect(screen.queryByRole("complementary", { name: "Order ticket" })).toBeNull();
    const step = F4_LOOSE.above.steps[1]!;
    fireEvent.click(within(row("above:1")).getByRole("button", { name: planRowText("above", step) }));

    const ticket = await screen.findByRole("complementary", { name: "Order ticket" });
    await waitFor(() => expect(fake.tickets.at(-1)?.trades).toEqual(step.trades));
    expect(fake.tickets.at(-1)?.trades).toEqual([{ symbol: "UVXY", quantity: -12 }]);
    // Draft: Review is offered, nothing has been reviewed, and there is no Submit.
    await within(ticket).findByRole("button", { name: "Review" });
    expect(within(ticket).queryByRole("button", { name: "Submit" })).toBeNull();
    expect(fake.reviews).toEqual([]);

    // Another row replaces it, still in draft.
    const other = F4_LOOSE.below.steps[0]!;
    fireEvent.click(within(row("below:0")).getByRole("button"));
    await waitFor(() => expect(fake.tickets.at(-1)?.trades).toEqual(other.trades));
    const replaced = screen.getByRole("complementary", { name: "Order ticket" });
    await within(replaced).findByRole("button", { name: "Review" });
    expect(within(replaced).queryByRole("button", { name: "Submit" })).toBeNull();
    expect(fake.reviews).toEqual([]);
  });

  test("M10-10 7: a proposed position's rows open nothing", async () => {
    await shown();
    const plan = screen.getByRole("region", { name: "Hedge plan" });
    expect(within(plan).queryAllByRole("button")).toEqual([]);
    fireEvent.click(row("above:0"));
    await act(async () => {});
    expect(screen.queryByRole("complementary", { name: "Order ticket" })).toBeNull();
  });
});
