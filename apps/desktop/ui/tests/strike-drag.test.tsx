// @vitest-environment jsdom
// Plan unit M9-04: a leg dragged to another strike by its handle on the
// chart's price axis. Check numbers refer to docs/PLAN.md.
//
// The screen here is the UVXY fixture with F4 on it, offline: no chain is
// loaded, so every drag is on the fixture's own listing.
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { App, NO_LEGS } from "../src/App";
import type { AccountView, AnalyzeRequest, FixtureView, LegView } from "../src/bindings";
import {
  type Listed,
  applyEdit,
  legsFromView,
  moveToStrike,
  nearestStrike,
  strikeHandles,
} from "../src/chain/edit";
import type { DraftLeg } from "../src/chain/rows";
import { type ChartModel, type Viewport, chartModel } from "../src/chart/model";
import { THEME, handleAt, handleMarkers, layout, renderChart } from "../src/chart/render";
import type { Ipc } from "../src/ipc";
import { type DecodedAnalysis, decodeAnalysis } from "../src/payload";
import { readBinary, readJson } from "./fixtures";
import { RecordingContext } from "./recording";

const UVXY = readJson<FixtureView>("uvxy_fixture.json");
const LISTING: Listed[] = UVXY.expiries;
const ACCOUNT: AccountView = { environment: "paper", balances: null, liveTrading: false };

/** The chart's size where nothing measures it, as in these tests. */
const VIEWPORT: Viewport = { width: 880, height: 520, dpr: 1 };

const DEC = "2026-12-18";
const JAN = "2027-01-15";
const DEC_25C = "UVXY261218C00025000";
const DEC_26C = "UVXY261218C00026000";
const DEC_27C = "UVXY261218C00027000";
const DEC_28C = "UVXY261218C00028000";
const DEC_30C = "UVXY261218C00030000";
const JAN_30C = "UVXY270115C00030000";
const JAN_31C = "UVXY270115C00031000";

const call = (quantity: number, expiry: string, strike: number): LegView => ({
  quantity,
  expiry,
  strike,
  right: "call",
});

/** F4 as the fixture analyses it, with other legs put in its view if asked. */
function f4(legs?: LegView[]): DecodedAnalysis {
  const analysis = decodeAnalysis(readBinary("f4_analysis.bin"));
  return legs ? { ...analysis, view: { ...analysis.view, legs } } : analysis;
}

function named(legs: LegView[]): DraftLeg[] {
  const found = legsFromView(LISTING, legs);
  if (!found) throw new Error("not listed");
  return found;
}

const F4 = named(f4().view.legs);

/** A promise settled from outside, so a test decides when a reply arrives. */
function deferred<T>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>((res) => {
    resolve = res;
  });
  return { promise, resolve };
}

