// The UI's only door to the shell. Components receive an `Ipc` rather than
// calling Tauri directly, so tests can hand them a fake.

import { Channel, invoke } from "@tauri-apps/api/core";
import {
  type AccountView,
  type AnalyzeRequest,
  type BacktestProgress,
  type BacktestRequest,
  type BacktestView,
  type ChainRequest,
  type ChainView,
  COMMANDS,
  type FixtureView,
  type HedgePlanRequest,
  type HedgePlanView,
  type HedgeRequest,
  type HedgeView,
  type IpcError,
  type JournalReportView,
  type OpenOrdersView,
  type OrderStatusView,
  type PolicyView,
  type PositionsView,
  type QuoteEvent,
  type QuoteWatchRequest,
  type ResolvedView,
  type ReviewedView,
  type SaveFredKeyRequest,
  type SaveKeysRequest,
  type SettingsView,
  type EnvironmentView,
  type StatisticsRequest,
  type StatisticsView,
  type SubmittedView,
  type TicketRequest,
  type TicketView,
} from "./bindings";
import { type DecodedAnalysis, decodeAnalysis } from "./payload";

export interface Ipc {
  loadFixture(name: string): Promise<FixtureView>;
  analyze(request: AnalyzeRequest): Promise<DecodedAnalysis>;
  loadAccount(): Promise<AccountView>;
  loadChain(request: ChainRequest): Promise<ChainView>;
  /** Order tickets and submission; absent where orders cannot be sent. */
  trading?: TradingIpc;
  /** The hedge strip and explorer; absent where hedging is not offered. */
  hedge?(request: HedgeRequest): Promise<HedgeView>;
  /** The band simulation, for the strip's request; a later one stops an
   * earlier one still running, which then rejects. Absent where it is not
   * offered. */
  policy?(request: HedgeRequest): Promise<PolicyView>;
  /** The hedge plan for the analysis on screen; a later one stops an
   * earlier one still being drawn up, which then rejects. Absent where it
   * is not offered. */
  hedgePlan?(request: HedgePlanRequest): Promise<HedgePlanView>;
  /** Path statistics, asked for once the curves are drawn; absent where
   * they are not offered. */
  statistics?(request: StatisticsRequest): Promise<StatisticsView>;
  /** API keys and the environment; absent where there is no Settings drawer. */
  settings?: SettingsIpc;
  /** Backtests and the journal's calibration; absent where there is no
   * History view. */
  history?: HistoryIpc;
  /** The option quote stream; absent where quotes are only polled. */
  quotes?: QuotesIpc;
}

/** The quote stream's commands. */
export interface QuotesIpc {
  /** Says what is on screen live: an underlying and its legs' OCC symbols.
   * Its quotes are streamed to `onEvent` from now on, in place of whatever
   * was watched before. */
  watch(request: QuoteWatchRequest, onEvent: (event: QuoteEvent) => void): Promise<void>;
  /** Nothing live is on screen any more: the stream is closed. */
  unwatch(): Promise<void>;
}

/** The History view's commands. */
export interface HistoryIpc {
  /** Replays a rule over the underlying's history, telling `onProgress`
   * how far it is. A later run, or `cancelBacktest`, stops it, and it then
   * rejects as superseded. */
  backtest(
    request: BacktestRequest,
    onProgress: (progress: BacktestProgress) => void,
  ): Promise<BacktestView>;
  /** Stops the run in hand, if there is one. */
  cancelBacktest(): Promise<void>;
  /** The journal's closed trades against what was predicted at entry. */
  journalReport(): Promise<JournalReportView>;
}

/** The Settings drawer's commands. No reply carries a key. */
export interface SettingsIpc {
  get(): Promise<SettingsView>;
  /** Saves a pair; for this session's environment it also connects the account. */
  saveKeys(request: SaveKeysRequest): Promise<SettingsView>;
  /** Chooses the environment the next session starts on. */
  chooseEnvironment(environment: EnvironmentView): Promise<SettingsView>;
  /** Saves the FRED key and fetches the rates with it at once. */
  saveFredKey(request: SaveFredKeyRequest): Promise<SettingsView>;
  /** Fetches the rates from FRED now, on the saved key. */
  updateRates(): Promise<SettingsView>;
}

