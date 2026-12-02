// @vitest-environment jsdom
// Plan unit M2-12 check 7: a live analysis names the market model behind it.
import { cleanup, fireEvent, render, waitFor, within } from "@testing-library/react";
import { afterEach, beforeAll, describe, expect, test } from "vitest";
import type { AnalysisView } from "../src/bindings";
import { decodeAnalysis } from "../src/payload";
import { StatsColumn } from "../src/screen/StatsColumn";
import { marketLine, ratesLine } from "../src/screen/stats";
import { readBinary } from "./fixtures";

function liveF4(): AnalysisView {
  return decodeAnalysis(readBinary("live_f4_analysis.bin")).view;
}

beforeAll(() => {
  HTMLCanvasElement.prototype.getContext = (() => null) as typeof HTMLCanvasElement.prototype.getContext;
});

afterEach(cleanup);

function tooltipOf(container: HTMLElement, key: string): string {
  const stat = container.querySelector<HTMLElement>(`[data-stat="${key}"]`);
  if (!stat) throw new Error(`no stat ${key}`);
  fireEvent.mouseEnter(stat);
  return within(stat).getByRole("tooltip").querySelector(".assumptions")?.textContent ?? "";
}

describe("market model in the assumptions", () => {
  test("M2-12 7: a live analysis names the pricer, the surface by expiry and each carry", async () => {
    const view = liveF4();
    const { container } = render(<StatsColumn view={view} />);
    await waitFor(() => expect(container.querySelector('[data-stat="maxLoss"]')).toBeTruthy());
    const line = tooltipOf(container, "maxLoss");
    expect(line).toContain("Leisen–Reimer");
    expect(line).toContain("eSSVI surface: Dec18 fitted, Jan15 fitted");
    expect(line).toContain("carry Dec18 −1.00%, Jan15 +0.24%");
  });

  test("M2-12 7: an assumed carry and a fallback smile are marked", () => {
    const view = liveF4();
    const market = view.assumptions.market ?? [];
    const marked: AnalysisView = {
      ...view,
      assumptions: {
        ...view.assumptions,
        market: [
          { ...market[0]!, carryAssumed: true, carryYield: 0 },
          { ...market[1]!, quality: "fallback" },
        ],
      },
    };
    expect(marketLine(marked)).toEqual([
      "eSSVI surface: Dec18 fitted, Jan15 fallback",
      "carry Dec18 0.00% (assumed), Jan15 +0.24%",
    ]);
  });

  test("M2-12 7: a fixture's flat parameters add nothing", () => {
    const f1 = decodeAnalysis(readBinary("f1_analysis.bin")).view;
    expect(f1.assumptions.market).toBeNull();
    expect(marketLine(f1)).toEqual([]);
  });
});

describe("rate table in the assumptions", () => {
  test("M8-01 3: the live tooltip shows the rate at each expiry and the table's date", async () => {
    const view = liveF4();
    const rates = view.assumptions.rates;
    // Generated on a shell with no rates.json: the built-in table, 4% flat.
    expect(rates?.asOf).toBe("2026-12-02");
    expect(rates?.tenors.map((t) => [t.expiry, t.days, t.rate])).toEqual([
      ["2026-12-18", 21, 0.04],
      ["2027-01-15", 49, 0.04],
    ]);
    const { container } = render(<StatsColumn view={view} />);
    await waitFor(() => expect(container.querySelector('[data-stat="maxLoss"]')).toBeTruthy());
    expect(tooltipOf(container, "maxLoss")).toContain(
      "rate Dec18 4.00%, Jan15 4.00% (table of 2026-12-02, assumed)",
    );
  });

  test("M8-01 2, 4: your own table is not marked, and an old one is marked stale", () => {
    const view = liveF4();
    const rates = view.assumptions.rates!;
    const with_ = (flags: string[], tenors = rates.tenors): AnalysisView => ({
      ...view,
      assumptions: { ...view.assumptions, rates: { ...rates, flags, tenors } },
    });
    const sloped = [
      { ...rates.tenors[0]!, rate: 0.0431 },
      { ...rates.tenors[1]!, rate: 0.0418 },
    ];
    expect(ratesLine(with_([], sloped))).toEqual([
      "rate Dec18 4.31%, Jan15 4.18% (table of 2026-12-02)",
    ]);
    expect(ratesLine(with_(["stale_rates"]))).toEqual([
      "rate Dec18 4.00%, Jan15 4.00% (table of 2026-12-02, stale)",
    ]);
    expect(ratesLine(with_(["assumed", "stale_rates"]))).toEqual([
      "rate Dec18 4.00%, Jan15 4.00% (table of 2026-12-02, assumed, stale)",
    ]);
  });

  test("M8-01: a fixture's own rate adds nothing", () => {
    const f1 = decodeAnalysis(readBinary("f1_analysis.bin")).view;
    expect(f1.assumptions.rates).toBeNull();
    expect(ratesLine(f1)).toEqual([]);
  });
});
