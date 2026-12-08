// @vitest-environment jsdom
// Plan unit M10-01: path statistics in the stats column. Check numbers
// refer to docs/PLAN.md. The figures are the shell's own, generated through
// its `statistics` command into fixtures/ipc/.
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { App } from "../src/App";
import type {
  AccountView,
  AnalyzeRequest,
  FixtureView,
  StatisticsRequest,
  StatisticsView,
} from "../src/bindings";
import { STAT_DEFINITIONS } from "../src/bindings";
import type { Ipc } from "../src/ipc";
import { type DecodedAnalysis, decodeAnalysis } from "../src/payload";
import { StatsColumn } from "../src/screen/StatsColumn";
import { type PathFigures, WAITING, pathRows } from "../src/screen/stats";
import { readBinary, readJson } from "./fixtures";
import { RecordingContext } from "./recording";

const F1_STATS = readJson<StatisticsView>("f1_statistics.json");
const F2_STATS = readJson<StatisticsView>("f2_statistics.json");
const F2_TARGET_STATS = readJson<StatisticsView>("f2_target_statistics.json");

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

const f1 = () => decodeAnalysis(readBinary("f1_analysis.bin"));
const f2 = () => decodeAnalysis(readBinary("f2_analysis.bin"));

function presetOf(request: AnalyzeRequest): string {
  return request.source.kind === "fixture" ? request.source.preset : "";
}

/** A promise settled from outside, so a test decides when a reply arrives. */
function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

/**
 * Answers `analyze` with F1 or F2 by preset. `statistics` answers through
 * `answer`, which a test may replace to hold a reply back; by default F1's
 * or F2's own, F2's with its target when one is sent.
 */
function fakeIpc() {
  const calls: string[] = [];
  const asked: StatisticsRequest[] = [];
  const fake = {
    calls,
    asked,
    analysis: (request: AnalyzeRequest): Promise<DecodedAnalysis> =>
      Promise.resolve(presetOf(request) === "straddle" ? f2() : f1()),
    answer: (request: StatisticsRequest): Promise<StatisticsView> => {
      if (presetOf(request.analysis) !== "straddle") return Promise.resolve(F1_STATS);
      return Promise.resolve(request.target === null ? F2_STATS : F2_TARGET_STATS);
    },
    ipc: {} as Ipc,
  };
  fake.ipc = {
    loadFixture: async () => FIXTURE,
    loadAccount: async () => ACCOUNT,
    loadChain: () => Promise.reject({ kind: "data", message: "no chain in these tests" }),
    analyze: (request) => {
      calls.push("analyze");
      return fake.analysis(request);
    },
    statistics: (request) => {
      calls.push("statistics");
      asked.push(request);
      return fake.answer(request);
    },
  };
  return fake;
}

function stat(key: string): HTMLElement {
  const element = document.querySelector<HTMLElement>(`[data-stat="${key}"]`);
  if (!element) throw new Error(`no stat ${key}`);
  return element;
}

/** A stat's value: its first `dd`. */
function value(key: string): string {
  return stat(key).querySelector("dd")?.textContent ?? "";
}

