// @vitest-environment jsdom
// Plan unit M11-09: L3 and L4 on screen. The comparison row and its
// reasons, L4 offered only for a volatility ETP, the default model an
// underlying starts on, and both on the scoreboard. F4 is on UVXY, which is
// marked a volatility ETP; F1 is on TEST, which is not.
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
import type {
  AccountView,
  AnalysisView,
  AnalyzeRequest,
  DistributionKey,
  FixtureView,
} from "../src/bindings";
import type { Ipc } from "../src/ipc";
import { type DecodedAnalysis as Analysis, decodeAnalysis } from "../src/payload";
import { notOffered } from "../src/screen/Bars";
import {
  comparisonReasons,
  comparisonText,
  gateText,
} from "../src/screen/stats";
import { readBinary } from "./fixtures";
import { RecordingContext } from "./recording";

const FIXTURES = [
  { id: "test", underlying: "TEST" },
  { id: "uvxy", underlying: "UVXY" },
];

const UVXY: FixtureView = {
  id: "uvxy",
  fixtures: FIXTURES,
  underlying: "UVXY",
  spot: 23.41,
  asOf: "2026-11-27T21:00:00Z",
  asOfDate: "2026-11-27",
  presets: [{ id: "calendar_back_ratio", label: "Calendar back ratio 2:3", template: false, reason: null }],
  expiries: [],
};

const TEST: FixtureView = {
  id: "test",
  fixtures: FIXTURES,
  underlying: "TEST",
  spot: 100,
  asOf: "2026-11-18T21:00:00Z",
  asOfDate: "2026-11-18",
  presets: [{ id: "iron_condor", label: "Iron condor", template: false, reason: null }],
  expiries: [],
};

const ACCOUNT: AccountView = { environment: "paper", balances: null, liveTrading: false };

const f1 = () => decodeAnalysis(readBinary("f1_analysis.bin"));
const f4 = () => decodeAnalysis(readBinary("f4_analysis.bin"));

/** `analysis` as the shell would send it had the gate made L3 the default. */
function gated(analysis: Analysis): Analysis {
  const board = analysis.view.scoreboard;
  if (!board?.gate) throw new Error("the fixture's board has a gate");
  return {
    ...analysis,
    view: {
      ...analysis.view,
      defaultDistribution: "l3",
      scoreboard: {
        ...board,
        gate: { ...board.gate, l3IsDefault: true, statistic: 2.31 },
      },
    },
  };
}

/** Answers each fixture's analyses with `answers[fixture]`, under the model asked for. */
function fakeIpc(answers: Record<string, () => Analysis>) {
  const requests: AnalyzeRequest[] = [];
  const ipc: Ipc = {
    loadFixture: async (id) => (id === "test" ? TEST : UVXY),
    loadAccount: async () => ACCOUNT,
    loadChain: () =>
      Promise.reject({ kind: "data", message: "no chain in these tests" }),
    analyze: async (request) => {
      requests.push(request);
      const fixture =
        request.source.kind === "fixture" ? request.source.fixture : "uvxy";
      const answer = (answers[fixture] ?? f4)();
      const label =
        answer.view.comparison.find((m) => m.key === request.model.distribution)
          ?.label ?? "";
      return {
        ...answer,
        view: {
          ...answer.view,
          assumptions: { ...answer.view.assumptions, distribution: label },
        },
      };
    },
  };
  return { ipc, requests };
}

function stat(key: string): HTMLElement {
  const element = document.querySelector<HTMLElement>(`[data-stat="${key}"]`);
  if (!element) throw new Error(`no stat ${key}`);
  return element;
}

function distribution(): HTMLSelectElement {
  return screen.getByLabelText("Distribution") as HTMLSelectElement;
}

function offered(): string[] {
  return [...distribution().options].map((o) => o.value);
}

async function shown(fixtureId: string, answers: Record<string, () => Analysis>) {
  const fake = fakeIpc(answers);
  render(<App ipc={fake.ipc} fixtureId={fixtureId} />);
  await waitFor(() => expect(stat("popByModel")).toBeTruthy());
  return fake;
}

/** `view` with `key` unavailable for `reason`. */
function without(view: AnalysisView, key: DistributionKey, reason: string): AnalysisView {
  return {
    ...view,
    comparison: view.comparison.map((m) =>
      m.key === key ? { ...m, pop: null, reason } : m,
    ),
  };
}

beforeEach(() => {
  HTMLCanvasElement.prototype.getContext = function () {
    return new RecordingContext();
  } as unknown as typeof HTMLCanvasElement.prototype.getContext;
});

