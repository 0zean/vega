// @vitest-environment jsdom
// Plan unit M2-11: model controls, the IV band and the ghost curve, on F4.
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { App } from "../src/App";
import type { AccountView, AnalyzeRequest, FixtureView } from "../src/bindings";
import { type Viewport, chartModel } from "../src/chart/model";
import { THEME, drawBand, layout, renderChart } from "../src/chart/render";
import type { Ipc } from "../src/ipc";
import { decodeAnalysis } from "../src/payload";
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

function f4() {
  return decodeAnalysis(readBinary("f4_analysis.bin"));
}

/** An Ipc that answers every analysis with F4 and records the requests. */
function fakeIpc() {
  const requests: AnalyzeRequest[] = [];
  const ipc: Ipc = {
    loadFixture: async () => UVXY,
    loadAccount: async () => ACCOUNT,
    loadChain: () => Promise.reject({ kind: "data", message: "no chain in these tests" }),
    analyze: async (request) => {
      requests.push(request);
      return f4();
    },
  };
  return { ipc, requests };
}

function stat(key: string): HTMLElement {
  const element = document.querySelector<HTMLElement>(`[data-stat="${key}"]`);
  if (!element) throw new Error(`no stat ${key}`);
  return element;
}

/** Every chart render's recording, newest last. */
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
  await waitFor(() => expect(stat("maxLoss").querySelector("dd")?.textContent).toBe("−$148.28"));
  return fake;
}

describe("model controls, band and ghost", () => {
  test("M2-11 the F4 payload carries its band and the plan's figures", () => {
    const { view, curves } = f4();
    expect(view.bandPoints).toBe(15);
    expect(curves.band?.low).toHaveLength(view.points);
    expect(curves.band?.high).toHaveLength(view.points);
    expect(view.maxLoss).toMatchObject({ kind: "bounded" });
    expect(view.breakevens.map((b) => b.toFixed(4))).toEqual(["21.3700", "27.7409", "37.7674"]);
  });

  test("M2-11 1: changing the vol-dynamics control issues analyze with that model", async () => {
    const { requests } = await showF4();
    expect(requests.at(-1)?.model).toEqual({
      dynamics: { kind: "stickyStrike" },
      bandPoints: 15,
      distribution: "l0",
    });
    const control = screen.getByLabelText("Vol dynamics");

    fireEvent.change(control, { target: { value: "termRoll" } });
    await waitFor(() => expect(requests.at(-1)?.model.dynamics).toEqual({ kind: "termRoll" }));

    fireEvent.change(control, { target: { value: "spotVolBeta" } });
    await waitFor(() =>
      expect(requests.at(-1)?.model.dynamics).toEqual({ kind: "spotVolBeta", beta: 0.9 }),
    );
    fireEvent.change(screen.getByLabelText("Spot-vol beta"), { target: { value: "-0.4" } });
    await waitFor(() =>
      expect(requests.at(-1)?.model.dynamics).toEqual({ kind: "spotVolBeta", beta: -0.4 }),
    );

    fireEvent.change(control, { target: { value: "manual" } });
    fireEvent.change(await screen.findByLabelText("Vol offset 2027-01-15"), { target: { value: "5" } });
    await waitFor(() =>
      expect(requests.at(-1)?.model.dynamics).toEqual({
        kind: "manual",
        offsets: [{ expiry: "2027-01-15", points: 5 }],
      }),
    );

    fireEvent.change(screen.getByLabelText("IV band"), { target: { value: "10" } });
    await waitFor(() => expect(requests.at(-1)?.model.bandPoints).toBe(10));
    expect(requests.every((r) => r.source.kind === "fixture")).toBe(true);
  });

  test("M2-11 2: the band layer's draw calls for F4 equal the committed snapshot", async () => {
    const model = chartModel(f4());
    expect(model.band).toBeDefined();
    const ctx = new RecordingContext();
    drawBand(ctx, layout(model, VIEWPORT), model);
    const text = ctx.text();
    await expect(text).toMatchFileSnapshot("__snapshots__/m2_11_f4_band_draw_calls.txt");

    // The full chart draws exactly that layer.
    const full = new RecordingContext();
    renderChart(full, model, VIEWPORT);
    expect(full.text()).toContain(text);
  });

  test("M2-11 3: max loss reads the base figure over its range across IV scenarios", async () => {
    await showF4();
    const loss = stat("maxLoss");
    const [value, detail] = Array.from(loss.querySelectorAll("dd")).map((d) => d.textContent);
    expect(value).toBe("−$148.28");
    expect(detail).toBe("−$294.73 to −$113.85 across IV scenarios");
    // Unlimited upside has no range to show.
    expect(Array.from(stat("maxProfit").querySelectorAll("dd")).map((d) => d.textContent)).toEqual([
      "Unlimited",
    ]);
  });

  test("M2-11 4: the Greeks table has rows for Dec, Jan and net", async () => {
    await showF4();
    const table = screen.getByRole("table", { name: "Greeks by expiry" });
    const rows = within(table).getAllByRole("row").slice(1);
    expect(rows.map((r) => within(r).getByRole("rowheader").textContent)).toEqual([
      "Dec18",
      "Jan15",
      "Net",
    ]);
    const vega = rows.map((r) => r.querySelectorAll("td")[3]?.textContent);
    expect(vega).toEqual(["−4.43", "+9.15", "+4.72"]);
    expect(screen.getByText("Tenor-weighted vega +1.86")).toBeTruthy();
  });

  test("M2-11 5: the ghost curve is drawn while a what-if is active and absent otherwise", async () => {
    await showF4();
    const ghostStrokes = () =>
      (renders.at(-1)?.calls ?? []).filter((c) => c.op === "strokeStyle=" && c.args[0] === THEME.ghost)
        .length;
    await waitFor(() => expect(renders.length).toBeGreaterThan(0));
    expect(ghostStrokes()).toBe(0);

    const toggle = screen.getByRole("button", { name: "What-if" });
    fireEvent.click(toggle);
    await waitFor(() => expect(ghostStrokes()).toBe(1));
    expect(toggle.getAttribute("aria-pressed")).toBe("true");
    expect(screen.getByText("Before the what-if")).toBeTruthy();

    // It stays while the what-if changes the model.
    fireEvent.change(screen.getByLabelText("Vol dynamics"), { target: { value: "termRoll" } });
    await waitFor(() => expect(ghostStrokes()).toBe(1));

    fireEvent.click(screen.getByRole("button", { name: "End what-if" }));
    await waitFor(() => expect(ghostStrokes()).toBe(0));
    expect(screen.queryByText("Before the what-if")).toBeNull();
  });
});
