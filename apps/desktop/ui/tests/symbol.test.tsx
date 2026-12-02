// @vitest-environment jsdom
// Plan unit M9-01: a symbol typed into the symbol bar loads its live
// chain. Check numbers refer to docs/PLAN.md. The shell's side of checks 2
// and 4 is `apps/desktop/src-tauri/tests/m9_01_symbol.rs`.
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeAll, describe, expect, test } from "vitest";
import { App, NO_LEGS } from "../src/App";
import type {
  AccountView,
  AnalyzeRequest,
  ChainRequest,
  ChainView,
  FixtureView,
  HedgeView,
  TicketView,
} from "../src/bindings";
import type { Ipc, TradingIpc } from "../src/ipc";
import { decodeAnalysis } from "../src/payload";
import { NO_KEYS } from "../src/screen/Bars";
import { readBinary, readJson } from "./fixtures";

const UVXY: ChainView = { ...readJson<ChainView>("chain.json"), nonstandard: [] };
const SPY: ChainView = {
  ...UVXY,
  underlying: "SPY",
  spot: 512.34,
  asOf: "2026-11-27T20:59:30Z",
};
const HEDGE = readJson<HedgeView>("f4_held_hedge.json");
const TICKET = readJson<TicketView>("f4_ticket.json");
const WITH_KEYS = readJson<AccountView>("account.json");
const NO_KEYS_ACCOUNT: AccountView = { environment: "paper", balances: null, liveTrading: false };

const FIXTURES = [
  { id: "test", underlying: "TEST" },
  { id: "uvxy", underlying: "UVXY" },
];

function fixture(id: string): FixtureView {
  return id === "uvxy"
    ? {
        id,
        fixtures: FIXTURES,
        underlying: "UVXY",
        spot: 23.41,
        asOf: "2026-11-27T21:00:00Z",
        asOfDate: "2026-11-27",
        presets: [{ id: "calendar_back_ratio", label: "Calendar back ratio 2:3", template: false, reason: null }],
        expiries: [],
      }
    : {
        id,
        fixtures: FIXTURES,
        underlying: "TEST",
        spot: 100,
        asOf: "2026-11-18T21:00:00Z",
        asOfDate: "2026-11-18",
        presets: [{ id: "iron_condor", label: "Iron condor", template: false, reason: null }],
        expiries: [],
      };
}

const UNKNOWN = "no chain listed for ZZZZ";

function fakeIpc(account: AccountView = WITH_KEYS) {
  const chains: ChainRequest[] = [];
  const analyses: AnalyzeRequest[] = [];
  const fixtures: string[] = [];
  const trading: TradingIpc = {
    ticket: async () => TICKET,
    reviewOrder: async () => {
      throw new Error("review is not part of these tests");
    },
    submitOrder: async () => {
      throw new Error("nothing is submitted here");
    },
    cancelOrder: async () => {},
    orderStatus: async () => {
      throw new Error("no orders");
    },
    openOrders: async () => ({ orders: [], journalProblem: null, fills: 0 }),
    resolveOrder: async () => {
      throw new Error("nothing is unresolved here");
    },
    enableLiveTrading: async () => {},
  };
  const ipc: Ipc = {
    loadFixture: async (id) => {
      fixtures.push(id);
      return fixture(id);
    },
    loadAccount: async () => account,
    loadChain: async (request) => {
      chains.push(request);
      if (account.balances === null) throw { kind: "data", message: "no API keys are saved for paper" };
      if (request.underlying === "SPY") return SPY;
      if (request.underlying === "UVXY") return UVXY;
      throw { kind: "data", message: `no chain listed for ${request.underlying}` };
    },
    analyze: async (request) => {
      analyses.push(request);
      return request.source.kind === "live"
        ? decodeAnalysis(readBinary("live_analysis.bin"))
        : decodeAnalysis(readBinary("f1_analysis.bin"));
    },
    hedge: async () => HEDGE,
    trading,
  };
  return { ipc, chains, analyses, fixtures };
}

function symbolBar(): HTMLElement {
  const bar = document.querySelector<HTMLElement>(".symbol-bar");
  if (!bar) throw new Error("no symbol bar");
  return bar;
}

function symbolBox(): HTMLInputElement {
  return within(symbolBar()).getByLabelText("Symbol") as HTMLInputElement;
}

/** Types `text` into the symbol box and presses Enter. */
function enter(text: string) {
  const box = symbolBox();
  fireEvent.change(box, { target: { value: text } });
  const form = box.closest("form");
  if (!form) throw new Error("the symbol box is in no form");
  fireEvent.submit(form);
}

async function shown(fake: ReturnType<typeof fakeIpc>) {
  render(<App ipc={fake.ipc} />);
  await screen.findByLabelText("Symbol");
}

