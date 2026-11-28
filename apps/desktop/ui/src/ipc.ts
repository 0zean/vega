// The UI's only door to the shell. Components receive an `Ipc` rather than
// calling Tauri directly, so tests can hand them a fake.

import { invoke } from "@tauri-apps/api/core";
import {
  type AccountView,
  type AnalyzeRequest,
  type ChainRequest,
  type ChainView,
  COMMANDS,
  type FixtureView,
  type IpcError,
} from "./bindings";
import { type DecodedAnalysis, decodeAnalysis } from "./payload";

export interface Ipc {
  loadFixture(name: string): Promise<FixtureView>;
  analyze(request: AnalyzeRequest): Promise<DecodedAnalysis>;
  loadAccount(): Promise<AccountView>;
  loadChain(request: ChainRequest): Promise<ChainView>;
}

/** True for the error a newer request causes; the UI ignores those. */
export function isSuperseded(error: unknown): boolean {
  return (error as IpcError | undefined)?.kind === "superseded";
}

/** A failed command's message, for display. */
export function describeError(error: unknown): string {
  const e = error as IpcError | undefined;
  switch (e?.kind) {
    case "data":
    case "invalid":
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
};
