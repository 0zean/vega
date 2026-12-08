// @vitest-environment jsdom
// Plan unit M10-06: the Settings drawer, and the badge of check 4. Check
// numbers refer to docs/PLAN.md. What saving does in the shell is
// `apps/desktop/src-tauri/tests/m10_06_settings.rs`.
//
// The keys typed here are made up for the test.
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, describe, expect, test } from "vitest";
import { App } from "../src/App";
import type { AccountView, EnvironmentView, FixtureView, SaveKeysRequest, SettingsView } from "../src/bindings";
import type { Ipc } from "../src/ipc";
import { LIVE_NEEDS_KEYS, NEXT_START } from "../src/screen/Settings";
import { readJson } from "./fixtures";

const ACCOUNT = readJson<AccountView>("account.json");
const KEY_ID = "PKTESTDRAWER00000001";
const SECRET_KEY = "drawersecret0000000000000000000000000001";

const UVXY: FixtureView = {
  id: "uvxy",
  fixtures: [{ id: "uvxy", underlying: "UVXY" }],
  underlying: "UVXY",
  spot: 23.41,
  asOf: "2026-11-27T21:00:00Z",
  asOfDate: "2026-11-27",
  presets: [],
  expiries: [],
};

const NO_KEYS: SettingsView = {
  environment: "paper",
  paperKeys: false,
  liveKeys: false,
  connected: false,
  nextEnvironment: "paper",
  needsKeys: true,
  fredKey: false,
  rates: { source: "builtIn", asOf: "2026-12-02", problem: null },
};

/** A shell in memory: the settings it holds, and everything asked of it. */
function fake(start: SettingsView, options: { accountFails?: string } = {}) {
  let view = start;
  const saved: SaveKeysRequest[] = [];
  const chosen: EnvironmentView[] = [];
  let accountCalls = 0;
  const ipc: Ipc = {
    loadFixture: async () => UVXY,
    analyze: () => new Promise(() => {}),
    loadAccount: async () => {
      accountCalls += 1;
      if (options.accountFails) throw { kind: "data", message: options.accountFails };
      return view.connected ? ACCOUNT : { environment: view.environment, balances: null, liveTrading: false };
    },
    loadChain: () => new Promise(() => {}),
    settings: {
      get: async () => view,
      saveKeys: async (request) => {
        saved.push(request);
        const mine = request.environment === view.environment;
        view = {
          ...view,
          paperKeys: view.paperKeys || request.environment === "paper",
          liveKeys: view.liveKeys || request.environment === "live",
          connected: view.connected || mine,
          needsKeys: view.needsKeys && !mine,
        };
        return view;
      },
      chooseEnvironment: async (environment) => {
        chosen.push(environment);
        if (environment === "live" && !view.liveKeys) throw { kind: "invalid", message: LIVE_NEEDS_KEYS };
        view = { ...view, nextEnvironment: environment };
        return view;
      },
      saveFredKey: async () => view,
      updateRates: async () => view,
    },
  };
  return { ipc, saved, chosen, accountCalls: () => accountCalls };
}

function open(shell: ReturnType<typeof fake>) {
  render(<App ipc={shell.ipc} fixtureId="uvxy" />);
}

async function drawer() {
  return screen.findByRole("complementary", { name: "Settings" });
}

function typeKeys(form: HTMLElement, keyId: string, secretKey: string) {
  fireEvent.change(within(form).getByLabelText("Key ID"), { target: { value: keyId } });
  fireEvent.change(within(form).getByLabelText("Secret key"), { target: { value: secretKey } });
}

afterEach(cleanup);

