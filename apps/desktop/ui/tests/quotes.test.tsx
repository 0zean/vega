// @vitest-environment jsdom
// Plan unit M8-06: streamed quotes on the screen. Check numbers refer to
// docs/PLAN.md. The stream itself, its subscriptions and the shell's side
// of every check are `apps/desktop/src-tauri/tests/m8_06_quotes.rs` and
// `crates/vega-alpaca/tests/m8_06_subscriptions.rs`.
//
// The shell here is a fake whose quote events a test sends when it
// chooses. Every test runs on fake timers, so time moves only when a test
// advances it.
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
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
  QuoteCellView,
  QuoteEvent,
  QuoteWatchRequest,
} from "../src/bindings";
import { REANALYSE_EVERY_MS, applyQuotes } from "../src/chain/quotes";
import type { Ipc } from "../src/ipc";
import { type DecodedAnalysis, decodeAnalysis } from "../src/payload";
import { CHAIN_STALE_MS, POLLING, STREAMING } from "../src/screen/Bars";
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

const DEC_25C = "UVXY261218C00025000";
const DEC_30C = "UVXY261218C00030000";
const DEC_20C = "UVXY261218C00020000";

/** The moment every test starts at. */
const START = Date.parse("2026-11-27T21:00:10Z");

/** `ms` after the start, as the shell writes an instant: to the second. */
function instant(ms: number): string {
  return `${new Date(START + ms).toISOString().slice(0, 19)}Z`;
}

/** A promise a test settles when it chooses. */
function deferred<T>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>((r) => {
    resolve = r;
  });
  return { promise, resolve };
}

const liveAnalysis = () => decodeAnalysis(readBinary("live_analysis.bin"));

/** A shell with a quote stream whose events the test sends. */
function fakeIpc() {
  const state = {
    down: false,
    /** When set, each analysis waits for the test to answer it. */
    holdAnalyses: false,
    send: null as ((event: QuoteEvent) => void) | null,
  };
  const chains: ChainRequest[] = [];
  const analyses: { request: AnalyzeRequest; answer: (a: DecodedAnalysis) => void }[] = [];
  const hedges: HedgeRequest[] = [];
  const watches: QuoteWatchRequest[] = [];
  const calls: string[] = [];
  const ipc: Ipc = {
    loadFixture: async () => FIXTURE,
    loadAccount: async () => ACCOUNT,
    loadChain: async (request) => {
      chains.push(request);
      calls.push("loadChain");
      if (state.down) throw { kind: "data", message: "the broker could not be reached" };
      return CHAIN;
    },
    analyze: (request) => {
      calls.push("analyze");
      const held = deferred<DecodedAnalysis>();
      analyses.push({ request, answer: held.resolve });
      if (!state.holdAnalyses) {
        held.resolve(
          request.source.kind === "live"
            ? liveAnalysis()
            : decodeAnalysis(readBinary("f1_analysis.bin")),
        );
      }
      return held.promise;
    },
    hedge: async (request) => {
      calls.push("hedge");
      hedges.push(request);
      return HEDGE;
    },
    quotes: {
      watch: async (request, onEvent) => {
        calls.push("watch");
        watches.push(request);
        state.send = onEvent;
      },
      unwatch: async () => {
        calls.push("unwatch");
        state.send = null;
      },
    },
  };
  return { ipc, state, chains, analyses, hedges, watches, calls };
}

type Fake = ReturnType<typeof fakeIpc>;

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

/** The shell sends the screen an event. */
async function send(fake: Fake, event: QuoteEvent) {
  const to = fake.state.send;
  if (!to) throw new Error("nothing is watched");
  await act(async () => {
    to(event);
    await vi.advanceTimersByTimeAsync(0);
  });
}

function moved(asOf: string, ...quotes: QuoteCellView[]): QuoteEvent {
  return { kind: "quotes", underlying: "UVXY", asOf, quotes };
}

function cell(symbol: string, bid: number, ask: number): QuoteCellView {
  return { symbol, bid, ask, stale: false };
}

