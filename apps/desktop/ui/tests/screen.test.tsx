// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeAll, describe, expect, test } from "vitest";
import { App } from "../src/App";
import { sameSource } from "../src/chain/rows";
import {
  type AccountView,
  type AnalyzeRequest,
  type FixtureView,
  STAT_DEFINITIONS,
} from "../src/bindings";
import type { Ipc } from "../src/ipc";
import { type DecodedAnalysis, decodeAnalysis } from "../src/payload";
import { readBinary } from "./fixtures";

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

/** The figures M1-06 maps from the account fixture. */
const PAPER_ACCOUNT: AccountView = {
  environment: "paper",
  balances: {
    netLiquidation: 48210.55,
    dayPnl: 184.25,
    cash: 21310.55,
    buyingPower: 96421.1,
    optionsBuyingPower: 18210.4,
  },
  liveTrading: false,
};

const BASE: Record<string, DecodedAnalysis> = {
  iron_condor: decodeAnalysis(readBinary("f1_analysis.bin")),
  straddle: decodeAnalysis(readBinary("f2_analysis.bin")),
};

/** What the shell would answer: the fixture payload, re-dated. */
function answer(request: AnalyzeRequest): DecodedAnalysis {
  const preset = request.source.kind === "fixture" ? request.source.preset : "live";
  const base = BASE[preset];
  if (!base) throw new Error(`no fixture payload for ${preset}`);
  const date = new Date(Date.UTC(2026, 10, 18 + request.evaluateDays));
  return {
    curves: base.curves,
    view: {
      ...base.view,
      evaluateDays: request.evaluateDays,
      evaluatedOn: date.toISOString().slice(0, 10),
    },
  };
}

interface Pending {
  request: AnalyzeRequest;
  release: () => void;
}

/** An Ipc that answers at once, or holds answers until the test releases them. */
function fakeIpc({ hold = false } = {}) {
  const requests: AnalyzeRequest[] = [];
  const pending: Pending[] = [];
  const ipc: Ipc = {
    loadFixture: async () => FIXTURE,
    loadAccount: async () => PAPER_ACCOUNT,
    loadChain: () => Promise.reject({ kind: "data", message: "no chain in these tests" }),
    analyze: (request) => {
      requests.push(request);
      if (!hold) return Promise.resolve(answer(request));
      return new Promise((resolve) => {
        pending.push({ request, release: () => resolve(answer(request)) });
      });
    },
  };
  return { ipc, requests, pending };
}

function stat(key: string): HTMLElement {
  const element = document.querySelector<HTMLElement>(`[data-stat="${key}"]`);
  if (!element) throw new Error(`no stat ${key}`);
  return element;
}

beforeAll(() => {
  // jsdom has no canvas; the chart simply skips drawing.
  HTMLCanvasElement.prototype.getContext = (() => null) as typeof HTMLCanvasElement.prototype.getContext;
});

afterEach(cleanup);

