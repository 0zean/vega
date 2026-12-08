// @vitest-environment jsdom
// Plan unit M10-03: the Positions drawer. Check numbers refer to
// docs/PLAN.md. The figures the drawer is handed here are the ones the
// shell works out in `apps/desktop/src-tauri/tests/m10_03_positions.rs`.
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, describe, expect, test } from "vitest";
import { App } from "../src/App";
import type {
  AccountView,
  AnalyzeRequest,
  ChainRequest,
  ChainView,
  FixtureView,
  LotView,
  PositionView,
  PositionsView,
  TicketRequest,
  TicketView,
} from "../src/bindings";
import { analysisSource, withoutEntries } from "../src/chain/rows";
import type { Listed } from "../src/chain/edit";
import type { Ipc, TradingIpc } from "../src/ipc";
import { decodeAnalysis } from "../src/payload";
import {
  MARK_PROBLEM,
  NO_FILL_PRICE,
  ONE_UNDERLYING,
  Positions,
  legLabel,
  rollTargets,
} from "../src/screen/Positions";
import { readBinary, readJson } from "./fixtures";

const DEC_25 = "UVXY261218C00025000";
const JAN_30 = "UVXY270115C00030000";
const JAN_25 = "UVXY270115C00025000";

const UVXY: ChainView = { ...readJson<ChainView>("chain.json"), nonstandard: [] };
const TICKET = readJson<TicketView>("f4_ticket.json");
const ACCOUNT = readJson<AccountView>("account.json");

/** F4 after its fills at 1.62 and 1.46, at marks 1.20 and 1.60. */
const F4: PositionView = {
  id: 1,
  underlying: "UVXY",
  origin: "order",
  open: true,
  legs: [
    {
      symbol: DEC_25,
      leg: { quantity: -2, expiry: "2026-12-18", strike: 25, right: "call" },
      entry: "1.62",
      cost: "-324",
      mark: "1.2",
      markProblem: null,
      unrealised: "84",
    },
    {
      symbol: JAN_30,
      leg: { quantity: 3, expiry: "2027-01-15", strike: 30, right: "call" },
      entry: "1.46",
      cost: "438",
      mark: "1.6",
      markProblem: null,
      unrealised: "42",
    },
  ],
  cost: "114",
  realised: "0",
  unrealised: "126",
  missing: [],
  problem: null,
  marksAsOf: "15:59:30 ET",
  target: null,
  limit: null,
};

/** F4 with the Jan 30 call quoted on one side only. */
const ONE_SIDED: PositionView = {
  ...F4,
  legs: [
    F4.legs[0]!,
    { ...F4.legs[1]!, mark: null, markProblem: "quote_one_sided", unrealised: null },
  ],
  unrealised: "84",
  missing: [JAN_30],
};

const CLOSED: PositionView = {
  ...F4,
  open: false,
  legs: [],
  cost: "0",
  realised: "126",
  unrealised: "0",
};

const LOTS: LotView[] = [
  { id: 7, underlying: "UVXY", symbol: DEC_25, quantity: 1, price: "1.62" },
  { id: 8, underlying: "UVXY", symbol: JAN_30, quantity: 2, price: "1.46" },
];

function view(positions: PositionView[], ungrouped: LotView[] = []): PositionsView {
  return { positions, ungrouped, journalProblem: null };
}

