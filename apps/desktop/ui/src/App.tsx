import { useCallback, useEffect, useRef, useState } from "react";
import type { FixtureView } from "./bindings";
import { addLeg, type Draft, EMPTY_DRAFT } from "./chain/rows";
import { describeError as describe, type Ipc, isSuperseded } from "./ipc";
import type { DecodedAnalysis } from "./payload";
import { DateControl, StrategyBar, SymbolBar } from "./screen/Bars";
import { ChainDrawer, type LegClick } from "./screen/ChainDrawer";
import { ChartPanel } from "./screen/ChartPanel";
import { StatsColumn } from "./screen/StatsColumn";
import { type AccountState, TopBar, accountFailure } from "./screen/TopBar";

/**
 * The one screen: symbol bar, strategy bar, chart with date control, and
 * statistics, with the chain drawer over it when open. Only the response to
 * the latest request is ever shown.
 */
export function App({ ipc, fixtureId = "test" }: { ipc: Ipc; fixtureId?: string }) {
  const [fixture, setFixture] = useState<FixtureView | null>(null);
  const [preset, setPreset] = useState<string>("");
  const [days, setDays] = useState(0);
  const [analysis, setAnalysis] = useState<DecodedAnalysis | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [account, setAccount] = useState<AccountState>({ status: "loading" });
  const [chainOpen, setChainOpen] = useState(false);
  const [draft, setDraft] = useState<Draft>(EMPTY_DRAFT);
  const latest = useRef(0);

  const onLeg = useCallback((c: LegClick) => {
    setDraft((d) => addLeg(d, c.underlying, c.expiry, c.strike, c.right, c.cell, c.quantity));
  }, []);

  // The account is independent of the chart: a failure here never blocks it.
  useEffect(() => {
    ipc.loadAccount().then(
      (loaded) => setAccount({ status: "loaded", account: loaded }),
      (e: unknown) => setAccount({ status: "failed", message: accountFailure(e) }),
    );
  }, [ipc]);

  useEffect(() => {
    ipc.loadFixture(fixtureId).then(
      (loaded) => {
        setFixture(loaded);
        setPreset((current) => current || (loaded.presets[0]?.id ?? ""));
      },
      (e: unknown) => setError(describe(e)),
    );
  }, [ipc, fixtureId]);

  const request = useCallback(
    (fixture: FixtureView, preset: string, days: number) => {
      const id = ++latest.current;
      ipc.analyze({ fixture: fixture.id, preset, evaluateDays: days }).then(
        (result) => {
          if (id !== latest.current) return;
          setAnalysis(result);
          setError(null);
        },
        (e: unknown) => {
          if (id !== latest.current || isSuperseded(e)) return;
          setError(describe(e));
        },
      );
    },
    [ipc],
  );

  useEffect(() => {
    if (fixture && preset) request(fixture, preset, days);
  }, [fixture, preset, days, request]);

  if (!fixture) {
    return <main className="app loading">{error ? <p role="alert">{error}</p> : "Loading…"}</main>;
  }
  const view = analysis?.view ?? null;
  return (
    <main className="app">
      <TopBar state={account} />
      <SymbolBar fixture={fixture} chainOpen={chainOpen} onChain={() => setChainOpen((o) => !o)} />
      <StrategyBar
        fixture={fixture}
        preset={preset}
        view={view}
        onPreset={setPreset}
        draft={draft}
        onClearDraft={() => setDraft(EMPTY_DRAFT)}
      />
      <div className="workspace">
        <section className="chart-panel" aria-label="Risk profile">
          {error && (
            <p role="alert" className="error">
              {error}
            </p>
          )}
          <ChartPanel analysis={analysis} />
          <DateControl days={days} view={view} onDays={setDays} />
        </section>
        <StatsColumn view={view} />
      </div>
      {chainOpen && <ChainDrawer ipc={ipc} onLeg={onLeg} onClose={() => setChainOpen(false)} />}
    </main>
  );
}