/** The order commands. Submit takes only the id a review returned. */
export interface TradingIpc {
  ticket(request: TicketRequest): Promise<TicketView>;
  reviewOrder(request: TicketRequest): Promise<ReviewedView>;
  submitOrder(reviewId: string): Promise<SubmittedView>;
  cancelOrder(brokerId: string): Promise<void>;
  orderStatus(brokerId: string): Promise<OrderStatusView>;
  /** Asks the broker for the order a submission left unanswered. */
  resolveOrder(reviewId: string): Promise<ResolvedView>;
  /** Orders that can still change, from this session or an earlier one. */
  openOrders(): Promise<OpenOrdersView>;
  enableLiveTrading(confirmation: string): Promise<void>;
  /** The journal's strategies with their P&L; absent where there is no
   * Positions drawer. */
  positions?(): Promise<PositionsView>;
  /** Groups ungrouped fills, by lot id, into one strategy. */
  groupLots?(lots: number[]): Promise<PositionsView>;
  /** Keeps a profit target and a loss limit with a journal position. */
  setPositionExits?(id: number, target: number | null, limit: number | null): Promise<PositionsView>;
}

/** True for the error a newer request causes; the UI ignores those. */
export function isSuperseded(error: unknown): boolean {
  return (error as IpcError | undefined)?.kind === "superseded";
}

/** The code of a refusal, such as `unanswered`; undefined for any other error. */
export function refusalCode(error: unknown): string | undefined {
  const e = error as IpcError | undefined;
  return e?.kind === "refused" ? e.code : undefined;
}

/** A failed command's message, for display. */
export function describeError(error: unknown): string {
  const e = error as IpcError | undefined;
  switch (e?.kind) {
    case "data":
    case "invalid":
    case "refused":
      return e.message;
    case "notFound":
      return `Nothing called ${e.name}`;
    default:
      return String(error);
  }
}

export const tauriIpc: Ipc = {
  loadFixture: (name) => invoke<FixtureView>(COMMANDS.loadFixture, { name }),
  analyze: async (request) =>
    decodeAnalysis(await invoke<ArrayBuffer>(COMMANDS.analyze, { request })),
  loadAccount: () => invoke<AccountView>(COMMANDS.loadAccount),
  loadChain: (request) => invoke<ChainView>(COMMANDS.loadChain, { request }),
  hedge: (request) => invoke<HedgeView>(COMMANDS.hedge, { request }),
  policy: (request) => invoke<PolicyView>(COMMANDS.policy, { request }),
  hedgePlan: (request) => invoke<HedgePlanView>(COMMANDS.hedgePlan, { request }),
  statistics: (request) => invoke<StatisticsView>(COMMANDS.statistics, { request }),
  history: {
    backtest: (request, onProgress) => {
      const channel = new Channel<BacktestProgress>();
      channel.onmessage = onProgress;
      return invoke<BacktestView>(COMMANDS.backtest, { request, onProgress: channel });
    },
    cancelBacktest: () => invoke<void>(COMMANDS.cancelBacktest),
    journalReport: () => invoke<JournalReportView>(COMMANDS.journalReport),
  },
  quotes: {
    watch: (request, onEvent) => {
      const channel = new Channel<QuoteEvent>();
      channel.onmessage = onEvent;
      return invoke<void>(COMMANDS.watchQuotes, { request, onEvent: channel });
    },
    unwatch: () => invoke<void>(COMMANDS.unwatchQuotes),
  },
  settings: {
    get: () => invoke<SettingsView>(COMMANDS.settings),
    saveKeys: (request) => invoke<SettingsView>(COMMANDS.saveKeys, { request }),
    chooseEnvironment: (environment) =>
      invoke<SettingsView>(COMMANDS.chooseEnvironment, { environment }),
    saveFredKey: (request) => invoke<SettingsView>(COMMANDS.saveFredKey, { request }),
    updateRates: () => invoke<SettingsView>(COMMANDS.updateRates),
  },
  trading: {
    ticket: (request) => invoke<TicketView>(COMMANDS.ticket, { request }),
    reviewOrder: (request) => invoke<ReviewedView>(COMMANDS.reviewOrder, { request }),
    submitOrder: (reviewId) => invoke<SubmittedView>(COMMANDS.submitOrder, { reviewId }),
    cancelOrder: (brokerId) => invoke<void>(COMMANDS.cancelOrder, { brokerId }),
    orderStatus: (brokerId) => invoke<OrderStatusView>(COMMANDS.orderStatus, { brokerId }),
    openOrders: () => invoke<OpenOrdersView>(COMMANDS.openOrders),
    resolveOrder: (reviewId) => invoke<ResolvedView>(COMMANDS.resolveOrder, { reviewId }),
    enableLiveTrading: (confirmation) =>
      invoke<void>(COMMANDS.enableLiveTrading, { confirmation }),
    positions: () => invoke<PositionsView>(COMMANDS.positions),
    groupLots: (lots) => invoke<PositionsView>(COMMANDS.groupLots, { lots }),
    setPositionExits: (id, target, limit) =>
      invoke<PositionsView>(COMMANDS.setPositionExits, { id, target, limit }),
  },
};