afterEach(cleanup);

describe("L3 and L4 selectable", () => {
  test("M11-09 1: the comparison row lists L3 and L4, each with a value or a reason", async () => {
    const { view } = f4();
    expect(view.comparison.map((m) => m.key)).toEqual(["l0", "l1", "l2", "l3", "l4"]);
    expect(comparisonText(view)).toMatch(/ · L3 \d+\.\d% · L4 \d+\.\d%$/);
    // Every model has a value: nothing to explain.
    expect(comparisonReasons(view)).toBeNull();

    await shown("uvxy", { uvxy: f4 });
    const row = stat("popByModel");
    expect(row.querySelector("dd")?.textContent).toBe(comparisonText(view));
    expect(row.querySelector("dd.detail")).toBeNull();
    cleanup();

    // Without a history L2, L3 and L4 have a dash, and the row says why.
    const bare = ["l2", "l3", "l4"].reduce(
      (v, key) => without(v, key as DistributionKey, "no_history"),
      view,
    );
    expect(comparisonText(bare)).toMatch(/ · L2 — · L3 — · L4 —$/);
    expect(comparisonReasons(bare)).toBe(
      "L2 no price history · L3 no price history · L4 no price history",
    );
    // L3 without a surface says that; a code with no wording is shown as it is.
    expect(comparisonReasons(without(view, "l3", "no_surface"))).toBe("L3 no vol surface");
    expect(comparisonReasons(without(view, "l2", "history_too_short"))).toBe(
      "L2 price history too short",
    );
    expect(comparisonReasons(without(view, "l2", "something_new"))).toBe("L2 something_new");

    const f4Bare = f4();
    await shown("uvxy", { uvxy: () => ({ ...f4Bare, view: bare }) });
    const detail = stat("popByModel").querySelector("dd.detail");
    expect(detail?.textContent).toBe(comparisonReasons(bare));
    // What could not be built is offered but cannot be chosen.
    for (const key of ["l2", "l3", "l4"]) {
      const option = [...distribution().options].find((o) => o.value === key);
      expect(option?.disabled).toBe(true);
    }
  });

  test("M11-09 2: L4 is offered only for an underlying marked a volatility ETP", async () => {
    // UVXY: all five.
    await shown("uvxy", { uvxy: f4 });
    expect(offered()).toEqual(["l0", "l1", "l2", "l3", "l4"]);
    expect([...distribution().options].every((o) => !o.disabled)).toBe(true);
    cleanup();

    // TEST: the shell gives L4 its reason; the control leaves it out, and
    // the row does not list a model that is not offered.
    const { view } = f1();
    const l4 = view.comparison.find((m) => m.key === "l4");
    expect(l4).toMatchObject({ pop: null, reason: "not_volatility_etp" });
    expect(notOffered(view)).toEqual(new Set(["l4"]));
    expect(notOffered(f4().view)).toEqual(new Set());
    // Before any analysis has said so, it is not offered either.
    expect(notOffered(null)).toEqual(new Set(["l4"]));

    await shown("test", { test: f1 });
    expect(offered()).toEqual(["l0", "l1", "l2", "l3"]);
    const text = stat("popByModel").querySelector("dd")?.textContent ?? "";
    expect(text).toBe(comparisonText(view));
    expect(text).toMatch(/ · L3 \d+\.\d%$/);
    expect(text).not.toContain("L4");
    expect(comparisonReasons(view)).toBeNull();
  });

  test("M11-09 3: an underlying starts on L3 only when its gate says so, and on L0 otherwise", async () => {
    // The fixtures' boards have not earned it: L0, and the board says why.
    const plain = await shown("uvxy", { uvxy: f4 });
    expect(f4().view.defaultDistribution).toBe("l0");
    expect(distribution().value).toBe("l0");
    expect(plain.requests.every((r) => r.model.distribution === "l0")).toBe(true);
    const gate = document.querySelector('[data-score="gate"]');
    expect(gate?.textContent).toBe(gateText(f4().view));
    expect(gate?.textContent).toMatch(
      /^L0 is this underlying's default: L3 has not scored better than L0 by more than chance explains \(statistic \d\.\d\d against 1\.645 over 34 shared origins \(at least 12 needed\)\)\.$/,
    );
    cleanup();

    // A board whose gate passes: the analysis is asked for again under L3.
    const earned = await shown("uvxy", { uvxy: () => gated(f4()) });
    await waitFor(() => expect(distribution().value).toBe("l3"));
    await waitFor(() =>
      expect(earned.requests.at(-1)?.model.distribution).toBe("l3"),
    );
    expect(earned.requests[0]?.model.distribution).toBe("l0");
    await waitFor(() =>
      expect(stat("pop").querySelector("dd")?.textContent).toBeTruthy(),
    );
    expect(document.querySelector('[data-score="gate"]')?.textContent).toMatch(
      /^L3 is this underlying's default: it has scored better than L0 by more than chance explains \(statistic 2\.31 /,
    );

    // A model picked by hand stays: the default does not take it back.
    const asked = earned.requests.length;
    fireEvent.change(distribution(), { target: { value: "l0" } });
    await waitFor(() =>
      expect(earned.requests.length).toBeGreaterThan(asked),
    );
    expect(earned.requests.at(-1)?.model.distribution).toBe("l0");
    await new Promise((resolve) => setTimeout(resolve, 20));
    expect(distribution().value).toBe("l0");
    expect(earned.requests.at(-1)?.model.distribution).toBe("l0");
  });

  test("M11-09 3: another underlying starts on its own default, not the last one's model", async () => {
    // UVXY has earned L3 here; TEST has not.
    const fake = await shown("uvxy", { uvxy: () => gated(f4()), test: f1 });
    await waitFor(() => expect(distribution().value).toBe("l3"));
    fireEvent.change(distribution(), { target: { value: "l4" } });
    await waitFor(() =>
      expect(fake.requests.at(-1)?.model.distribution).toBe("l4"),
    );

    // On to TEST, which has no L4 to offer: it starts on L0.
    fireEvent.change(screen.getByLabelText("Offline"), { target: { value: "test" } });
    await waitFor(() =>
      expect(fake.requests.at(-1)?.source).toMatchObject({ fixture: "test" }),
    );
    expect(
      fake.requests
        .filter((r) => r.source.kind === "fixture" && r.source.fixture === "test")
        .every((r) => r.model.distribution === "l0"),
    ).toBe(true);
    await waitFor(() => expect(offered()).toEqual(["l0", "l1", "l2", "l3"]));
    expect(distribution().value).toBe("l0");

    // And back: UVXY is asked for on L0, then moves to the L3 it earned.
    fireEvent.change(screen.getByLabelText("Offline"), { target: { value: "uvxy" } });
    await waitFor(() => expect(distribution().value).toBe("l3"));
    await waitFor(() =>
      expect(fake.requests.at(-1)).toMatchObject({
        source: { fixture: "uvxy" },
        model: { distribution: "l3" },
      }),
    );
  });

  test("M11-09 4: L3 and L4 have rows on the scoreboard, on the shared origins", async () => {
    const { view } = f4();
    const board = view.scoreboard;
    expect(board?.rows.map((r) => r.key).sort()).toEqual(["l0", "l1", "l2", "l3", "l4"]);

    await shown("uvxy", { uvxy: f4 });
    const table = screen.getByRole("table", { name: "Scoreboard" });
    const rows = within(table).getAllByRole("row").slice(1);
    const labelled = (label: string) => {
      const found = rows.find((r) => r.querySelector("th")?.textContent?.startsWith(label));
      if (!found) throw new Error(`no ${label} row`);
      return found;
    };
    const cell = (row: HTMLElement, key: string) =>
      row.querySelector(`[data-score="${key}"]`)?.textContent ?? "";
    const l3 = labelled("L3 calibrated");
    const l4 = labelled("L4 volatility ETP");
    // L3 is read from option prices, so it says where its scores start.
    expect(l3.querySelector("th")?.textContent).toBe("L3 calibrated scored from 2024");
    expect(l4.querySelector("th")?.textContent).toBe("L4 volatility ETP");
    // Both are scored over the origins every row has.
    const shared = String(board?.commonOrigins);
    expect(cell(l3, "origins")).toBe(shared);
    expect(Number(cell(l4, "origins"))).toBeGreaterThan(Number(shared));
    expect(Number(cell(l4, "shared"))).toBeGreaterThanOrEqual(Number(shared));
    expect(document.querySelector('[data-score="common"]')?.textContent).toContain(
      `Scores are over the ${shared} origins every model has.`,
    );
    cleanup();

    // TEST's board has L3 and no L4.
    await shown("test", { test: f1 });
    const labels = within(screen.getByRole("table", { name: "Scoreboard" }))
      .getAllByRole("row")
      .slice(1)
      .map((r) => r.querySelector("th")?.textContent ?? "");
    expect(labels.some((l) => l.startsWith("L3 calibrated"))).toBe(true);
    expect(labels.some((l) => l.startsWith("L4"))).toBe(false);
  });
});
