// @vitest-environment jsdom
// Plan unit M8-05: the live chain is reloaded every 30 seconds, and a new
// one re-runs the analysis and the strip. Check numbers refer to
// docs/PLAN.md. The shell's side of check 5 is
// `apps/desktop/src-tauri/tests/m8_05_fill_count.rs`.
//
// Every test runs on fake timers, so nothing here waits on the clock: time
// moves only when a test advances it.
import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";
import { App, CHAIN_EVERY_MS } from "../src/App";
import type {
  AccountView,
  AnalyzeRequest,
  ChainRequest,
  ChainView,
  FixtureView,
  HedgeRequest,
  HedgeView,
} from "../src/bindings";
import type { Ipc, TradingIpc } from "../src/ipc";
import { decodeAnalysis } from "../src/payload";
import { CHAIN_STALE_MS, ageText } from "../src/screen/Bars";
import { readBinary, readJson } from "./fixtures";

const CHAIN: ChainView = { ...readJson<ChainView>("chain.json"), nonstandard: [] };
const HEDGE = readJson<HedgeView>("f4_held_hedge.json");
const ACCOUNT = readJson<AccountView>("account.json");

const FIXTURE: FixtureView = {
  id: "test",
  fixtures: [{ id: "test", underlying: "TEST" }],
  underlying: "TEST",
  spot: 100,
  asOf: "2026-11-18T21:00:00Z",
  asOfDate: "2026-11-18",
  presets: [{ id: "iron_condor", label: "Iron condor", template: false, reason: null }],
  expiries: [],
};

const LATER = "2026-11-27T21:00:30Z";
const LATER_STILL = "2026-11-27T21:01:00Z";

/** A promise a test settles when it chooses. */
function deferred<T>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>((r) => {
    resolve = r;
  });
  return { promise, resolve };
}

/** A shell whose chain, and whether it can be loaded, the test sets. */
function fakeIpc() {
  const state = {
    asOf: CHAIN.asOf,
    down: false,
    /** When set, each hedge waits for the test to answer it. */
    holdHedges: false,
  };
  const chains: ChainRequest[] = [];
  const analyses: AnalyzeRequest[] = [];
  const hedges: { request: HedgeRequest; answer: (view: HedgeView) => void }[] = [];
  const calls: string[] = [];
  const ipc: Ipc = {
    loadFixture: async () => FIXTURE,
    loadAccount: async () => ACCOUNT,
    loadChain: async (request) => {
      chains.push(request);
      calls.push("loadChain");
      if (state.down) throw { kind: "data", message: "the broker could not be reached" };
      return { ...CHAIN, asOf: state.asOf };
    },
    analyze: async (request) => {
      analyses.push(request);
      calls.push("analyze");
      return request.source.kind === "live"
        ? decodeAnalysis(readBinary("live_analysis.bin"))
        : decodeAnalysis(readBinary("f1_analysis.bin"));
    },
    hedge: (request) => {
      calls.push("hedge");
      const held = deferred<HedgeView>();
      hedges.push({ request, answer: held.resolve });
      if (!state.holdHedges) held.resolve(HEDGE);
      return held.promise;
    },
  };
  return { ipc, state, chains, analyses, hedges, calls };
}

/** Lets every settled promise and the renders they cause run. */
async function settle() {
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
}

async function advance(ms: number) {
  await act(async () => {
    await vi.advanceTimersByTimeAsync(ms);
  });
}

/** A live call spread on screen, added from the drawer, which is then closed. */
async function liveStrategy(fake: ReturnType<typeof fakeIpc>) {
  render(<App ipc={fake.ipc} />);
  await settle();
  fireEvent.click(screen.getByRole("button", { name: "Chain" }));
  await settle();
  fireEvent.click(screen.getByRole("button", { name: "Buy Dec18 25C at 1.65" }));
  fireEvent.click(screen.getByRole("button", { name: "Sell Dec18 30C at 0.55" }));
  await settle();
  fireEvent.click(screen.getByRole("button", { name: "Close chain" }));
  await settle();
  expect(screen.queryByRole("complementary", { name: "Chain" })).toBeNull();
  expect(fake.analyses.at(-1)?.source.kind).toBe("live");
}