describe("settings drawer", () => {
  // Check 5, the UI's half: the shell says no account is connected.
  test("M10-06 5: with no keys the app opens on the Settings drawer", async () => {
    open(fake(NO_KEYS));
    const settings = await drawer();
    expect(settings.querySelector('[data-settings="needsKeys"]')?.textContent).toMatch(
      /No API keys are saved for paper/,
    );
    expect(settings.querySelector('[data-settings="paperKeys"]')?.textContent).toBe("None saved");
  });

  test("M10-06 5: with an account connected the drawer stays shut until asked for", async () => {
    open(fake({ ...NO_KEYS, paperKeys: true, connected: true, needsKeys: false }));
    const button = await screen.findByRole("button", { name: "Settings" });
    await screen.findByText("Net liq $48,210.55");
    expect(screen.queryByRole("complementary", { name: "Settings" })).toBeNull();
    fireEvent.click(button);
    const settings = await drawer();
    expect(settings.querySelector('[data-settings="paperKeys"]')?.textContent).toBe("Saved in the keychain");
    fireEvent.click(within(settings).getByRole("button", { name: "Close" }));
    expect(screen.queryByRole("complementary", { name: "Settings" })).toBeNull();
  });

  // Check 1, the UI's half.
  test("M10-06 1: saving keys sends them once, clears the form and reads the account with no restart", async () => {
    const shell = fake(NO_KEYS);
    open(shell);
    const settings = await drawer();
    await screen.findByText("No API keys saved");
    const before = shell.accountCalls();
    const form = within(settings).getByRole("form", { name: "Paper API keys" });
    const save = within(form).getByRole("button", { name: "Save paper keys" }) as HTMLButtonElement;
    // Half a pair cannot be sent.
    expect(save.disabled).toBe(true);
    typeKeys(form, KEY_ID, "");
    expect(save.disabled).toBe(true);
    typeKeys(form, KEY_ID, SECRET_KEY);
    expect(save.disabled).toBe(false);
    // The secret is typed into a password field.
    expect((within(form).getByLabelText("Secret key") as HTMLInputElement).type).toBe("password");

    fireEvent.click(save);

    await within(form).findByText("Saved and connected.");
    expect(shell.saved).toEqual([{ environment: "paper", keyId: KEY_ID, secretKey: SECRET_KEY }]);
    // The account is read again, and its figures arrive in the same window.
    await screen.findByText("Net liq $48,210.55");
    expect(shell.accountCalls()).toBe(before + 1);
    // Nothing on the page holds a key any more.
    expect((within(form).getByLabelText("Key ID") as HTMLInputElement).value).toBe("");
    expect((within(form).getByLabelText("Secret key") as HTMLInputElement).value).toBe("");
    expect(document.body.innerHTML).not.toContain(KEY_ID);
    expect(document.body.innerHTML).not.toContain(SECRET_KEY);
    expect(settings.querySelector('[data-settings="needsKeys"]')).toBeNull();
    expect(settings.querySelector('[data-settings="paperKeys"]')?.textContent).toBe("Saved in the keychain");
  });

  test("M10-06 2: a refused save shows the shell's words and keeps what was typed", async () => {
    const shell = fake(NO_KEYS);
    shell.ipc.settings = {
      ...shell.ipc.settings!,
      saveKeys: async () => {
        throw { kind: "data", message: "The keys could not be saved: keychain: the keychain is locked" };
      },
    };
    open(shell);
    const form = within(await drawer()).getByRole("form", { name: "Paper API keys" });
    typeKeys(form, KEY_ID, SECRET_KEY);
    fireEvent.click(within(form).getByRole("button", { name: "Save paper keys" }));
    const alert = await within(form).findByRole("alert");
    expect(alert.textContent).toBe("The keys could not be saved: keychain: the keychain is locked");
    expect((within(form).getByLabelText("Key ID") as HTMLInputElement).value).toBe(KEY_ID);
  });

  // Check 3
  test("M10-06 3: Live is offered only when live keys are saved", async () => {
    const shell = fake({ ...NO_KEYS, paperKeys: true, connected: true, needsKeys: false });
    open(shell);
    fireEvent.click(await screen.findByRole("button", { name: "Settings" }));
    const settings = await drawer();
    const live = within(settings).getByRole("radio", { name: "Start on Live" }) as HTMLInputElement;
    const paper = within(settings).getByRole("radio", { name: "Start on Paper" }) as HTMLInputElement;
    expect(live.disabled).toBe(true);
    expect(paper.checked).toBe(true);
    expect(within(settings).getByText(LIVE_NEEDS_KEYS)).toBeTruthy();

    // Live keys saved: on a paper session they connect nothing.
    const form = within(settings).getByRole("form", { name: "Live API keys" });
    typeKeys(form, KEY_ID, SECRET_KEY);
    const calls = shell.accountCalls();
    fireEvent.click(within(form).getByRole("button", { name: "Save live keys" }));
    await within(form).findByText("Saved.");
    expect(shell.accountCalls()).toBe(calls);

    await waitFor(() => expect(live.disabled).toBe(false));
    expect(within(settings).queryByText(LIVE_NEEDS_KEYS)).toBeNull();
    fireEvent.click(live);
    await waitFor(() => expect(live.checked).toBe(true));
    expect(shell.chosen).toEqual(["live"]);
    // Choosing it is for the next start, and enables nothing: this
    // session's badge is still Paper, with no live trading on.
    expect(settings.querySelector('[data-settings="restart"]')?.textContent).toBe(NEXT_START);
    expect(settings.querySelector('[data-settings="session"]')?.textContent).toBe("This session is on Paper.");
    const bar = screen.getByRole("banner", { name: "Account" });
    expect(within(bar).getByText("Paper")).toBeTruthy();
    expect(within(bar).queryByText("Live trading on")).toBeNull();
    expect(within(bar).queryByText(/Enable live trading/)).toBeNull();
  });

  test("M10-06 3: a session on live shows Live and still asks before live trading is on", async () => {
    const shell = fake({
      ...NO_KEYS,
      environment: "live",
      paperKeys: true,
      liveKeys: true,
      connected: true,
      nextEnvironment: "live",
      needsKeys: false,
    });
    shell.ipc.loadAccount = async () => ({ ...ACCOUNT, environment: "live", liveTrading: false });
    shell.ipc.trading = {
      ticket: () => new Promise(() => {}),
      reviewOrder: () => new Promise(() => {}),
      submitOrder: () => new Promise(() => {}),
      cancelOrder: async () => {},
      orderStatus: () => new Promise(() => {}),
      resolveOrder: () => new Promise(() => {}),
      openOrders: async () => ({ orders: [], fills: 0, journalProblem: null }),
      enableLiveTrading: async () => {},
    };
    open(shell);
    const bar = await screen.findByRole("banner", { name: "Account" });
    await within(bar).findByText("Live");
    expect(within(bar).queryByText("Live trading on")).toBeNull();
    expect(within(bar).getByRole("button", { name: "Enable live trading…" })).toBeTruthy();
  });

  // Check 4
  test("M10-06 4: when the account call fails the badge reads Unknown, never Paper", async () => {
    const shell = fake(
      { ...NO_KEYS, paperKeys: true, connected: true, needsKeys: false },
      { accountFails: "Alpaca refused the API keys (401)" },
    );
    open(shell);
    const bar = await screen.findByRole("banner", { name: "Account" });
    // At no moment, from the first, does the badge name an environment.
    expect(within(bar).queryByText("Paper")).toBeNull();
    const badge = await within(bar).findByText("Unknown");
    expect(badge.classList.contains("unknown")).toBe(true);
    expect(within(bar).queryByText("Paper")).toBeNull();
    expect(within(bar).queryByText("Live")).toBeNull();
    expect(within(bar).getByText("Account unavailable").getAttribute("title")).toBe(
      "Alpaca refused the API keys (401)",
    );
  });
});
