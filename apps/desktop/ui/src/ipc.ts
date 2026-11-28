// The UI's only door to the shell. Components receive an `Ipc` rather than
// calling Tauri directly, so tests can hand them a fake.

import { invoke } from "@tauri-apps/api/core";
import {
  type AccountView,
  type AnalyzeRequest,
  COMMANDS,
  type FixtureView,
  type IpcError,
} from "./bindings";
import { type DecodedAnalysis, decodeAnalysis } from "./payload";

export interface Ipc {
  loadFixture(name: string): Promise<FixtureView>;
  analyze(request: AnalyzeRequest): Promise<DecodedAnalysis>;
  loadAccount(): Promise<AccountView>;
}

/** True for the error a newer request causes; the UI ignores those. */
export function isSuperseded(error: unknown): boolean {
  return (error as IpcError | undefined)?.kind === "superseded";
}

export const tauriIpc: Ipc = {
  loadFixture: (name) => invoke<FixtureView>(COMMANDS.loadFixture, { name }),
  analyze: async (request) =>
    decodeAnalysis(await invoke<ArrayBuffer>(COMMANDS.analyze, { request })),
  loadAccount: () => invoke<AccountView>(COMMANDS.loadAccount),
};