/** UVXY's live chain on screen, entered in the symbol bar. */
async function onUvxy(fake: ReturnType<typeof fakeIpc>) {
  await shown(fake);
  enter("UVXY");
  await waitFor(() => expect(within(symbolBar()).getByText("Live chain")).toBeTruthy());
}

beforeAll(() => {
  HTMLCanvasElement.prototype.getContext = (() =>
    null) as typeof HTMLCanvasElement.prototype.getContext;
});

afterEach(cleanup);

describe("symbol entry", () => {
  test("M9-01 1: typing SPY and Enter loads SPY's chain and shows its spot and as-of", async () => {
    const fake = fakeIpc();
    await shown(fake);
    // An offline fixture until then.
    expect(within(symbolBar()).getByText("TEST")).toBeTruthy();
    expect(fake.chains).toHaveLength(0);

    enter("SPY");
    await waitFor(() => expect(within(symbolBar()).getByText("SPY")).toBeTruthy());
    expect(fake.chains).toEqual([{ underlying: "SPY", includeNonstandard: false }]);
    const bar = symbolBar();
    expect(within(bar).getByText("512.34")).toBeTruthy();
    expect(within(bar).getByText("as of 2026-11-27 20:59 UTC")).toBeTruthy();
    expect(within(bar).getByText("Live chain")).toBeTruthy();
    expect(within(bar).queryByText("TEST")).toBeNull();
    // The box is empty again for the next symbol.
    expect(symbolBox().value).toBe("");
    // Nothing is analysed until there are legs, and the screen says so.
    expect(screen.getByText(NO_LEGS)).toBeTruthy();
    expect(within(screen.getByRole("list", { name: "Legs" })).queryAllByRole("listitem")).toHaveLength(0);
  });

  test("M9-01 1: a symbol typed in lower case with spaces is asked for in upper case", async () => {
    const fake = fakeIpc();
    await shown(fake);
    enter("  spy ");
    await waitFor(() => expect(fake.chains).toHaveLength(1));
    expect(fake.chains[0]).toEqual({ underlying: "SPY", includeNonstandard: false });
    // Enter on an empty box asks for nothing.
    await waitFor(() => expect(symbolBox().value).toBe(""));
    enter("   ");
    expect(fake.chains).toHaveLength(1);
  });

  test("M9-01 1: the chain drawer opens on the symbol entered", async () => {
    const fake = fakeIpc();
    await shown(fake);
    enter("SPY");
    await waitFor(() => expect(within(symbolBar()).getByText("SPY")).toBeTruthy());
    fireEvent.click(screen.getByRole("button", { name: "Chain" }));
    const status = await screen.findByLabelText("Chain status");
    expect(within(status).getByText("SPY")).toBeTruthy();
    expect(fake.chains.at(-1)?.underlying).toBe("SPY");
  });

  test("M9-01 2: with no keys the symbol box says why, and the fixtures are offered under Offline", async () => {
    const fake = fakeIpc(NO_KEYS_ACCOUNT);
    await shown(fake);
    await waitFor(() => expect(symbolBox().disabled).toBe(true));
    expect(symbolBox().title).toBe(NO_KEYS);
    expect(within(symbolBar()).getByText(NO_KEYS)).toBeTruthy();
    expect(fake.chains).toHaveLength(0);

    const offline = within(symbolBar()).getByLabelText("Offline") as HTMLSelectElement;
    const group = offline.querySelector("optgroup");
    expect(group?.label).toBe("Offline");
    expect(Array.from(group?.querySelectorAll("option") ?? []).map((o) => o.value)).toEqual([
      "test",
      "uvxy",
    ]);
    expect(offline.value).toBe("test");

    // And they load: the other fixture replaces this one.
    fireEvent.change(offline, { target: { value: "uvxy" } });
    await waitFor(() => expect(within(symbolBar()).getByText("UVXY")).toBeTruthy());
    expect(fake.fixtures).toEqual(["test", "uvxy"]);
    expect(within(symbolBar()).getByText("Offline · synthetic fixture")).toBeTruthy();
  });

  test("M9-01 2: with keys the box is open and nothing is said about keys", async () => {
    const fake = fakeIpc();
    await shown(fake);
    await waitFor(() => expect(screen.getByText(/Net liq/)).toBeTruthy());
    expect(symbolBox().disabled).toBe(false);
    expect(within(symbolBar()).queryByText(NO_KEYS)).toBeNull();
    // The fixtures are under Offline here too.
    expect(within(symbolBar()).getByLabelText("Offline")).toBeTruthy();
  });

  test("M9-01 3: changing symbol clears the legs, the ticket and the explorer", async () => {
    const fake = fakeIpc();
    await onUvxy(fake);
    fireEvent.click(screen.getByRole("button", { name: "Chain" }));
    await screen.findByRole("grid", { name: "Option chain" });
    fireEvent.click(screen.getByRole("button", { name: "Buy Dec18 25C at 1.65" }));
    fireEvent.click(screen.getByRole("button", { name: "Sell Dec18 30C at 0.55" }));
    fireEvent.click(screen.getByRole("button", { name: "Close chain" }));
    await waitFor(() =>
      expect(within(screen.getByRole("list", { name: "Live legs" })).getAllByRole("listitem")).toHaveLength(2),
    );
    // The explorer and the ticket, both open.
    fireEvent.click(await screen.findByRole("button", { name: "Suggest" }));
    await screen.findByRole("table", { name: "Adjustments" });
    fireEvent.click(screen.getByRole("button", { name: "Review order" }));
    await screen.findByRole("complementary", { name: "Order ticket" });

    enter("SPY");
    await waitFor(() => expect(within(symbolBar()).getByText("SPY")).toBeTruthy());
    expect(screen.queryByRole("list", { name: "Live legs" })).toBeNull();
    expect(screen.queryByRole("complementary", { name: "Order ticket" })).toBeNull();
    expect(screen.queryByRole("table", { name: "Adjustments" })).toBeNull();
    // The analysis and the strip go as soon as the screen settles.
    await waitFor(() => expect(screen.queryByRole("region", { name: "Hedge" })).toBeNull());
    expect(within(screen.getByRole("list", { name: "Legs" })).queryAllByRole("listitem")).toHaveLength(0);
    expect(screen.getByText(NO_LEGS)).toBeTruthy();
    // Suggest would have nothing to open; a new strip starts closed.
    expect(screen.queryByRole("button", { name: "Hide suggestions" })).toBeNull();
    // Nothing of UVXY's is asked for on SPY.
    const asked = fake.analyses.length;
    await waitFor(() => expect(fake.analyses).toHaveLength(asked));
    expect(fake.analyses.at(-1)?.source).toMatchObject({ kind: "live", underlying: "UVXY" });
  });

  test("M9-01 3: going back to an offline fixture clears them too", async () => {
    const fake = fakeIpc();
    await onUvxy(fake);
    fireEvent.click(screen.getByRole("button", { name: "Chain" }));
    await screen.findByRole("grid", { name: "Option chain" });
    fireEvent.click(screen.getByRole("button", { name: "Buy Dec18 25C at 1.65" }));
    fireEvent.click(screen.getByRole("button", { name: "Close chain" }));
    await screen.findByRole("list", { name: "Live legs" });

    fireEvent.change(within(symbolBar()).getByLabelText("Offline"), { target: { value: "test" } });
    await waitFor(() => expect(within(symbolBar()).getByText("TEST")).toBeTruthy());
    expect(screen.queryByRole("list", { name: "Live legs" })).toBeNull();
    expect(within(symbolBar()).getByText("Offline · synthetic fixture")).toBeTruthy();
    await waitFor(() => expect(fake.analyses.at(-1)?.source.kind).toBe("fixture"));
  });

  test("M9-01 4: an unknown symbol shows the broker's reason and leaves the previous chain on screen", async () => {
    const fake = fakeIpc();
    await onUvxy(fake);
    fireEvent.click(screen.getByRole("button", { name: "Chain" }));
    await screen.findByRole("grid", { name: "Option chain" });
    fireEvent.click(screen.getByRole("button", { name: "Buy Dec18 25C at 1.65" }));
    fireEvent.click(screen.getByRole("button", { name: "Close chain" }));
    await screen.findByRole("list", { name: "Live legs" });
    const analysed = fake.analyses.length;

    enter("ZZZZ");
    const alert = await within(symbolBar()).findByRole("alert");
    expect(alert.textContent).toBe(UNKNOWN);
    // UVXY is still what is on screen: its name, its price, its legs.
    const bar = symbolBar();
    expect(within(bar).getByText("UVXY")).toBeTruthy();
    expect(within(bar).getByText("23.41")).toBeTruthy();
    expect(within(bar).getByText("Live chain")).toBeTruthy();
    expect(within(screen.getByRole("list", { name: "Live legs" })).getAllByRole("listitem")).toHaveLength(1);
    expect(fake.analyses).toHaveLength(analysed);
    // What was typed stays, to be corrected.
    expect(symbolBox().value).toBe("ZZZZ");

    // A symbol that loads clears the reason.
    enter("SPY");
    await waitFor(() => expect(within(symbolBar()).getByText("SPY")).toBeTruthy());
    expect(within(symbolBar()).queryByRole("alert")).toBeNull();
  });

  test("M9-01 4: an unknown symbol from a fixture leaves the fixture on screen", async () => {
    const fake = fakeIpc();
    await shown(fake);
    enter("ZZZZ");
    const alert = await within(symbolBar()).findByRole("alert");
    expect(alert.textContent).toBe(UNKNOWN);
    expect(within(symbolBar()).getByText("TEST")).toBeTruthy();
    expect(within(symbolBar()).getByText("Offline · synthetic fixture")).toBeTruthy();
    expect(screen.queryByText(NO_LEGS)).toBeNull();
  });
});