/** A shell that answers `held` for the positions and records what it is asked. */
function fakeTrading(held: { view: PositionsView }) {
  const calls = { positions: 0, grouped: [] as number[][], tickets: [] as TicketRequest[] };
  const trading: TradingIpc = {
    ticket: async (request) => {
      calls.tickets.push(request);
      return {
        ...TICKET,
        legs: [
          { symbol: DEC_25, side: "buy", intent: "close", ratio: 2 },
          { symbol: JAN_30, side: "sell", intent: "close", ratio: 3 },
        ],
        mid: "-2.4",
        limit: request.limit ?? "-2.40",
        maxLoss: { kind: "notShown" },
      };
    },
    reviewOrder: async () => {
      throw new Error("nothing is reviewed here");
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
    positions: async () => {
      calls.positions++;
      return held.view;
    },
    groupLots: async (lots) => {
      calls.grouped.push(lots);
      // The shell answers the positions as they then stand.
      held.view = view([
        ...held.view.positions,
        {
          ...F4,
          id: 2,
          origin: "manual",
          legs: [
            { ...F4.legs[0]!, leg: { ...F4.legs[0]!.leg, quantity: 1 } },
            { ...F4.legs[1]!, leg: { ...F4.legs[1]!.leg, quantity: 2 } },
          ],
          cost: "454",
        },
      ]);
      return held.view;
    },
  };
  return { trading, calls };
}

function drawer(held: { view: PositionsView }, listing: Record<string, Listed[]> = {}) {
  const { trading, calls } = fakeTrading(held);
  const loaded: string[] = [];
  const selected: PositionView[] = [];
  const tickets: unknown[] = [];
  render(
    <Positions
      trading={trading}
      loadChain={async (underlying) => {
        loaded.push(underlying);
      }}
      listing={listing}
      onSelect={(p) => selected.push(p)}
      onTicket={(p, action) => tickets.push([p.id, action])}
      onClose={() => {}}
    />,
  );
  return { calls, loaded, selected, tickets };
}

async function position(id: number): Promise<HTMLElement> {
  return waitFor(() => {
    const found = document.querySelector<HTMLElement>(`.open-positions [data-position="${id}"]`);
    if (!found) throw new Error(`position ${id} is not listed`);
    return found;
  });
}

function figure(within_: HTMLElement, name: string): string {
  return within_.querySelector(`[data-figure="${name}"] dd`)?.textContent ?? "";
}

function cell(row: Element | null, name: string): string {
  return row?.querySelector(`[data-cell="${name}"]`)?.textContent ?? "";
}

afterEach(cleanup);

describe("the Positions drawer", () => {
  // Check 1
  test("M10-03 F4 filled at 1.62 and 1.46 lists as one strategy costing $114.00, up $126.00 at marks 1.20 and 1.60", async () => {
    const { loaded, calls } = drawer({ view: view([F4]) });
    const row = await position(1);
    expect(document.querySelectorAll(".open-positions > li")).toHaveLength(1);
    expect(figure(row, "cost")).toBe("$114.00");
    expect(figure(row, "unrealised")).toBe("+$126.00");
    expect(figure(row, "realised")).toBe("$0.00");
    expect(row.querySelector("header")?.textContent).toContain(
      "−2 2026-12-18 25 C / +3 2027-01-15 30 C",
    );
    // Each leg at what it filled at and where it is marked now.
    const short = row.querySelector(`[data-leg="${DEC_25}"]`);
    const long = row.querySelector(`[data-leg="${JAN_30}"]`);
    expect([cell(short, "entry"), cell(short, "mark"), cell(short, "unrealised")]).toEqual([
      "1.62",
      "1.20",
      "+$84.00",
    ]);
    expect([cell(long, "entry"), cell(long, "mark"), cell(long, "unrealised")]).toEqual([
      "1.46",
      "1.60",
      "+$42.00",
    ]);
    expect(row.querySelector("[data-position-marks]")?.textContent).toBe(
      "Marks as of 15:59:30 ET",
    );
    // The marks are fetched: its underlying's chain is loaded again, and
    // the positions asked for again on it.
    await waitFor(() => expect(calls.positions).toBe(2));
    expect(loaded).toEqual(["UVXY"]);
  });

  // Check 2
  test("M10-03 Close asks for the close of that strategy, and once filled it lists as closed with +$126.00 realised", async () => {
    const held = { view: view([F4]) };
    const { tickets } = drawer(held);
    const row = await position(1);
    fireEvent.click(within(row).getByRole("button", { name: "Close position" }));
    expect(tickets).toEqual([[1, { kind: "close", strategy: 1 }]]);

    cleanup();
    drawer({ view: view([CLOSED]) });
    const closed = await screen.findByRole("region", { name: "Closed positions" });
    expect(closed.textContent).toContain("UVXY realised +$126.00");
    // The same strategy, and no second one: nothing is open.
    expect(closed.querySelectorAll("[data-position]")).toHaveLength(1);
    expect(closed.querySelector('[data-position="1"]')).not.toBeNull();
    expect(document.querySelector(".open-positions")).toBeNull();
    expect(document.querySelector('[data-positions="none"]')?.textContent).toBe(
      "No open positions.",
    );
  });

  test("M10-03 a leg rolls to the same strike at another expiry or another strike of its own, never to a contract held", async () => {
    const quote = (symbol: string) => ({
      symbol,
      bid: 1,
      ask: 1.1,
      mid: 1.05,
      quality: "twoSided" as const,
    });
    const row = (strike: number, symbol: string) =>
      ({ strike, call: quote(symbol), put: null }) as unknown as Listed["strikes"][number];
    const listing: Listed[] = [
      {
        expiry: "2026-12-18",
        strikes: [row(25, DEC_25), row(30, "UVXY261218C00030000")],
      },
      { expiry: "2027-01-15", strikes: [row(25, JAN_25), row(30, JAN_30)] },
    ];
    expect(rollTargets(listing, F4, F4.legs[0]!)).toEqual([
      { symbol: JAN_25, label: "2027-01-15 25 C" },
      { symbol: "UVXY261218C00030000", label: "2026-12-18 30 C" },
    ]);
    // The Jan 30 call's only other strike in January is 25; its strike in
    // December is listed.
    expect(rollTargets(listing, F4, F4.legs[1]!).map((t) => t.symbol)).toEqual([
      "UVXY261218C00030000",
      JAN_25,
    ]);

    const { tickets } = drawer({ view: view([F4]) }, { UVXY: listing });
    await position(1);
    fireEvent.change(screen.getByLabelText(`Roll ${DEC_25} of position 1`), {
      target: { value: JAN_25 },
    });
    expect(tickets).toEqual([[1, { kind: "roll", strategy: 1, leg: DEC_25, to: JAN_25 }]]);
  });

  // Check 4
  test("M10-03 a one-sided mark shows that leg unavailable and the total partial", async () => {
    drawer({ view: view([ONE_SIDED]) });
    const row = await position(1);
    const long = row.querySelector(`[data-leg="${JAN_30}"]`);
    expect(cell(long, "mark")).toBe(`unavailable (${MARK_PROBLEM.quote_one_sided})`);
    expect(cell(long, "unrealised")).toBe("—");
    const total = row.querySelector('[data-figure="unrealised"]');
    expect(total?.getAttribute("data-partial")).toBe("true");
    expect(total?.querySelector("dt")?.textContent).toBe("Unrealised (partial)");
    expect(total?.querySelector("dd")?.textContent).toBe(`+$84.00 without ${JAN_30}`);
    // The other leg and the cost are whole.
    expect(cell(row.querySelector(`[data-leg="${DEC_25}"]`), "mark")).toBe("1.20");
    expect(figure(row, "cost")).toBe("$114.00");
  });

  test("M10-03 a position whose fills did not report leg prices says its cost is not known", async () => {
    const unknown: PositionView = {
      ...F4,
      legs: F4.legs.map((l) => ({ ...l, entry: null, cost: null, unrealised: null })),
      cost: null,
      realised: null,
      unrealised: null,
      problem: "no_fill_price",
    };
    drawer({ view: view([unknown]) });
    const row = await position(1);
    expect(row.querySelector('[data-warning="noFillPrice"]')?.textContent).toBe(NO_FILL_PRICE);
    expect([figure(row, "cost"), figure(row, "unrealised")]).toEqual(["—", "—"]);
    // Never a zero where the figure is not known.
    expect(row.textContent).not.toContain("$0.00");
  });

  // Check 5
  test("M10-03 two unrelated fills list as ungrouped, and grouping them makes one strategy", async () => {
    const held = { view: view([], LOTS) };
    const { calls } = drawer(held);
    const ungrouped = await screen.findByRole("region", { name: "Ungrouped fills" });
    expect(
      [...ungrouped.querySelectorAll("[data-lot]")].map((li) => li.textContent),
    ).toEqual([`+1 ${DEC_25} at 1.62`, `+2 ${JAN_30} at 1.46`]);
    expect(document.querySelector(".open-positions")).toBeNull();
    const group = within(ungrouped).getByRole("button", { name: "Group as one strategy" });
    expect(group).toHaveProperty("disabled", true);

    for (const box of within(ungrouped).getAllByRole("checkbox")) fireEvent.click(box);
    expect(group).toHaveProperty("disabled", false);
    fireEvent.click(group);
    expect(calls.grouped).toEqual([[7, 8]]);

    // What the shell then answers is what is shown: one strategy, grouped
    // by hand, and no fills left over.
    const row = await position(2);
    expect(row.querySelector("header")?.textContent).toContain("grouped by hand");
    expect(figure(row, "cost")).toBe("$454.00");
    expect(screen.queryByRole("region", { name: "Ungrouped fills" })).toBeNull();
  });

  test("M10-03 fills on different underlyings cannot be grouped", async () => {
    const other: LotView = { id: 9, underlying: "SPY", symbol: "SPY", quantity: 100, price: "512" };
    drawer({ view: view([], [LOTS[0]!, other]) });
    const ungrouped = await screen.findByRole("region", { name: "Ungrouped fills" });
    for (const box of within(ungrouped).getAllByRole("checkbox")) fireEvent.click(box);
    const group = within(ungrouped).getByRole("button", { name: "Group as one strategy" });
    expect(group).toHaveProperty("disabled", true);
    expect(group.getAttribute("title")).toBe(ONE_UNDERLYING);
  });

  test("M10-03 a leg's label states its side, expiry, strike and right", () => {
    expect(legLabel({ quantity: -2, expiry: "2026-12-18", strike: 25, right: "call" })).toBe(
      "−2 2026-12-18 25 C",
    );
    expect(legLabel({ quantity: 3, expiry: "2027-01-15", strike: 17.5, right: "put" })).toBe(
      "+3 2027-01-15 17.5 P",
    );
    expect(legLabel({ quantity: 100, expiry: null, strike: null, right: null })).toBe(
      "+100 shares",
    );
  });
});

// Check 3, on the whole screen.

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

function fakeIpc(held: { view: PositionsView }) {
  const analyses: AnalyzeRequest[] = [];
  const chains: ChainRequest[] = [];
  const { trading, calls } = fakeTrading(held);
  const ipc: Ipc = {
    loadFixture: async () => FIXTURE,
    loadAccount: async () => ACCOUNT,
    loadChain: async (request) => {
      chains.push(request);
      return UVXY;
    },
    analyze: async (request) => {
      analyses.push(request);
      return request.source.kind === "live"
        ? decodeAnalysis(readBinary("live_f4_analysis.bin"))
        : decodeAnalysis(readBinary("f1_analysis.bin"));
    },
    trading,
  };
  return { ipc, analyses, chains, calls };
}

describe("a position on the screen", () => {
  test("M10-03 selecting the position issues analyze with each leg's entry price", async () => {
    const { ipc, analyses, chains } = fakeIpc({ view: view([F4]) });
    render(<App ipc={ipc} />);
    fireEvent.click(await screen.findByRole("button", { name: "Positions" }));
    const row = await position(1);
    fireEvent.click(within(row).getByRole("button", { name: "Analyse" }));

    const live = await waitFor(() => {
      const found = analyses.find((a) => a.source.kind === "live");
      if (!found) throw new Error("no live analysis was asked for");
      return found;
    });
    // Every leg states what it was entered at: the shell analyses it with
    // `Entry::LegPrices`, at $114.00, and not at the chain's mids.
    expect(live.source).toEqual({
      kind: "live",
      underlying: "UVXY",
      legs: [
        { symbol: DEC_25, quantity: -2, entry: "1.62" },
        { symbol: JAN_30, quantity: 3, entry: "1.46" },
      ],
    });
    // The drawer closes on the strategy bar, which is on the live symbol.
    expect(screen.queryByRole("complementary", { name: "Positions" })).toBeNull();
    expect(chains.some((c) => c.underlying === "UVXY")).toBe(true);
  });

  test("M10-03 Close opens a ticket on the position, which asks the shell for its close", async () => {
    const { ipc, calls } = fakeIpc({ view: view([F4]) });
    render(<App ipc={ipc} />);
    fireEvent.click(await screen.findByRole("button", { name: "Positions" }));
    const row = await position(1);
    fireEvent.click(within(row).getByRole("button", { name: "Close position" }));

    const ticket = await screen.findByRole("complementary", { name: "Order ticket" });
    await waitFor(() => expect(calls.tickets.length).toBeGreaterThan(0));
    expect(calls.tickets[0]).toEqual({
      source: {
        kind: "live",
        underlying: "UVXY",
        legs: [
          { symbol: DEC_25, quantity: -2 },
          { symbol: JAN_30, quantity: 3 },
        ],
      },
      limit: null,
      trades: null,
      position: { kind: "close", strategy: 1 },
    });
    expect(within(ticket).getByRole("heading").textContent).toBe("Paper close");
    const legs = await within(ticket).findByRole("list", { name: "Legs" });
    expect([...legs.querySelectorAll("li")].map((li) => li.textContent)).toEqual([
      `Buy 2 ${DEC_25} to close`,
      `Sell 3 ${JAN_30} to close`,
    ]);
  });

  test("M10-03 a held position's legs lose their entry prices once edited", () => {
    const legs = F4.legs.map((l) => ({ symbol: l.symbol, leg: l.leg, entry: l.entry ?? undefined }));
    const draft = { underlying: "UVXY", legs };
    expect(analysisSource(draft, null, "")).toEqual({
      kind: "live",
      underlying: "UVXY",
      legs: [
        { symbol: DEC_25, quantity: -2, entry: "1.62" },
        { symbol: JAN_30, quantity: 3, entry: "1.46" },
      ],
    });
    // Edited: at the chain's mids, as any live legs are.
    expect(analysisSource({ ...draft, legs: withoutEntries(legs) }, null, "")).toEqual({
      kind: "live",
      underlying: "UVXY",
      legs: [
        { symbol: DEC_25, quantity: -2 },
        { symbol: JAN_30, quantity: 3 },
      ],
    });
    // One leg without a price: none is sent, since part paid and part
    // quoted is neither.
    const mixed = [legs[0]!, { symbol: legs[1]!.symbol, leg: legs[1]!.leg }];
    expect(analysisSource({ ...draft, legs: mixed }, null, "")?.kind).toBe("live");
    expect(JSON.stringify(analysisSource({ ...draft, legs: mixed }, null, ""))).not.toContain(
      "entry",
    );
  });
});