describe("main screen", () => {
  test("M0-17 1: choosing the iron condor shows four legs and F1's statistics", async () => {
    render(<App ipc={fakeIpc().ipc} />);
    const template = await screen.findByLabelText("Template");
    fireEvent.change(template, { target: { value: "straddle" } });
    await waitFor(() => expect(within(stat("maxProfit")).getByText("Unlimited")).toBeTruthy());

    fireEvent.change(template, { target: { value: "iron_condor" } });
    await waitFor(() => expect(within(stat("maxProfit")).getByText("+$150.00")).toBeTruthy());

    const chips = within(screen.getByRole("list", { name: "Legs" })).getAllByRole("listitem");
    expect(chips.map((c) => c.textContent)).toEqual([
      "+1 Dec18 90P",
      "−1 Dec18 95P",
      "−1 Dec18 105C",
      "+1 Dec18 110C",
    ]);
    const stats = screen.getByRole("complementary", { name: "Statistics" });
    expect(within(stats).getByText("74.4%")).toBeTruthy();
    expect(within(stats).getByText("+$150.00")).toBeTruthy();
    expect(within(stats).getByText("−$350.00")).toBeTruthy();
    expect(within(stats).getByText("93.50 · 106.50")).toBeTruthy();
  });

  test("M0-17 2: F2's max profit reads Unlimited", async () => {
    render(<App ipc={fakeIpc().ipc} />);
    fireEvent.change(await screen.findByLabelText("Template"), { target: { value: "straddle" } });
    await waitFor(() => expect(stat("maxProfit").querySelector("dd")?.textContent).toBe("Unlimited"));
    expect(stat("maxLoss").querySelector("dd")?.textContent).toBe("−$800.00");
    expect(stat("breakevens").querySelector("dd")?.textContent).toBe("92.00 · 108.00");
  });

  test("M0-17 3: the date control asks for each horizon and never shows a late stale answer", async () => {
    const { ipc, requests, pending } = fakeIpc({ hold: true });
    render(<App ipc={ipc} />);
    await waitFor(() => expect(pending).toHaveLength(1));
    act(() => pending.shift()?.release());
    const slider = await screen.findByLabelText("Evaluate at");
    await waitFor(() => expect((slider as HTMLInputElement).disabled).toBe(false));
    expect((slider as HTMLInputElement).max).toBe("30");

    for (const days of [10, 20, 30]) fireEvent.change(slider, { target: { value: String(days) } });
    expect(requests.map((r) => r.evaluateDays)).toEqual([0, 10, 20, 30]);
    const condor = { kind: "fixture", fixture: "test", preset: "iron_condor" } as const;
    expect(requests.every((r) => sameSource(r.source, condor))).toBe(true);

    // The newest answer arrives first; the older two resolve late.
    const [ten, twenty, thirty] = pending.splice(0);
    await act(async () => thirty?.release());
    const output = screen.getByLabelText("Evaluation date");
    await waitFor(() => expect(output.textContent).toBe("2026-12-18 · T+30"));
    await act(async () => {
      ten?.release();
      twenty?.release();
    });
    expect(output.textContent).toBe("2026-12-18 · T+30");
  });

  test("M0-17 4: hovering a statistic shows its definition from the bindings", async () => {
    render(<App ipc={fakeIpc().ipc} />);
    await waitFor(() => expect(within(stat("pop")).getByText("74.4%")).toBeTruthy());
    for (const key of ["pop", "maxLoss", "breakevens", "delta"] as const) {
      fireEvent.mouseEnter(stat(key));
      const tooltip = within(stat(key)).getByRole("tooltip");
      expect(tooltip.querySelector(".definition")?.textContent).toBe(STAT_DEFINITIONS[key]);
      expect(tooltip.querySelector(".assumptions")?.textContent).toContain("L0 lognormal");
      fireEvent.mouseLeave(stat(key));
      expect(within(stat(key)).queryByRole("tooltip")).toBeNull();
    }
  });

  test("M0-17 errors from the shell are shown, superseded ones are not", async () => {
    let calls = 0;
    const ipc: Ipc = {
      loadFixture: async () => FIXTURE,
      loadAccount: async () => PAPER_ACCOUNT,
      loadChain: () => Promise.reject({ kind: "data", message: "no chain in these tests" }),
      analyze: async (request) => {
        calls += 1;
        if (calls === 1) return answer(request);
        if (request.evaluateDays === 5) throw { kind: "superseded" };
        throw { kind: "invalid", message: "the horizon is after the options expire" };
      },
    };
    render(<App ipc={ipc} />);
    const slider = await screen.findByLabelText("Evaluate at");
    await waitFor(() => expect((slider as HTMLInputElement).disabled).toBe(false));
    fireEvent.change(slider, { target: { value: "5" } });
    await act(async () => {});
    expect(screen.queryByRole("alert")).toBeNull();
    fireEvent.change(slider, { target: { value: "6" } });
    expect((await screen.findByRole("alert")).textContent).toBe(
      "the horizon is after the options expire",
    );
  });
});