/** A live call spread on screen, added from the drawer, which is then closed. */
async function liveStrategy(fake: Fake) {
  render(<App ipc={fake.ipc} />);
  await settle();
  fireEvent.click(screen.getByRole("button", { name: "Chain" }));
  await settle();
  fireEvent.click(screen.getByRole("button", { name: "Buy Dec18 25C at 1.65" }));
  await settle();
  fireEvent.click(screen.getByRole("button", { name: "Sell Dec18 30C at 0.55" }));
  await settle();
  fireEvent.click(screen.getByRole("button", { name: "Close chain" }));
  await settle();
  expect(fake.analyses.at(-1)?.request.source.kind).toBe("live");
}

function symbolBar(): HTMLElement {
  const bar = document.querySelector<HTMLElement>(".symbol-bar");
  if (!bar) throw new Error("no symbol bar");
  return bar;
}

function chainAge(): string | null {
  return symbolBar().querySelector<HTMLElement>("[data-chain-age]")?.textContent ?? null;
}

function streamState(): string | null {
  return symbolBar().querySelector<HTMLElement>("[data-stream]")?.textContent ?? null;
}

beforeEach(() => {
  vi.useFakeTimers();
  vi.setSystemTime(START);
  HTMLCanvasElement.prototype.getContext = (() =>
    null) as typeof HTMLCanvasElement.prototype.getContext;
});

afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

