// @vitest-environment jsdom
// Plan unit M8-07: rates from FRED, in the Settings drawer and the
// assumptions tooltip. Check numbers refer to docs/PLAN.md. What a fetch
// does in the shell is `apps/desktop/src-tauri/tests/m8_07_fred_rates.rs`.
//
// The key typed here is made up for the test.
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { useState } from "react";
import { afterEach, describe, expect, test } from "vitest";
import type { AnalysisView, SaveFredKeyRequest, SettingsView } from "../src/bindings";
import type { SettingsIpc } from "../src/ipc";
import { decodeAnalysis } from "../src/payload";
import { OWN_RATES_FIRST, Settings } from "../src/screen/Settings";
import { ratesLine } from "../src/screen/stats";
import { readBinary } from "./fixtures";

const KEY = "abcdef0123456789abcdef0123456789";

const START: SettingsView = {
  environment: "paper",
  paperKeys: true,
  liveKeys: false,
  connected: true,
  nextEnvironment: "paper",
  needsKeys: false,
  fredKey: false,
  rates: { source: "builtIn", asOf: "2026-12-02", problem: null },
};

const FETCHED: SettingsView["rates"] = { source: "fred", asOf: "2026-12-04", problem: null };

/** A shell in memory: what each fetch answers with, and what was asked. */
function fake(start: SettingsView, fetches: SettingsView["rates"][]) {
  let view = start;
  const saved: SaveFredKeyRequest[] = [];
  let updates = 0;
  const fetch = () => {
    view = { ...view, rates: fetches.shift() ?? view.rates };
    return view;
  };
  const ipc: SettingsIpc = {
    get: async () => view,
    saveKeys: async () => view,
    chooseEnvironment: async () => view,
    saveFredKey: async (request) => {
      saved.push(request);
      view = { ...view, fredKey: true };
      return fetch();
    },
    updateRates: async () => {
      updates += 1;
      if (!view.fredKey) throw { kind: "invalid", message: "Save a FRED API key to update the rates." };
      return fetch();
    },
  };
  return { ipc, saved, updates: () => updates };
}

/** The drawer on `shell`, kept on whatever view the shell last gave. */
function Drawer({ shell, start }: { shell: ReturnType<typeof fake>; start: SettingsView }) {
  const [view, setView] = useState(start);
  return <Settings ipc={shell.ipc} view={view} problem={null} onView={setView} onClose={() => {}} />;
}


function open(start: SettingsView, fetches: SettingsView["rates"][] = []) {
  const shell = fake(start, fetches);
  render(<Drawer shell={shell} start={start} />);
  const form = screen.getByRole("form", { name: "Risk-free rates" });
  return { shell, form };
}

const stat = (form: HTMLElement, name: string) =>
  form.querySelector(`[data-settings="${name}"]`)?.textContent ?? null;

afterEach(cleanup);