function detail(key: string): string {
  return stat(key).querySelector("dd.detail")?.textContent ?? "";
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

/** Whether the chart has drawn a curve: a stroked path on some canvas. */
function curveDrawn(): boolean {
  return renders.some((ctx) => ctx.calls.some((c) => c.op === "stroke"));
}

async function shown(fake: ReturnType<typeof fakeIpc>, pop: string) {
  render(<App ipc={fake.ipc} />);
  await waitFor(() => expect(value("pop")).toBe(pop));
}

describe("path statistics in the stats column", () => {
  test("M10-01 7: the stats column shows P50, expected value and CVaR", async () => {
    const fake = fakeIpc();
    await shown(fake, "74.4%");
    await waitFor(() => expect(value("p50")).toBe("89.3%"));
    expect(detail("p50")).toBe("median 10 days to half max profit");
    expect(value("expectedValue")).toBe("+$50.64");
    expect(detail("expectedValue")).toBe("± $1.17 over 20,000 paths");
    expect(value("cvar")).toBe("−$350.00");
    // They sit in their own group, after the probabilities.
    const titles = [...document.querySelectorAll(".stats h2")].map((h) => h.textContent);
    expect(titles.slice(0, 3)).toEqual(["Probability", "Paths", "Outcome"]);
    expect(stat("p50").closest("section")?.getAttribute("aria-busy")).toBeNull();
    // Each explains itself like any other statistic.
    fireEvent.mouseEnter(stat("cvar"));
    expect(stat("cvar").querySelector(".definition")?.textContent).toBe(STAT_DEFINITIONS.cvar);
  });

  test("M10-01 2: the headline POP stays the analysis's closed form", async () => {
    const fake = fakeIpc();
    await shown(fake, "74.4%");
    await waitFor(() => expect(value("p50")).toBe("89.3%"));
    // The paths' own POP, 75.0%, is a check on it and is not shown.
    expect(F1_STATS.weighted.kind === "value" && F1_STATS.weighted.pop.value).toBeCloseTo(
      0.7499,
      4,
    );
    expect(value("pop")).toBe("74.4%");
    expect(document.querySelector(".stats")?.textContent).not.toContain("75.0%");
  });

  test("M10-01 7: the curves are drawn before `statistics` replies", async () => {
    const fake = fakeIpc();
    const analysis = deferred<DecodedAnalysis>();
    const reply = deferred<StatisticsView>();
    fake.analysis = () => analysis.promise;
    fake.answer = () => reply.promise;
    render(<App ipc={fake.ipc} />);
    await waitFor(() => expect(fake.calls).toEqual(["analyze"]));
    // Nothing is asked of the paths until the analysis is back.
    expect(fake.asked).toEqual([]);
    expect(document.querySelector('[data-stat="p50"]')).toBeNull();

    await act(async () => analysis.resolve(f1()));
    await waitFor(() => expect(fake.calls).toEqual(["analyze", "statistics"]));
    // The analysis is on screen, chart and figures, with the paths' rows
    // waiting.
    expect(value("pop")).toBe("74.4%");
    expect(curveDrawn()).toBe(true);
    expect(value("p50")).toBe(WAITING);
    expect(value("expectedValue")).toBe(WAITING);
    expect(value("cvar")).toBe(WAITING);
    expect(stat("p50").closest("section")?.getAttribute("aria-busy")).toBe("true");

    await act(async () => reply.resolve(F1_STATS));
    expect(value("p50")).toBe("89.3%");
    expect(value("cvar")).toBe("−$350.00");
  });

  test("M10-01: statistics are asked for with what the analysis was, and not again for a date", async () => {
    const fake = fakeIpc();
    await shown(fake, "74.4%");
    await waitFor(() => expect(fake.asked.length).toBe(1));
    expect(fake.asked[0]).toEqual({
      analysis: {
        source: { kind: "fixture", fixture: "test", preset: "iron_condor" },
        evaluateDays: 0,
        model: { dynamics: { kind: "stickyStrike" }, bandPoints: 15, distribution: "l0" },
      },
      // F1's default: half its $150 of max profit (M10-08).
      target: 75,
      limit: null,
    });
    // Moving the evaluation date re-runs the analysis, not the paths.
    const before = fake.calls.filter((c) => c === "analyze").length;
    fireEvent.change(document.querySelector("#evaluate-at") as HTMLInputElement, {
      target: { value: "5" },
    });
    await waitFor(() =>
      expect(fake.calls.filter((c) => c === "analyze").length).toBe(before + 1),
    );
    await act(async () => {});
    expect(fake.asked.length).toBe(1);
    expect(value("p50")).toBe("89.3%");
  });

  test("M10-01 4: F2 has no P50 and the panel offers a target", async () => {
    const fake = fakeIpc();
    await shown(fake, "74.4%");
    fireEvent.change(screen.getByLabelText("Template"), { target: { value: "straddle" } });
    await waitFor(() => expect(value("pop")).toBe("16.2%"));
    await waitFor(() => expect(value("p50")).toBe("Set a target"));
    expect(stat("p50").dataset.reason).toBe("unbounded_profit");
    expect(detail("p50")).toBe("Max profit is unlimited, so there is no half of it");
    // The rest of F2's figures stand.
    expect(value("expectedValue")).toBe("−$348.02");
    expect(value("target")).toBe("—");

    const box = screen.getByLabelText("Profit target") as HTMLInputElement;
    expect(box.value).toBe("");
    fireEvent.change(box, { target: { value: "200" } });
    // Nothing is sent while it is being typed.
    expect(fake.asked.at(-1)?.target).toBeNull();
    fireEvent.keyDown(box, { key: "Enter" });
    await waitFor(() => expect(fake.asked.at(-1)?.target).toBe(200));
    expect(presetOf(fake.asked.at(-1)!.analysis)).toBe("straddle");
    await waitFor(() => expect(value("target")).toBe("12.6%"));
    expect(detail("target")).toBe("reaching +$200.00 at a daily close");
    // Still no P50: a target is not half of an unlimited profit.
    expect(value("p50")).toBe("Set a target");

    // Something that is not an amount is marked and not sent.
    const sent = fake.asked.length;
    fireEvent.change(box, { target: { value: "lots" } });
    fireEvent.blur(box);
    expect(box.getAttribute("aria-invalid")).toBe("true");
    expect(fake.asked.length).toBe(sent);
    // An emptied box is no target.
    fireEvent.change(box, { target: { value: "" } });
    fireEvent.blur(box);
    await waitFor(() => expect(fake.asked.at(-1)?.target).toBeNull());
    await waitFor(() => expect(value("target")).toBe("—"));

    // Another strategy starts without the last one's target.
    fireEvent.change(box, { target: { value: "150" } });
    fireEvent.keyDown(box, { key: "Enter" });
    await waitFor(() => expect(fake.asked.at(-1)?.target).toBe(150));
    fireEvent.change(screen.getByLabelText("Template"), { target: { value: "iron_condor" } });
    await waitFor(() => expect(value("p50")).toBe("89.3%"));
    // It is back at F1's own default (M10-08), not the straddle's $150.
    expect(fake.asked.at(-1)?.target).toBe(75);
    expect((screen.getByLabelText("Profit target") as HTMLInputElement).value).toBe("75");
  });

  test("M10-01 6: choosing L1 asks for the paths reweighted, and a thin sample shows why in place of the figures", async () => {
    const fake = fakeIpc();
    const thin: StatisticsView = {
      ...F1_STATS,
      distribution: "l2",
      effectiveSample: 5.4,
      weighted: { kind: "unavailable", reason: "low_effective_sample" },
    };
    fake.answer = async (request) =>
      request.analysis.model.distribution === "l2" ? thin : F1_STATS;
    await shown(fake, "74.4%");
    await waitFor(() => expect(value("p50")).toBe("89.3%"));

    fireEvent.change(screen.getByLabelText("Distribution"), { target: { value: "l1" } });
    await waitFor(() => expect(fake.asked.at(-1)?.analysis.model.distribution).toBe("l1"));

    fireEvent.change(screen.getByLabelText("Distribution"), { target: { value: "l2" } });
    await waitFor(() => expect(fake.asked.at(-1)?.analysis.model.distribution).toBe("l2"));
    await waitFor(() => expect(value("expectedValue")).toBe("Sample too thin"));
    for (const key of ["expectedValue", "cvar", "target"]) {
      expect(stat(key).dataset.reason).toBe("low_effective_sample");
      expect(value(key)).toBe("Sample too thin");
    }
    expect(detail("expectedValue")).toBe("low_effective_sample: L2 leaves 5 of 20,000 paths");
    // No figure of the thin sample is on screen, touch included.
    expect(document.querySelector('[data-stat="touch"]')).toBeNull();
    expect(document.querySelector(".stats")?.textContent).not.toContain("+$50.64");
    // P50 counts every path equally, so it stands.
    expect(value("p50")).toBe("89.3%");
  });

  test("M10-01: a failed request says so, and a shell without the command shows no rows", async () => {
    const fake = fakeIpc();
    fake.answer = () => Promise.reject({ kind: "invalid", message: "cannot analyse: expires_today" });
    await shown(fake, "74.4%");
    await waitFor(() => expect(value("p50")).toBe("Unavailable"));
    expect(detail("p50")).toBe("cannot analyse: expires_today");
    expect(value("cvar")).toBe("Unavailable");
    // The analysis itself is untouched.
    expect(value("maxProfit")).toBe("+$150.00");
    expect(screen.queryByRole("alert")).toBeNull();
    cleanup();

    const { statistics: _, ...without } = fakeIpc().ipc;
    render(<App ipc={without} />);
    await waitFor(() => expect(value("pop")).toBe("74.4%"));
    expect(document.querySelector('[data-stat="p50"]')).toBeNull();
    expect([...document.querySelectorAll(".stats h2")].map((h) => h.textContent)).not.toContain(
      "Paths",
    );
  });
});

describe("the paths' rows", () => {
  const ready = (view: StatisticsView): PathFigures => ({ view, pending: false, error: null });

  test("M10-01 5: touch is listed per short strike", () => {
    const rows = pathRows(ready(F1_STATS), null);
    expect(rows.map((r) => r.key)).toEqual(["p50", "target", "expectedValue", "cvar", "touch"]);
    expect(rows.at(-1)?.value).toBe("95P 37.6% · 105C 38.6%");
    // F2 is short nothing: no touch row.
    expect(pathRows(ready(F2_STATS), null).map((r) => r.key)).not.toContain("touch");
  });

  test("M10-01: a chance is shown only beside the target it answers", () => {
    const rows = (target: number | null) =>
      pathRows(ready(F2_TARGET_STATS), target).find((r) => r.key === "target");
    expect(rows(200)?.value).toBe("12.6%");
    // The answer on screen is for $200; $300 is still on its way.
    expect(rows(300)?.value).toBe(WAITING);
    expect(rows(null)?.value).toBe("—");
  });

  test("M10-01: one day is one day, and no path reaching it has no median", () => {
    const p50 = (medianDays: number | null) =>
      pathRows(
        ready({
          ...F1_STATS,
          p50: { kind: "value", probability: { value: 0.5, error: 0.01 }, medianDays },
        }),
        null,
      )[0];
    expect(p50(1)?.detail).toBe("median 1 day to half max profit");
    expect(p50(null)?.detail).toBeUndefined();
    expect(p50(null)?.value).toBe("50.0%");
  });

  test("M10-01: the column alone shows the rows it is given and takes a target", () => {
    const targets: (number | null)[] = [];
    render(
      <StatsColumn
        view={f2().view}
        paths={ready(F2_STATS)}
        target={null}
        onTarget={(t) => targets.push(t)}
      />,
    );
    const box = screen.getByLabelText("Profit target");
    fireEvent.change(box, { target: { value: "$250" } });
    fireEvent.blur(box);
    expect(targets).toEqual([250]);
    // A loss is no target: the field refuses it (M10-08).
    fireEvent.change(box, { target: { value: "-100" } });
    fireEvent.keyDown(box, { key: "Enter" });
    expect(targets).toEqual([250]);
  });
});