describe("streamed quotes", () => {
  test("M8-06 1: a streamed quote for a leg replaces the one on screen, in place", async () => {
    const fake = fakeIpc();
    await liveStrategy(fake);
    fireEvent.click(screen.getByRole("button", { name: "Chain" }));
    await settle();
    expect(screen.getByRole("button", { name: "Buy Dec18 25C at 1.65" })).toBeTruthy();

    await send(fake, moved(instant(0), cell(DEC_25C, 2.0, 2.1)));
    expect(screen.getByRole("button", { name: "Buy Dec18 25C at 2.10" })).toBeTruthy();
    expect(screen.getByRole("button", { name: "Sell Dec18 25C at 2.00" })).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Buy Dec18 25C at 1.65" })).toBeNull();
    // Every other cell is as it was.
    expect(screen.getByRole("button", { name: "Sell Dec18 30C at 0.55" })).toBeTruthy();
    // And it took no reload to show it.
    expect(fake.calls.filter((c) => c === "loadChain")).toHaveLength(
      fake.chains.length,
    );
  });

  test("M8-06 1: only the rows a snapshot names are replaced", () => {
    const expiries = CHAIN.expiries;
    const next = applyQuotes(expiries, [cell(DEC_25C, 2.0, 2.1)]);
    expect(next).not.toBe(expiries);
    expect(next[0]?.strikes[1]?.call).toEqual(cell(DEC_25C, 2.0, 2.1));
    // The put beside it, the other rows and the other expiry are the same objects.
    expect(next[0]?.strikes[1]?.put).toBe(expiries[0]?.strikes[1]?.put);
    expect(next[0]?.strikes[0]).toBe(expiries[0]?.strikes[0]);
    expect(next[1]).toBe(expiries[1]);
    // A contract the chain does not list, or no quotes at all, changes nothing.
    expect(applyQuotes(expiries, [cell("UVXY261218C00035000", 1, 2)])).toBe(expiries);
    expect(applyQuotes(expiries, [])).toBe(expiries);
  });

  test("M8-06 2: the shell is told the symbol and the legs on screen, and again when a leg changes", async () => {
    const fake = fakeIpc();
    await liveStrategy(fake);
    // As each leg was added: the first, then both.
    expect(fake.watches).toEqual([
      { underlying: "UVXY", legs: [DEC_25C] },
      { underlying: "UVXY", legs: [DEC_25C, DEC_30C] },
    ]);

    // A leg moved down a strike: told again, with nothing closed between.
    const chips = () => Array.from(document.querySelectorAll<HTMLElement>(".legs .chip.editable"));
    fireEvent.click(chips()[0] as HTMLElement);
    fireEvent.click(screen.getByRole("button", { name: "Strike down" }));
    await settle();
    expect(fake.watches.at(-1)).toEqual({ underlying: "UVXY", legs: [DEC_20C, DEC_30C] });
    expect(fake.watches).toHaveLength(3);
    expect(fake.calls).not.toContain("unwatch");

    // A reload of the same chain tells it nothing new.
    await advance(CHAIN_EVERY_MS);
    expect(fake.watches).toHaveLength(3);
  });

  test("M8-06 4: streamed snapshots re-run the analysis at most once a second, the strip after it", async () => {
    const fake = fakeIpc();
    await liveStrategy(fake);
    const before = { analyses: fake.analyses.length, hedges: fake.hedges.length };
    fake.calls.length = 0;

    // The first snapshot is analysed at once.
    await send(fake, moved(instant(0), cell(DEC_25C, 1.56, 1.66)));
    expect(fake.calls).toEqual(["analyze", "hedge"]);
    // Nine more inside the same second: nothing more is asked.
    for (let i = 1; i <= 9; i++) {
      await advance(100);
      await send(fake, moved(instant(i * 100), cell(DEC_25C, 1.56 + i / 100, 1.66 + i / 100)));
    }
    expect(fake.analyses).toHaveLength(before.analyses + 1);
    // When the second is up: once, on everything that has come.
    await advance(99);
    expect(fake.analyses).toHaveLength(before.analyses + 1);
    await advance(1);
    expect(fake.calls).toEqual(["analyze", "hedge", "analyze", "hedge"]);
    expect(fake.analyses).toHaveLength(before.analyses + 2);
    expect(fake.hedges).toHaveLength(before.hedges + 2);
    // The same strategy, asked for again on the chain the shell now holds.
    expect(fake.analyses.at(-1)?.request).toEqual(fake.analyses.at(-3)?.request);
    expect(REANALYSE_EVERY_MS).toBe(1000);

    // With nothing streamed, nothing is asked.
    await advance(5000);
    expect(fake.analyses).toHaveLength(before.analyses + 2);
    // A steady stream for three seconds, thirty snapshots: one analysis at
    // once and one as each second comes up, the last on the final snapshots.
    const at: number[] = [];
    for (let i = 0; i < 30; i++) {
      await send(fake, moved(instant(7000 + i * 100), cell(DEC_25C, 1.7, 1.8)));
      if (fake.analyses.length > before.analyses + 2 + at.length) at.push(i * 100);
      await advance(100);
      if (fake.analyses.length > before.analyses + 2 + at.length) at.push((i + 1) * 100);
    }
    expect(at).toEqual([0, 1000, 2000, 3000]);
    await advance(5000);
    expect(fake.analyses).toHaveLength(before.analyses + 6);
  });

  test("M8-06 4: a reply for an older snapshot is dropped", async () => {
    const fake = fakeIpc();
    await liveStrategy(fake);
    fake.state.holdAnalyses = true;
    const hedges = fake.hedges.length;

    await send(fake, moved(instant(0), cell(DEC_25C, 1.56, 1.66)));
    const older = fake.analyses.at(-1);
    await advance(REANALYSE_EVERY_MS);
    await send(fake, moved(instant(1000), cell(DEC_25C, 1.58, 1.68)));
    const newer = fake.analyses.at(-1);
    expect(newer).not.toBe(older);

    // The newer snapshot's analysis answers first and is drawn: the strip
    // is asked for after it.
    newer?.answer(liveAnalysis());
    await settle();
    expect(fake.hedges).toHaveLength(hedges + 1);
    // The older one answers last: it is not drawn, so nothing follows it.
    older?.answer(liveAnalysis());
    await settle();
    expect(fake.hedges).toHaveLength(hedges + 1);
  });

  test("M8-06 5: when the stream drops the symbol bar reads polling, the poll carries on, and streaming resumes", async () => {
    const fake = fakeIpc();
    await liveStrategy(fake);
    // Before the stream has said anything there is nothing to read.
    expect(streamState()).toBeNull();
    await send(fake, { kind: "status", streaming: true });
    expect(streamState()).toBe(STREAMING);

    await send(fake, { kind: "status", streaming: false });
    expect(streamState()).toBe(POLLING);
    expect(POLLING).toBe("polling");
    // No dialog is raised, and nothing is reported as an error.
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(screen.queryByRole("alertdialog")).toBeNull();
    expect(screen.queryByRole("alert")).toBeNull();
    expect(document.querySelector("[data-chart='error']")).toBeNull();

    // The poll carries on.
    const loaded = fake.chains.length;
    await advance(CHAIN_EVERY_MS);
    expect(fake.chains).toHaveLength(loaded + 1);
    await advance(CHAIN_EVERY_MS);
    expect(fake.chains).toHaveLength(loaded + 2);
    expect(streamState()).toBe(POLLING);

    // The shell reconnects by itself: the screen asks for nothing again.
    const watches = fake.watches.length;
    await send(fake, { kind: "status", streaming: true });
    expect(streamState()).toBe(STREAMING);
    await send(fake, moved(instant(60_000), cell(DEC_25C, 1.6, 1.7)));
    expect(fake.watches).toHaveLength(watches);
    expect(fake.calls).not.toContain("unwatch");
  });

  test("M8-06 6: the symbol bar's age is the age of the newest quote on screen", async () => {
    const fake = fakeIpc();
    await liveStrategy(fake);
    expect(chainAge()).toBe("loaded 0s ago");
    await advance(12_000);
    expect(chainAge()).toBe("loaded 12s ago");

    // A quote made two seconds ago arrives: it is the newest on screen.
    await send(fake, moved(instant(10_000), cell(DEC_25C, 1.56, 1.66)));
    expect(chainAge()).toBe("quoted 2s ago");
    await advance(5000);
    expect(chainAge()).toBe("quoted 7s ago");
    // A newer one starts the count again.
    await send(fake, moved(instant(17_000), cell(DEC_25C, 1.57, 1.67)));
    expect(chainAge()).toBe("quoted 0s ago");

    // A reload is newer than that quote: the age is the load's.
    await advance(13_000);
    expect(chainAge()).toBe("loaded 0s ago");
    // A snapshot whose newest quote is older than the load does not age it.
    await advance(3000);
    await send(fake, moved(instant(29_000), cell(DEC_30C, 0.5, 0.6)));
    expect(chainAge()).toBe("loaded 3s ago");
    // One stamped ahead of this machine's clock is no newer than now.
    await send(fake, moved(instant(90_000), cell(DEC_30C, 0.5, 0.6)));
    expect(chainAge()).toBe("quoted 0s ago");

    // Quotes stop and the reloads fail: past 60 seconds it reads stale.
    fake.state.down = true;
    await advance(CHAIN_STALE_MS);
    expect(chainAge()).toBe("quoted 60s ago");
    await advance(1000);
    expect(chainAge()).toBe("stale · quoted 61s ago");
  });

  test("M8-06 7: an offline fixture opens no stream", async () => {
    const fake = fakeIpc();
    render(<App ipc={fake.ipc} />);
    await settle();
    await advance(2 * CHAIN_EVERY_MS);
    expect(fake.watches).toHaveLength(0);
    expect(fake.calls).not.toContain("watch");
    expect(fake.calls).not.toContain("unwatch");
    expect(streamState()).toBeNull();
  });

  test("M8-06 7: going back to a fixture closes the stream that was open", async () => {
    const fake = fakeIpc();
    await liveStrategy(fake);
    await send(fake, { kind: "status", streaming: true });
    expect(streamState()).toBe(STREAMING);

    fireEvent.change(screen.getByLabelText("Offline"), { target: { value: "test" } });
    await settle();
    expect(fake.calls.filter((c) => c === "unwatch")).toHaveLength(1);
    expect(fake.calls.at(-1)).not.toBe("watch");
    expect(streamState()).toBeNull();
    expect(fake.state.send).toBeNull();
    const watches = fake.watches.length;
    await advance(2 * CHAIN_EVERY_MS);
    expect(fake.watches).toHaveLength(watches);
  });

  test("M8-06 7: a shell with no stream is only polled, as before", async () => {
    const fake = fakeIpc();
    const { quotes: _none, ...polled } = fake.ipc;
    render(<App ipc={polled} />);
    await settle();
    fireEvent.click(screen.getByRole("button", { name: "Chain" }));
    await settle();
    fireEvent.click(screen.getByRole("button", { name: "Buy Dec18 25C at 1.65" }));
    await settle();
    expect(fake.analyses.at(-1)?.request.source.kind).toBe("live");
    expect(streamState()).toBeNull();
    expect(chainAge()).toBe("loaded 0s ago");
    expect(fake.watches).toHaveLength(0);
  });
});