describe("rates from FRED in Settings", () => {
  // Check 8, the drawer's half.
  test("M8-07 8: without a key the built-in table is named and nothing can be fetched", () => {
    const { shell, form } = open(START);
    expect(stat(form, "rates")).toBe("Built-in table (assumed) of 2026-12-02");
    expect(stat(form, "fredKey")).toBe("None saved");
    const update = within(form).getByRole("button", { name: "Update rates now" }) as HTMLButtonElement;
    expect(update.disabled).toBe(true);
    const save = within(form).getByRole("button", { name: "Save FRED key" }) as HTMLButtonElement;
    expect(save.disabled).toBe(true);
    fireEvent.click(update);
    expect(shell.updates()).toBe(0);
  });

  // Check 3, the drawer's half; check 7: the form forgets the key.
  test("M8-07 3, 7: saving a key sends it once, forgets it and shows FRED's table and its date", async () => {
    const { shell, form } = open(START, [FETCHED]);
    const input = within(form).getByLabelText(/FRED API key/) as HTMLInputElement;
    expect(input.type).toBe("password");
    fireEvent.change(input, { target: { value: KEY } });
    fireEvent.click(within(form).getByRole("button", { name: "Save FRED key" }));
    await waitFor(() => expect(stat(form, "rates")).toBe("FRED of 2026-12-04"));
    expect(shell.saved).toEqual([{ key: KEY }]);
    expect(input.value).toBe("");
    expect(stat(form, "fredKey")).toBe("Saved in the keychain");
    expect(within(form).getByRole("status").textContent).toBe("Updated: FRED of 2026-12-04.");
    expect(document.body.innerHTML).not.toContain(KEY);
    expect(within(form).getByRole("button", { name: "Replace FRED key" })).toBeTruthy();
  });

  // Check 6, the drawer's half: the request from Settings.
  test("M8-07 6: with a key saved, the rates are fetched when asked and only then", async () => {
    const { shell, form } = open({ ...START, fredKey: true, rates: FETCHED }, [
      { ...FETCHED, asOf: "2026-12-07" },
    ]);
    expect(shell.updates()).toBe(0);
    fireEvent.click(within(form).getByRole("button", { name: "Update rates now" }));
    await waitFor(() => expect(stat(form, "rates")).toBe("FRED of 2026-12-07"));
    expect(shell.updates()).toBe(1);
    expect(shell.saved).toEqual([]);
  });

  // Check 5, the drawer's half.
  test("M8-07 5: a fetch that fails says the rates were not updated and why, and the table stands", async () => {
    const problem = "The rates were not updated: FRED could not be reached for DGS1MO: timed out";
    const { form } = open({ ...START, fredKey: true, rates: FETCHED }, [{ ...FETCHED, problem }, FETCHED]);
    const update = within(form).getByRole("button", { name: "Update rates now" });
    fireEvent.click(update);
    await waitFor(() => expect(stat(form, "ratesProblem")).toBe(problem));
    expect(stat(form, "rates")).toBe("FRED of 2026-12-04");
    expect(within(form).queryByRole("status")).toBeNull();
    // The next one that works clears it.
    fireEvent.click(update);
    await waitFor(() => expect(stat(form, "ratesProblem")).toBeNull());
    expect(within(form).getByRole("status").textContent).toBe("Updated: FRED of 2026-12-04.");
  });

  // Check 4, the drawer's half.
  test("M8-07 4: your own table is named, with a note that it comes first", () => {
    const { form } = open({ ...START, fredKey: true, rates: { source: "yours", asOf: "2026-11-20", problem: null } });
    expect(stat(form, "rates")).toBe("Your rates.json of 2026-11-20");
    expect(form.textContent).toContain(OWN_RATES_FIRST);
  });
});

describe("rates from FRED in the assumptions", () => {
  // Check 3, the tooltip's half.
  test("M8-07 3: the tooltip reads FRED with the observation date", () => {
    const view = decodeAnalysis(readBinary("live_f4_analysis.bin")).view;
    const rates = view.assumptions.rates!;
    // Generated on a shell with no key and no rates.json.
    expect(rates.source).toBe("builtIn");
    const fred: AnalysisView = {
      ...view,
      assumptions: {
        ...view.assumptions,
        rates: {
          ...rates,
          source: "fred",
          asOf: "2026-12-04",
          flags: [],
          whyAssumed: null,
          tenors: [
            { ...rates.tenors[0]!, rate: 0.0428 },
            { ...rates.tenors[1]!, rate: 0.0424 },
          ],
        },
      },
    };
    expect(ratesLine(fred)).toEqual(["rate Dec18 4.28%, Jan15 4.24% (FRED of 2026-12-04)"]);
    const stale = { ...fred, assumptions: { ...fred.assumptions, rates: { ...fred.assumptions.rates!, flags: ["stale_rates"] } } };
    expect(ratesLine(stale)).toEqual(["rate Dec18 4.28%, Jan15 4.24% (FRED of 2026-12-04, stale)"]);
  });
});