/** An offline shell on the UVXY fixture. A test may replace `reply`. */
function fakeIpc(legs?: LegView[]) {
  const fake = {
    analyses: [] as AnalyzeRequest[],
    reply: (_: AnalyzeRequest): Promise<DecodedAnalysis> => Promise.resolve(f4(legs)),
    ipc: {} as Ipc,
  };
  fake.ipc = {
    loadFixture: async () => UVXY,
    loadAccount: async () => ACCOUNT,
    loadChain: () => Promise.reject({ kind: "data", message: "no API keys are saved for paper" }),
    analyze: (request) => {
      fake.analyses.push(request);
      return fake.reply(request);
    },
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

function chips(): string[] {
  return within(screen.getByRole("list", { name: "Legs" }))
    .queryAllByRole("listitem")
    .map((c) => c.textContent ?? "");
}

function chart(): HTMLCanvasElement {
  const canvas = document.querySelector<HTMLCanvasElement>("canvas[data-handles]");
  if (!canvas) throw new Error("no chart");
  return canvas;
}

/** F4 on screen with its handles drawn. */
async function shown(legs?: LegView[]) {
  const fake = fakeIpc(legs);
  render(<App ipc={fake.ipc} fixtureId="uvxy" />);
  await waitFor(() => expect(chart().dataset.handles).not.toBe(""));
  return fake;
}

/** The legs a request asked for. */
function legsOf(request: AnalyzeRequest | undefined) {
  return request?.source.legs;
}

/** The chart as drawn for `analysis`, to place a pointer on it. */
function frameOf(analysis: DecodedAnalysis = f4()) {
  return layout(chartModel(analysis), VIEWPORT);
}

/** Where the handle at `strike` is, `slot` places up its stack. */
function handlePoint(strike: number, slot = 0): { clientX: number; clientY: number } {
  const frame = frameOf();
  return { clientX: frame.x(strike), clientY: frame.plot.bottom - 6 - 14 * slot };
}

function grab(strike: number, slot = 0) {
  fireEvent.mouseDown(chart(), handlePoint(strike, slot));
}

/** Moves the pointer over `price`, in the middle of the chart's height. */
function moveTo(price: number) {
  fireEvent.mouseMove(chart(), { clientX: frameOf().x(price), clientY: 260 });
}

function release(price: number) {
  fireEvent.mouseUp(chart(), { clientX: frameOf().x(price), clientY: 260 });
}

/** How many curves the chart last drew in the ghost's grey. */
function ghosts(): number {
  const calls = renders.at(-1)?.calls ?? [];
  return calls.filter((c) => c.op === "strokeStyle=" && c.args[0] === THEME.ghost).length;
}

/** The labels the chart last wrote under its price axis. */
function axisLabels(): string[] {
  const { plot } = frameOf();
  return (renders.at(-1)?.calls ?? [])
    .filter((c) => c.op === "fillText" && c.args[2] === plot.bottom + 8)
    .map((c) => String(c.args[0]));
}

/** The labels the chart last wrote beside its handles. */
function handleLabels(): string[] {
  const y = frameOf().plot.bottom - 6;
  return (renders.at(-1)?.calls ?? [])
    .filter((c) => c.op === "fillText" && (c.args[2] === y || c.args[2] === y - 14))
    .map((c) => String(c.args[0]));
}

const OWN = { kind: "fixture", fixture: "uvxy", preset: "calendar_back_ratio" } as const;

describe("draggable strikes", () => {
  test("M9-04 1: F4 shows a handle at 25 and one at 30, each labelled with its leg", async () => {
    await shown();
    expect(chart().dataset.handles).toBe("0@25 1@30");
    expect(chart().dataset.held).toBe("");
    expect(handleLabels()).toEqual(["−2 Dec18 25C", "+3 Jan15 30C"]);

    const model: ChartModel = { ...chartModel(f4()), handles: strikeHandles(F4) };
    const frame = layout(model, VIEWPORT);
    // Standing on the price axis at each strike.
    expect(handleMarkers(model, frame).map((h) => [h.leg, h.x, h.y, h.label])).toEqual([
      [0, frame.x(25), frame.plot.bottom - 6, "−2 Dec18 25C"],
      [1, frame.x(30), frame.plot.bottom - 6, "+3 Jan15 30C"],
    ]);
    expect(handleAt(model, VIEWPORT, frame.x(25) + 4, frame.plot.bottom - 9)).toBe(0);
    expect(handleAt(model, VIEWPORT, frame.x(30) - 5, frame.plot.bottom - 2)).toBe(1);
    expect(handleAt(model, VIEWPORT, frame.x(27.5), frame.plot.bottom - 6)).toBeNull();
    expect(handleAt(model, VIEWPORT, frame.x(25), frame.plot.bottom - 40)).toBeNull();
  });

  test("M9-04 1: two legs at one strike show two handles, each of which can be grabbed", async () => {
    const both = [call(-2, DEC, 25), call(3, JAN, 25)];
    const model: ChartModel = { ...chartModel(f4()), handles: strikeHandles(named(both)) };
    const frame = layout(model, VIEWPORT);
    const placed = handleMarkers(model, frame);
    expect(placed.map((h) => [h.leg, h.x, h.y])).toEqual([
      [0, frame.x(25), frame.plot.bottom - 6],
      [1, frame.x(25), frame.plot.bottom - 20],
    ]);
    expect(handleAt(model, VIEWPORT, frame.x(25), frame.plot.bottom - 6)).toBe(0);
    expect(handleAt(model, VIEWPORT, frame.x(25), frame.plot.bottom - 20)).toBe(1);

    // On screen: each is taken hold of, and each moves its own leg.
    const fake = await shown(both);
    expect(chart().dataset.handles).toBe("0@25 1@25");
    expect(handleLabels()).toEqual(["−2 Dec18 25C", "+3 Jan15 25C"]);
    grab(25, 1);
    expect(chart().dataset.held).toBe("1");
    moveTo(27);
    await waitFor(() => expect(fake.analyses).toHaveLength(2));
    expect(legsOf(fake.analyses[1])).toEqual([
      { symbol: DEC_25C, quantity: -2 },
      { symbol: "UVXY270115C00027000", quantity: 3 },
    ]);
    fireEvent.keyDown(window, { key: "Escape" });
    grab(25, 0);
    expect(chart().dataset.held).toBe("0");
    moveTo(26);
    await waitFor(() => expect(fake.analyses).toHaveLength(3));
    expect(legsOf(fake.analyses[2])).toEqual([
      { symbol: DEC_26C, quantity: -2 },
      { symbol: "UVXY270115C00025000", quantity: 3 },
    ]);
  });

  test("M9-04 2: dragging F4's short handle to a pointer at 26.4 asks for the 26 strike", async () => {
    const fake = await shown();
    expect(fake.analyses).toHaveLength(1);
    grab(25);
    expect(chart().dataset.held).toBe("0");
    // Taking hold of it asks for nothing.
    expect(fake.analyses).toHaveLength(1);
    moveTo(26.4);
    expect(fake.analyses).toHaveLength(2);
    expect(fake.analyses[1]).toEqual({
      ...fake.analyses[0],
      source: {
        ...OWN,
        legs: [
          { symbol: DEC_26C, quantity: -2 },
          { symbol: JAN_30C, quantity: 3 },
        ],
      },
    });
    // The handle and the chip are on the strike asked for.
    expect(chart().dataset.handles).toBe("0@26 1@30");
    expect(chips()).toEqual(["−2 Dec18 26C", "+3 Jan15 30C"]);
    // Still nearest 26: nothing more is asked.
    moveTo(26.3);
    moveTo(25.6);
    expect(fake.analyses).toHaveLength(2);
  });

  test("M9-04 2: a strike that is not listed for that expiry is never named", () => {
    const short = call(-2, DEC, 25);
    const dec = LISTING.find((e) => e.expiry === DEC)?.strikes.map((r) => r.strike) ?? [];
    expect(dec.length).toBeGreaterThan(10);
    for (let price = 0; price <= 80; price += 0.07) {
      const strike = nearestStrike(LISTING, short, price);
      expect(dec).toContain(strike);
      // None is nearer.
      const gap = Math.abs((strike ?? 0) - price);
      expect(dec.every((s) => Math.abs(s - price) >= gap - 1e-12)).toBe(true);
    }
    expect(nearestStrike(LISTING, short, 26.4)).toBe(26);
    expect(nearestStrike(LISTING, short, 26.5)).toBe(26);
    expect(nearestStrike(LISTING, short, 26.6)).toBe(27);
    expect(nearestStrike(LISTING, short, 1)).toBe(dec[0]);
    expect(nearestStrike(LISTING, short, 500)).toBe(dec.at(-1));

    // December without its 26, and with a 27 that lists only a put: a
    // pointer at 26.4 is nearest 25 among the calls December has, though
    // January lists both.
    const gapped: Listed[] = LISTING.map((e) =>
      e.expiry === DEC
        ? {
            ...e,
            strikes: e.strikes
              .filter((r) => r.strike !== 26)
              .map((r) => (r.strike === 27 ? { ...r, call: null } : r)),
          }
        : e,
    );
    expect(nearestStrike(gapped, short, 26.4)).toBe(25);
    expect(nearestStrike(gapped, short, 26.6)).toBe(28);
    expect(nearestStrike(gapped, call(3, JAN, 30), 26.4)).toBe(26);
    expect(moveToStrike(gapped, F4, 0, 26)).toBeNull();
    expect(moveToStrike(gapped, F4, 0, 27)).toBeNull();
    // Shares have no strike to move to.
    const shares: LegView = { quantity: 100, expiry: null, strike: null, right: null };
    expect(nearestStrike(LISTING, shares, 26)).toBeNull();
    expect(strikeHandles([{ symbol: "UVXY", leg: shares }])).toEqual([]);
  });

  test("M9-04 3: while a handle is held the ghost of the position as it was is drawn, and it goes on release", async () => {
    // What the chart draws, held: F4 as it was in grey under the curve,
    // and the held handle on the strike it is over.
    const before = f4();
    const model: ChartModel = {
      ...chartModel(before, undefined, {
        grid: before.curves.grid,
        values: before.curves.horizon,
      }),
      handles: strikeHandles(F4, { index: 0, strike: 26 }),
      domain: [before.curves.grid[0] ?? 0, before.curves.grid.at(-1) ?? 0],
    };
    const ctx = new RecordingContext();
    renderChart(ctx, model, VIEWPORT);
    await expect(ctx.text()).toMatchFileSnapshot("__snapshots__/m9_04_f4_drag_draw_calls.txt");

    await shown();
    expect(ghosts()).toBe(0);
    grab(25);
    expect(ghosts()).toBe(1);
    moveTo(26);
    await act(async () => {});
    expect(ghosts()).toBe(1);
    // The screen draws exactly that.
    expect(renders.at(-1)?.text()).toBe(ctx.text());
    release(26);
    expect(ghosts()).toBe(0);
    await act(async () => {});
    expect(ghosts()).toBe(0);
    expect(chart().dataset.held).toBe("");
  });

  test("M9-04 3: held, the price axis keeps its range under a curve on another grid", async () => {
    const fake = await shown();
    const labels = axisLabels();
    expect(labels.length).toBeGreaterThan(3);
    // The moved leg's analysis comes on a grid half as wide again.
    const wider = f4();
    fake.reply = async () => ({
      ...wider,
      curves: { ...wider.curves, grid: wider.curves.grid.map((g) => g * 1.5) },
    });
    grab(25);
    moveTo(27);
    const drawn = renders.length;
    await waitFor(() => expect(renders.length).toBeGreaterThan(drawn));
    expect(axisLabels()).toEqual(labels);
    // The handles stay where their strikes were.
    expect(chart().dataset.handles).toBe("0@27 1@30");
    const x = (renders.at(-1)?.calls ?? []).filter(
      (c) => c.op === "fillText" && c.args[0] === "−2 Dec18 27C",
    );
    expect(x[0]?.args[1]).toBe(frameOf().x(27) + 10);
  });

  test("M9-04 4: during a drag one analyze is in flight, and a reply for a strike the pointer has left is dropped", async () => {
    const fake = await shown();
    const replies: ReturnType<typeof deferred<DecodedAnalysis>>[] = [];
    fake.reply = () => {
      const next = deferred<DecodedAnalysis>();
      replies.push(next);
      return next.promise;
    };
    grab(25);
    moveTo(26);
    expect(fake.analyses).toHaveLength(2);
    // The pointer moves on while that one is out: nothing more is asked.
    moveTo(27);
    moveTo(28);
    expect(fake.analyses).toHaveLength(2);
    expect(replies).toHaveLength(1);
    expect(legsOf(fake.analyses[1])?.[0]).toEqual({ symbol: DEC_26C, quantity: -2 });

    // The reply for 26 comes with the pointer at 28: it is not drawn, and
    // the strike under the pointer is asked for. 27 never is.
    const drawn = renders.length;
    await act(async () => replies[0]?.resolve(f4()));
    expect(renders.length).toBe(drawn);
    expect(fake.analyses).toHaveLength(3);
    expect(replies).toHaveLength(2);
    expect(legsOf(fake.analyses[2])?.[0]).toEqual({ symbol: DEC_28C, quantity: -2 });
    expect(fake.analyses.map((a) => legsOf(a)?.[0]?.symbol)).not.toContain(DEC_27C);

    // The reply for the strike under the pointer is drawn, and asks for nothing.
    await act(async () => replies[1]?.resolve(f4()));
    expect(renders.length).toBe(drawn + 1);
    expect(fake.analyses).toHaveLength(3);

    // Back over the strike it came from: the position as it was, unasked.
    moveTo(25.2);
    expect(chart().dataset.handles).toBe("0@25 1@30");
    expect(fake.analyses).toHaveLength(3);
  });

  test("M9-04 5: releasing at a strike asks what the strike buttons pressed to it ask", async () => {
    const dragged = await shown();
    grab(25);
    moveTo(26);
    moveTo(27.2);
    await act(async () => {});
    const previews = dragged.analyses.length;
    release(27.2);
    await waitFor(() => expect(dragged.analyses).toHaveLength(previews + 1));
    expect(chips()).toEqual(["−2 Dec18 27C", "+3 Jan15 30C"]);
    expect(chart().dataset.held).toBe("");
    const picker = screen.getByLabelText("Template") as HTMLSelectElement;
    expect(picker.selectedOptions[0]?.textContent).toBe("Edited legs");
    const released = dragged.analyses.at(-1);

    cleanup();
    const pressed = await shown();
    for (const strike of [26, 27]) {
      fireEvent.click(
        within(screen.getByRole("list", { name: "Legs" })).queryAllByRole("listitem")[0] as HTMLElement,
      );
      fireEvent.click(
        within(screen.getByRole("toolbar", { name: "Edit leg" })).getByRole("button", {
          name: "Strike up",
        }),
      );
      await waitFor(() => expect(chips()[0]).toBe(`−2 Dec18 ${strike}C`));
    }
    await waitFor(() => expect(pressed.analyses).toHaveLength(3));
    expect(released).toEqual(pressed.analyses.at(-1));
    expect(legsOf(released)).toEqual([
      { symbol: DEC_27C, quantity: -2 },
      { symbol: JAN_30C, quantity: 3 },
    ]);
    // And the legs are the ones the buttons leave.
    const twice = applyEdit(LISTING, applyEdit(LISTING, F4, 0, "strikeUp")?.legs ?? [], 0, "strikeUp");
    expect(moveToStrike(LISTING, F4, 0, 27)).toEqual(twice);
  });

  test("M9-04 5: releasing on the strike it came from asks for nothing", async () => {
    const fake = await shown();
    grab(25);
    moveTo(26);
    await act(async () => {});
    moveTo(25.1);
    release(25.1);
    await act(async () => {});
    expect(fake.analyses).toHaveLength(2);
    expect(chips()).toEqual(["−2 Dec18 25C", "+3 Jan15 30C"]);
    expect(fake.analyses.at(0)?.source).toEqual(OWN);
    const picker = screen.getByLabelText("Template") as HTMLSelectElement;
    expect(picker.selectedOptions[0]?.textContent).not.toBe("Edited legs");
  });

  test("M9-04 6: Escape during a drag restores the legs and the curve, with no request left pending", async () => {
    const fake = await shown();
    const asDrawn = renders.at(-1)?.text();
    const replies: ReturnType<typeof deferred<DecodedAnalysis>>[] = [];
    fake.reply = () => {
      const next = deferred<DecodedAnalysis>();
      replies.push(next);
      return next.promise;
    };
    grab(25);
    moveTo(27);
    expect(chips()).toEqual(["−2 Dec18 27C", "+3 Jan15 30C"]);
    expect(fake.analyses).toHaveLength(2);
    fireEvent.keyDown(window, { key: "Escape" });
    expect(chart().dataset.held).toBe("");
    expect(chart().dataset.handles).toBe("0@25 1@30");
    expect(chips()).toEqual(["−2 Dec18 25C", "+3 Jan15 30C"]);
    expect(renders.at(-1)?.text()).toBe(asDrawn);

    // The preview still out is not waited for: when it comes it is not
    // drawn and nothing is asked after it.
    const drawn = renders.length;
    const wider = f4();
    await act(async () =>
      replies[0]?.resolve({
        ...wider,
        curves: { ...wider.curves, horizon: wider.curves.horizon.map((v) => v + 50) },
      }),
    );
    expect(renders.length).toBe(drawn);
    expect(renders.at(-1)?.text()).toBe(asDrawn);
    expect(fake.analyses).toHaveLength(2);
    // The pointer moving on does nothing now.
    moveTo(28);
    release(28);
    await act(async () => {});
    expect(fake.analyses).toHaveLength(2);
    expect(chips()).toEqual(["−2 Dec18 25C", "+3 Jan15 30C"]);
    expect(fake.analyses[0]?.source).toEqual(OWN);
  });

  test("M9-04 6: release outside the chart restores the legs and the curve", async () => {
    const fake = await shown();
    const asDrawn = renders.at(-1)?.text();
    grab(30);
    moveTo(33);
    await act(async () => {});
    expect(chips()).toEqual(["−2 Dec18 25C", "+3 Jan15 33C"]);
    expect(ghosts()).toBe(1);
    // The pointer leaves the chart with the handle still held.
    fireEvent.mouseLeave(chart());
    expect(chart().dataset.held).toBe("1");
    fireEvent.mouseUp(document.body);
    expect(chart().dataset.held).toBe("");
    expect(chips()).toEqual(["−2 Dec18 25C", "+3 Jan15 30C"]);
    expect(chart().dataset.handles).toBe("0@25 1@30");
    expect(renders.at(-1)?.text()).toBe(asDrawn);
    await act(async () => {});
    expect(fake.analyses).toHaveLength(2);
    const picker = screen.getByLabelText("Template") as HTMLSelectElement;
    expect(picker.selectedOptions[0]?.textContent).not.toBe("Edited legs");
  });

  test("M9-04 7: a leg dragged onto another leg's contract nets with it", async () => {
    const fake = await shown([call(-2, DEC, 25), call(3, DEC, 30)]);
    expect(chips()).toEqual(["−2 Dec18 25C", "+3 Dec18 30C"]);
    grab(25);
    moveTo(30);
    // −2 and +3 are one leg of +1, and that is what is analysed.
    expect(chips()).toEqual(["+1 Dec18 30C"]);
    expect(legsOf(fake.analyses.at(-1))).toEqual([{ symbol: DEC_30C, quantity: 1 }]);
    // Dragged on past it, they are two legs again.
    moveTo(31);
    expect(chips()).toEqual(["−2 Dec18 31C", "+3 Dec18 30C"]);
    moveTo(30);
    await act(async () => {});
    const before = fake.analyses.length;
    release(30);
    await waitFor(() => expect(fake.analyses).toHaveLength(before + 1));
    expect(chips()).toEqual(["+1 Dec18 30C"]);
    expect(legsOf(fake.analyses.at(-1))).toEqual([{ symbol: DEC_30C, quantity: 1 }]);

    // As the strike buttons net them: the earlier place, never a zero.
    let pressed: { legs: DraftLeg[]; index: number | null } | null = {
      legs: named([call(-2, DEC, 25), call(3, DEC, 30)]),
      index: 0,
    };
    for (let i = 0; i < 5; i++) {
      pressed = pressed && applyEdit(LISTING, pressed.legs, pressed.index ?? 0, "strikeUp");
    }
    expect(moveToStrike(LISTING, named([call(-2, DEC, 25), call(3, DEC, 30)]), 0, 30)).toEqual(pressed);
    expect(pressed?.legs.map((l) => [l.symbol, l.leg.quantity])).toEqual([[DEC_30C, 1]]);
  });

  test("M9-04 7: netting to nothing removes both, and nothing is analysed", async () => {
    const fake = await shown([call(-3, DEC, 25), call(3, DEC, 30)]);
    grab(30);
    moveTo(25);
    expect(chips()).toEqual([]);
    await act(async () => {});
    expect(fake.analyses).toHaveLength(1);
    release(25);
    await act(async () => {});
    expect(chips()).toEqual([]);
    expect(screen.getByText(NO_LEGS)).toBeTruthy();
    expect(fake.analyses).toHaveLength(1);
    expect(moveToStrike(LISTING, named([call(-3, DEC, 25), call(3, DEC, 30)]), 1, 25)).toEqual({
      legs: [],
      index: null,
    });
  });

  test("M9-04 8: the UVXY fixture's preset can be dragged offline", async () => {
    const fake = await shown();
    // Nothing here is live: the preset is on screen as the fixture has it.
    expect(fake.analyses[0]?.source).toEqual(OWN);
    grab(30);
    moveTo(30.8);
    await act(async () => {});
    release(30.8);
    await waitFor(() => expect(fake.analyses).toHaveLength(3));
    for (const request of fake.analyses.slice(1)) {
      expect(request.source).toEqual({
        ...OWN,
        legs: [
          { symbol: DEC_25C, quantity: -2 },
          { symbol: JAN_31C, quantity: 3 },
        ],
      });
    }
    expect(chips()).toEqual(["−2 Dec18 25C", "+3 Jan15 31C"]);
    await waitFor(() => expect(chart().dataset.handles).toBe("0@25 1@31"));
    const picker = screen.getByLabelText("Template") as HTMLSelectElement;
    expect(picker.selectedOptions[0]?.textContent).toBe("Edited legs");
  });
});