function symbolBar(): HTMLElement {
  const bar = document.querySelector<HTMLElement>(".symbol-bar");
  if (!bar) throw new Error("no symbol bar");
  return bar;
}

function chainAge(): HTMLElement | null {
  return symbolBar().querySelector<HTMLElement>("[data-chain-age]");
}

function stripDelta(): string | null {
  return document.querySelector<HTMLElement>('[data-hedge="delta"]')?.textContent ?? null;
}

beforeEach(() => {
  vi.useFakeTimers();
  HTMLCanvasElement.prototype.getContext = (() =>
    null) as typeof HTMLCanvasElement.prototype.getContext;
});

afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

describe("refresh and re-analysis", () => {
  test("M8-05 1: a new chain as-of issues analyze once and hedge once after it", async () => {
    const fake = fakeIpc();
    await liveStrategy(fake);
    const before = { analyses: fake.analyses.length, hedges: fake.hedges.length };

    // The same chain again: nothing to re-run.
    await advance(CHAIN_EVERY_MS);
    expect(fake.analyses).toHaveLength(before.analyses);
    expect(fake.hedges).toHaveLength(before.hedges);

    fake.state.asOf = LATER;
    fake.calls.length = 0;
    await advance(CHAIN_EVERY_MS);
    expect(fake.calls).toEqual(["loadChain", "analyze", "hedge"]);
    expect(fake.analyses).toHaveLength(before.analyses + 1);
    expect(fake.hedges).toHaveLength(before.hedges + 1);
    // The same strategy, asked for again on the chain the shell now holds.
    expect(fake.analyses.at(-1)).toEqual(fake.analyses.at(-2));
    expect(fake.hedges.at(-1)?.request.source).toEqual(fake.analyses.at(-1)?.source);

    // And once only: the next reload brings the same as-of.
    fake.calls.length = 0;
    await advance(CHAIN_EVERY_MS);
    expect(fake.calls).toEqual(["loadChain"]);
  });

  test("M8-05 1: a chain the drawer loads re-runs the analysis too", async () => {
    const fake = fakeIpc();
    await liveStrategy(fake);
    const before = fake.analyses.length;
    fake.state.asOf = LATER;
    fireEvent.click(screen.getByRole("button", { name: "Chain" }));
    await settle();
    expect(fake.analyses).toHaveLength(before + 1);
  });

  test("M8-05 2: a hedge reply for an older chain than the analysis on screen is dropped", async () => {
    const fake = fakeIpc();
    await liveStrategy(fake);
    expect(stripDelta()).not.toBeNull();

    // The strip is asked for on the first chain's analysis, and is slow.
    fake.state.holdHedges = true;
    fake.state.asOf = LATER;
    await advance(CHAIN_EVERY_MS);
    const old = fake.hedges.at(-1);
    // Meanwhile another chain arrives and its analysis is on screen.
    fake.state.asOf = LATER_STILL;
    await advance(CHAIN_EVERY_MS);
    const current = fake.hedges.at(-1);
    expect(current).not.toBe(old);

    current?.answer({ ...HEDGE, delta: 1.25 });
    await settle();
    expect(stripDelta()).toContain("1.25");
    // The older chain's strip answers last, and is not shown.
    old?.answer({ ...HEDGE, delta: 9.75 });
    await settle();
    expect(stripDelta()).toContain("1.25");
    expect(stripDelta()).not.toContain("9.75");
  });

  test("M8-05 3: with the drawer closed, loadChain is called at 30 and 60 seconds", async () => {
    const fake = fakeIpc();
    await liveStrategy(fake);
    const loaded = fake.chains.length;

    await advance(CHAIN_EVERY_MS - 1);
    expect(fake.chains).toHaveLength(loaded);
    await advance(1);
    expect(fake.chains).toHaveLength(loaded + 1);
    await advance(CHAIN_EVERY_MS - 1);
    expect(fake.chains).toHaveLength(loaded + 1);
    await advance(1);
    expect(fake.chains).toHaveLength(loaded + 2);
    expect(fake.chains.at(-1)).toEqual({ underlying: "UVXY", includeNonstandard: false });
    expect(CHAIN_EVERY_MS).toBe(30_000);
  });

  test("M8-05 3: an offline fixture is never reloaded", async () => {
    const fake = fakeIpc();
    render(<App ipc={fake.ipc} />);
    await settle();
    await advance(2 * CHAIN_EVERY_MS);
    expect(fake.chains).toHaveLength(0);
    expect(chainAge()).toBeNull();
  });

  test("M8-05 4: the symbol bar shows the chain's age; past 60 seconds it reads stale", async () => {
    const fake = fakeIpc();
    await liveStrategy(fake);
    expect(chainAge()?.textContent).toBe("loaded 0s ago");
    expect(chainAge()?.dataset.chainAge).toBe("fresh");

    await advance(12_000);
    expect(chainAge()?.textContent).toBe("loaded 12s ago");

    // A reload starts the count again.
    await advance(18_000);
    expect(chainAge()?.textContent).toBe("loaded 0s ago");

    // The broker goes away: the reloads fail and the age keeps counting.
    fake.state.down = true;
    await advance(CHAIN_STALE_MS);
    expect(chainAge()?.textContent).toBe("loaded 60s ago");
    expect(chainAge()?.dataset.chainAge).toBe("fresh");
    await advance(1000);
    expect(chainAge()?.textContent).toBe("stale · loaded 61s ago");
    expect(chainAge()?.dataset.chainAge).toBe("stale");
    expect(within(symbolBar()).getByText(/^stale/)).toBeTruthy();

    // It comes back at the next reload.
    fake.state.down = false;
    await advance(CHAIN_EVERY_MS);
    expect(chainAge()?.dataset.chainAge).toBe("fresh");
    expect(CHAIN_STALE_MS).toBe(60_000);
  });

  test("M8-05 4: an age reads in seconds up to two minutes, then minutes", () => {
    expect(ageText(0)).toBe("0s");
    expect(ageText(119_999)).toBe("119s");
    expect(ageText(120_000)).toBe("2 min");
    expect(ageText(599_000)).toBe("9 min");
  });

  test("M8-05 5: balances reload after a fill", async () => {
    const fake = fakeIpc();
    const balances = ACCOUNT.balances;
    if (!balances) throw new Error("the fixture account has balances");
    let fills = 2;
    let accounts = 0;
    let netLiquidation = balances.netLiquidation;
    const trading: TradingIpc = {
      ticket: async () => {
        throw new Error("no ticket here");
      },
      reviewOrder: async () => {
        throw new Error("no review here");
      },
      submitOrder: async () => {
        throw new Error("nothing is submitted here");
      },
      cancelOrder: async () => {},
      orderStatus: async () => {
        throw new Error("no orders");
      },
      openOrders: async () => ({ orders: [], journalProblem: null, fills }),
      resolveOrder: async () => {
        throw new Error("nothing is unresolved here");
      },
      enableLiveTrading: async () => {},
    };
    const ipc: Ipc = {
      ...fake.ipc,
      loadAccount: async () => {
        accounts++;
        return { ...ACCOUNT, balances: { ...balances, netLiquidation } };
      },
      trading,
    };
    render(<App ipc={ipc} />);
    await settle();
    const bar = screen.getByRole("banner", { name: "Account" });
    expect(within(bar).getByText("Net liq $48,210.55")).toBeTruthy();
    // Fills from before the screen opened are not news.
    expect(accounts).toBe(1);
    await advance(5000);
    expect(accounts).toBe(1);

    fills = 3;
    netLiquidation = 48_096.55;
    await advance(5000);
    expect(accounts).toBe(2);
    expect(within(bar).getByText("Net liq $48,096.55")).toBeTruthy();

    // No further fill, no further read.
    await advance(10_000);
    expect(accounts).toBe(2);
  });
});
