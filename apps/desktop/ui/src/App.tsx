import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { type AnalysisSource, type FixtureView, LIVE_CONFIRMATION, type ModelRequest } from "./bindings";
import { addLeg, analysisSource, type Draft, EMPTY_DRAFT, sameSource } from "./chain/rows";
import { describeError as describe, type Ipc, isSuperseded } from "./ipc";
import type { DecodedAnalysis } from "./payload";
import type { Ghost } from "./chart/model";
import { DEFAULT_MODEL, DateControl, ModelControls, StrategyBar, SymbolBar } from "./screen/Bars";
import { ChainDrawer, type LegClick } from "./screen/ChainDrawer";
import { ChartPanel } from "./screen/ChartPanel";
import { StatsColumn } from "./screen/StatsColumn";
import { Ticket } from "./screen/Ticket";
import { type AccountState, TopBar, accountFailure } from "./screen/TopBar";

/**
 * The one screen: symbol bar, strategy bar, chart with date control, and
 * statistics, with the chain drawer over it when open. Only the response to
 * the latest request is ever shown.
 */
export function App({ ipc, fixtureId: initialFixture = "test" }: { ipc: Ipc; fixtureId?: string }) {
  const [fixtureId, setFixtureId] = useState(initialFixture);
  const [fixture, setFixture] = useState<FixtureView | null>(null);
  const [preset, setPreset] = useState<string>("");
  const [days, setDays] = useState(0);
  const [analysis, setAnalysis] = useState<DecodedAnalysis | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [account, setAccount] = useState<AccountState>({ status: "loading" });
  const [chainOpen, setChainOpen] = useState(false);
  const [ticketOpen, setTicketOpen] = useState(false);
  const [draft, setDraft] = useState<Draft>(EMPTY_DRAFT);
  const [model, setModel] = useState<ModelRequest>(DEFAULT_MODEL);
  // While a what-if is active: the horizon curve it is compared against.
  const [ghost, setGhost] = useState<Ghost | undefined>(undefined);
  const latest = useRef(0);

  // Changing the live legs starts the date control again from today.
  const onLeg = useCallback((c: LegClick) => {
    setDraft((d) => addLeg(d, c.underlying, c.expiry, c.strike, c.right, c.cell, c.quantity));
    setDays(0);
  }, []);
  const clearDraft = useCallback(() => {
    setDraft(EMPTY_DRAFT);
    setDays(0);
  }, []);
  // Picking a template leaves the live legs for the fixture's strategy.
  const onPreset = useCallback(
    (id: string) => {
      setPreset(id);
      if (draft.legs.length > 0) clearDraft();
    },
    [draft, clearDraft],
  );

  // The account is independent of the chart: a failure here never blocks it.
  const loadAccount = useCallback(() => {
    ipc.loadAccount().then(
      (loaded) => setAccount({ status: "loaded", account: loaded }),
      (e: unknown) => setAccount({ status: "failed", message: accountFailure(e) }),
    );
  }, [ipc]);
  useEffect(loadAccount, [loadAccount]);

  const trading = ipc.trading;
  const onEnableLive = useMemo(
    () =>
      trading
        ? () => {
            trading.enableLiveTrading(LIVE_CONFIRMATION).then(loadAccount, (e: unknown) =>
              setError(describe(e)),
            );
          }
        : undefined,
    [trading, loadAccount],
  );

  // Another underlying starts again: its first preset, today, no what-if.
  const onFixture = useCallback((id: string) => {
    setFixtureId(id);
    setPreset("");
    setDays(0);
    setGhost(undefined);
  }, []);

  const onWhatIf = useCallback(() => {
    setGhost((active) =>
      active || !analysis ? undefined : { grid: analysis.curves.grid, values: analysis.curves.horizon },
    );
  }, [analysis]);

  useEffect(() => {
    ipc.loadFixture(fixtureId).then(
      (loaded) => {
        setFixture(loaded);
        setPreset((current) =>
          loaded.presets.some((p) => p.id === current) ? current : (loaded.presets[0]?.id ?? ""),
        );
      },
      (e: unknown) => setError(describe(e)),
    );
  }, [ipc, fixtureId]);

  // Live legs, while there are any, replace the fixture's preset.
  const source = useMemo(() => analysisSource(draft, fixture, preset), [draft, fixture, preset]);

  const request = useCallback(
    (source: AnalysisSource, days: number, model: ModelRequest) => {
      const id = ++latest.current;
      ipc.analyze({ source, evaluateDays: days, model }).then(
        (result) => {
          if (id !== latest.current) return;
          setAnalysis(result);
          setError(null);
        },
        (e: unknown) => {
          if (id !== latest.current || isSuperseded(e)) return;
          setError(describe(e));
          // Never leave another strategy's chart under this one's error.
          setAnalysis((shown) => (shown && sameSource(shown.view.source, source) ? shown : null));
        },
      );
    },
    [ipc],
  );

  useEffect(() => {
    if (source) request(source, days, model);
  }, [source, days, model, request]);

  if (!fixture) {
    return <main className="app loading">{error ? <p role="alert">{error}</p> : "Loading…"}</main>;
  }
  const view = analysis?.view ?? null;
  return (
    <main className="app">
      <TopBar state={account} onEnableLive={onEnableLive} />
      <SymbolBar
        fixture={fixture}
        live={view?.source.kind === "live" ? view : null}
        chainOpen={chainOpen}
        onChain={() => setChainOpen((o) => !o)}
        onFixture={onFixture}
      />
      <StrategyBar
        fixture={fixture}
        preset={preset}
        view={view}
        onPreset={onPreset}
        draft={draft}
        onClearDraft={clearDraft}
        onReview={trading && source ? () => setTicketOpen(true) : undefined}
      />
      <div className="workspace">
        <section className="chart-panel" aria-label="Risk profile">
          {error && (
            <p role="alert" className="error">
              {error}
            </p>
          )}
          <ChartPanel analysis={analysis} ghost={ghost} />
          <DateControl
            days={days}
            view={view}
            onDays={setDays}
            whatIf={ghost !== undefined}
            onWhatIf={onWhatIf}
          />
          <ModelControls model={model} view={view} onModel={setModel} />
        </section>
        <StatsColumn view={view} />
      </div>
      {chainOpen && <ChainDrawer ipc={ipc} onLeg={onLeg} onClose={() => setChainOpen(false)} />}
      {trading && source && ticketOpen && (
        <Ticket
          key={JSON.stringify(source)}
          trading={trading}
          source={source}
          onClose={() => setTicketOpen(false)}
        />
      )}
    </main>
  );
}
