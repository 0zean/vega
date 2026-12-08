import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  type AnalysisSource,
  type ChainView,
  type EnvironmentView,
  type ExtremeView,
  type FixtureView,
  type HedgePlanRequest,
  type HedgePlanView,
  type HedgeRequest,
  type HedgeView,
  type PlanStepView,
  LIVE_CONFIRMATION,
  type ModelRequest,
  type PositionTicket,
  type PositionView,
  type QuoteEvent,
  type SettingsView,
  type StatisticsView,
  type TemplateView,
  type TradeRequest,
} from "./bindings";
import {
  type Listed,
  legsFromView,
  moveToStrike,
  nearestStrike,
  strikeHandles,
} from "./chain/edit";
import {
  addLeg,
  analysisSource,
  type Draft,
  type DraftLeg,
  EMPTY_DRAFT,
  sameSource,
  withoutEntries,
} from "./chain/rows";
import { type QuotesMoved, REANALYSE_EVERY_MS, applyQuotes } from "./chain/quotes";
import { describeError as describe, type Ipc, isSuperseded } from "./ipc";
import type { DecodedAnalysis } from "./payload";
import type { Ghost } from "./chart/model";
import { DEFAULT_MODEL, DateControl, ModelControls, StrategyBar, SymbolBar } from "./screen/Bars";
import { ChainDrawer, type LegClick } from "./screen/ChainDrawer";
import { ChartPanel, type StrikeDragHandlers } from "./screen/ChartPanel";
import { HedgePlan, planMarkers } from "./screen/HedgePlan";
import {
  DEFAULT_TIGHTNESS,
  HedgeStrip,
  type PolicyState,
  riskAversionAt,
} from "./screen/HedgeStrip";
import { StatsColumn } from "./screen/StatsColumn";
import type { PathFigures } from "./screen/stats";
import { OpenOrders } from "./screen/OpenOrders";
import { History } from "./screen/History";
import { Positions } from "./screen/Positions";
import { Settings } from "./screen/Settings";
import { Ticket } from "./screen/Ticket";
import { type AccountState, TopBar, accountFailure } from "./screen/TopBar";

/** The hedge strip's defaults: 20 basis points to trade shares, a middling
 * risk aversion, and no IV response to spot until one is fitted (M5-02). */
/** Why Review is off on a fixture: orders are priced on a live chain only. */
export const OFFLINE_ORDERS =
  "Orders need a live chain. This is an offline fixture: open Chain and add the legs from it.";

/** How often the chain of the live strategy on screen is loaded again. */
export const CHAIN_EVERY_MS = 30_000;

/** A chain as last loaded: the moment its quotes describe, and when it came. */
type ChainStamp = {
  /** As of the newest quote on screen, streamed quotes included. */
  asOf: string;
  /** As of its last load: what a reload moves, and with it the analysis. */
  loadedAsOf: string;
  at: number;
  /** The moment the newest streamed quote describes, on this machine's
   * clock; null until one has come. */
  quotedAt: number | null;
  spot: number;
  templates: TemplateView[];
  /** The contracts it lists: what a leg can be edited onto. */
  expiries: Listed[];
};

/** What the chart says while a live symbol has no legs yet. */
export const NO_LEGS = "No legs yet. Open Chain and add legs from it.";

/** What makes the legs on screen the ones a position was loaded with. */
function legsKey(legs: { symbol: string; leg: { quantity: number } }[]): string {
  return JSON.stringify(legs.map((l) => [l.symbol, l.leg.quantity]));
}

/**
 * The target a strategy starts with: half its maximum profit, to the cent,
 * where that is one amount. An unlimited profit has no half.
 */
export function defaultTarget(view: { maxProfit: ExtremeView } | null): number | null {
  if (!view || view.maxProfit.kind !== "bounded" || !(view.maxProfit.amount > 0)) return null;
  return Math.round(view.maxProfit.amount * 50) / 100;
}

/**
 * A leg's handle being dragged: the legs and the analysis as they were
 * when it was taken hold of, the strike the pointer is nearest now, and
 * the analysis of the legs at a strike it has been over, once that came.
 */
interface StrikeDrag {
  /** Which drag this is, so a reply that outlives its drag is known. */
  id: number;
  index: number;
  legs: DraftLeg[];
  from: number;
  strike: number;
  before: DecodedAnalysis;
  preview: { strike: number; analysis: DecodedAnalysis } | null;
}

const HEDGE_COST = 0.002;
const SPOT_VOL_PER_DOLLAR = 0;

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
  const [analysisHeld, setAnalysis] = useState<DecodedAnalysis | null>(null);
  // What the analysis on screen was asked with: its path statistics are
  // asked for with the same, once it is drawn.
  const [drawn, setDrawn] = useState<{ source: AnalysisSource; model: ModelRequest } | null>(
    null,
  );
  // The last path statistics answered: `base` is the strategy, model and
  // target they are for, `key` that and the chain's moment.
  const [statsHeld, setStats] = useState<{
    base: string;
    key: string;
    view: StatisticsView | null;
    error: string | null;
  } | null>(null);
  // The profit target, in dollars: undefined until one is set or cleared,
  // and until then half the strategy's maximum profit where that is one
  // amount. The loss limit, below zero, has no default.
  const [targetSet, setTargetSet] = useState<number | null | undefined>(undefined);
  const [limit, setLimit] = useState<number | null>(null);
  // The journal position the legs on screen were loaded from, with those
  // legs: it is that position only while they are still the legs.
  const [held, setHeld] = useState<{ id: number; legs: string } | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [account, setAccount] = useState<AccountState>({ status: "loading" });
  const [chainOpen, setChainOpen] = useState(false);
  const [ticketOpen, setTicketOpen] = useState(false);
  // An adjustment's trades pre-fill the ticket instead of opening the strategy.
  const [ticketTrades, setTicketTrades] = useState<TradeRequest[] | undefined>(undefined);
  const [positionsOpen, setPositionsOpen] = useState(false);
  const [historyOpen, setHistoryOpen] = useState(false);
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [settings, setSettings] = useState<SettingsView | null>(null);
  const [settingsProblem, setSettingsProblem] = useState<string | null>(null);
  // A close or roll of a journal position, in a ticket of its own.
  const [positionTicket, setPositionTicket] = useState<{
    underlying: string;
    source: AnalysisSource;
    action: PositionTicket;
  } | null>(null);
  // The session's fills, as the open orders last counted them.
  const [fills, setFills] = useState(0);
  const [hedgeHeld, setHedge] = useState<HedgeView | null>(null);
  // The band's tightness, as a stop of the strip's control.
  const [tightness, setTightness] = useState(DEFAULT_TIGHTNESS);
  const [policy, setPolicy] = useState<PolicyState>({ status: "idle" });
  // Counts band simulations asked for, so a late answer is dropped.
  const policyAsked = useRef(0);
  // The hedge plan last answered, with the request it answers.
  const [planHeld, setPlan] = useState<{ base: string; view: HedgePlanView } | null>(null);
  // The plan step pointed at, in its table or on the chart.
  const [planHover, setPlanHover] = useState<string | null>(null);
  const [explorerOpen, setExplorerOpen] = useState(false);
  // The adjustment selected, by its label: a refreshed strip may reorder.
  const [selectedLabel, setSelectedLabel] = useState<string | null>(null);
  // Each live underlying's chain, as last loaded by anything on screen.
  const [chains, setChains] = useState<Record<string, ChainStamp>>({});
  // The live underlying on screen; null while an offline fixture is.
  const [liveSymbol, setLiveSymbol] = useState<string | null>(null);
  // The template whose legs are on the live chain, until they are edited.
  const [liveTemplate, setLiveTemplate] = useState<string | null>(null);
  // Offline: a leg of the preset has been edited, so the draft's legs, not
  // the preset's, are what is on screen, even when none are left.
  const [edited, setEdited] = useState(false);
  // Why the symbol last entered could not be loaded, and whether one is
  // being loaded now.
  const [symbolProblem, setSymbolProblem] = useState<string | null>(null);
  const [symbolLoading, setSymbolLoading] = useState(false);
  const symbolAsked = useRef(0);
  // Moves when the symbol bar changes the underlying, so an open drawer
  // starts again on it.
  const [drawerKey, setDrawerKey] = useState(0);
  const [draft, setDraft] = useState<Draft>(EMPTY_DRAFT);
  const [model, setModel] = useState<ModelRequest>(DEFAULT_MODEL);
  // The underlying whose distribution was picked by hand. Any other starts
  // on its own default: L3 where its scoreboard's gate says so, else L0.
  const pickedFor = useRef<string | null>(null);
  // While a what-if is active: the horizon curve it is compared against.
  const [ghost, setGhost] = useState<Ghost | undefined>(undefined);
  const latest = useRef(0);
  // A leg's handle being dragged along the price axis.
  const [strikeDrag, setStrikeDrag] = useState<StrikeDrag | null>(null);
  // The same for the replies still on their way, with whether one is: a
  // drag has at most one analysis in flight.
  const dragNow = useRef<StrikeDrag | null>(null);
  const dragFlying = useRef(false);
  const dragCount = useRef(0);

  const clearDraft = useCallback(() => {
    setDraft(EMPTY_DRAFT);
    setLiveTemplate(null);
    setEdited(false);
    setDays(0);
    setTargetSet(undefined);
    setLimit(null);
    setHeld(null);
  }, []);
  // Another underlying starts again: no legs, no ticket, no explorer, today.
  const startAgain = useCallback(() => {
    clearDraft();
    setTicketOpen(false);
    setTicketTrades(undefined);
    setExplorerOpen(false);
    setSelectedLabel(null);
    setGhost(undefined);
    pickedFor.current = null;
    setModel((m) =>
      m.distribution === DEFAULT_MODEL.distribution
        ? m
        : { ...m, distribution: DEFAULT_MODEL.distribution },
    );
  }, [clearDraft]);
  // Changing the live legs starts the date control again from today. A leg
  // from another underlying's chain makes that the one on screen.
  const onLeg = useCallback(
    (c: LegClick) => {
      if (c.underlying !== liveSymbol) {
        startAgain();
        setLiveSymbol(c.underlying);
      }
      // A leg added to a held position makes it another one: at mids.
      setDraft((d) =>
        addLeg(
          { ...d, legs: withoutEntries(d.legs) },
          c.underlying,
          c.expiry,
          c.strike,
          c.right,
          c.cell,
          c.quantity,
        ),
      );
      // Legs changed by hand are no longer the template's.
      setLiveTemplate(null);
      setDays(0);
    },
    [liveSymbol, startAgain],
  );
  // Offline: one of the fixture's strategies or a template on its chain,
  // as it stands: any edits to the legs on screen are dropped.
  const onPreset = useCallback(
    (id: string) => {
      clearDraft();
      setPreset(id);
    },
    [clearDraft],
  );

  // The account is independent of the chart: a failure here never blocks it.
  const loadAccount = useCallback(() => {
    ipc.loadAccount().then(
      (loaded) => setAccount({ status: "loaded", account: loaded }),
      (e: unknown) => setAccount({ status: "failed", message: accountFailure(e) }),
    );
  }, [ipc]);
  useEffect(loadAccount, [loadAccount]);
  // The settings are read once at the start; with no account connected the
  // app opens on the drawer, where the keys are entered.
  const settingsIpc = ipc.settings;
  useEffect(() => {
    if (!settingsIpc) return;
    let stale = false;
    settingsIpc.get().then(
      (loaded) => {
        if (stale) return;
        setSettings(loaded);
        if (loaded.needsKeys) setSettingsOpen(true);
      },
      (e: unknown) => {
        if (!stale) setSettingsProblem(describe(e));
      },
    );
    return () => {
      stale = true;
    };
  }, [settingsIpc]);
  // Keys saved for this session's environment connect the account at once:
  // its figures are read again, with no restart.
  const onSettings = useCallback(
    (next: SettingsView, saved: EnvironmentView | null) => {
      setSettings(next);
      setSettingsProblem(null);
      if (saved === next.environment) loadAccount();
    },
    [loadAccount],
  );

  // A fill moves the balances: read them again when the count of fills does.
  const fillsSeen = useRef<number | null>(null);
  const onFills = useCallback(
    (fills: number) => {
      const before = fillsSeen.current;
      fillsSeen.current = fills;
      setFills(fills);
      if (before !== null && fills !== before) loadAccount();
    },
    [loadAccount],
  );

  const noteChain = useCallback((chain: ChainView) => {
    setChains((held) => ({
      ...held,
      [chain.underlying]: {
        asOf: chain.asOf,
        loadedAsOf: chain.asOf,
        at: Date.now(),
        quotedAt: held[chain.underlying]?.quotedAt ?? null,
        spot: chain.spot,
        templates: chain.templates,
        expiries: chain.expiries,
      },
    }));
  }, []);

  // A symbol entered in the symbol bar: its live chain, or the reason
  // there is none, in which case what is on screen stays.
  const onSymbol = useCallback(
    (symbol: string) => {
      const id = ++symbolAsked.current;
      setSymbolLoading(true);
      setSymbolProblem(null);
      ipc.loadChain({ underlying: symbol, includeNonstandard: false }).then(
        (chain) => {
          if (id !== symbolAsked.current) return;
          setSymbolLoading(false);
          noteChain(chain);
          startAgain();
          setLiveSymbol(chain.underlying);
          setDrawerKey((k) => k + 1);
        },
        (e: unknown) => {
          if (id !== symbolAsked.current) return;
          setSymbolLoading(false);
          setSymbolProblem(describe(e));
        },
      );
    },
    [ipc, noteChain, startAgain],
  );

  const loadChainOf = useCallback(
    (underlying: string) =>
      ipc.loadChain({ underlying, includeNonstandard: false }).then(noteChain),
    [ipc, noteChain],
  );
  // A position picked in the drawer: its legs on its underlying's live
  // chain, each at the price it was entered at.
  const onPosition = useCallback(
    (position: PositionView) => {
      symbolAsked.current++;
      setSymbolLoading(false);
      setSymbolProblem(null);
      startAgain();
      setLiveSymbol(position.underlying);
      setDrawerKey((k) => k + 1);
      const legs = position.legs.map((l) =>
        l.entry === null
          ? { symbol: l.symbol, leg: l.leg }
          : { symbol: l.symbol, leg: l.leg, entry: l.entry },
      );
      setDraft({ underlying: position.underlying, legs });
      // Its own target and limit come with it; with no target kept, the
      // default stands.
      setHeld({ id: position.id, legs: legsKey(legs) });
      setTargetSet(position.target ?? undefined);
      setLimit(position.limit);
      setPositionsOpen(false);
    },
    [startAgain],
  );
  const onPositionTicket = useCallback((position: PositionView, action: PositionTicket) => {
    setTicketOpen(false);
    setPositionTicket({
      underlying: position.underlying,
      source: {
        kind: "live",
        underlying: position.underlying,
        legs: position.legs.map((l) => ({ symbol: l.symbol, quantity: l.leg.quantity })),
      },
      action,
    });
  }, []);
  const positionUnderlying = positionTicket?.underlying ?? null;
  const reloadPositionChain = useCallback(
    () => (positionUnderlying ? loadChainOf(positionUnderlying) : Promise.resolve()),
    [positionUnderlying, loadChainOf],
  );
  const listings = useMemo(
    () => Object.fromEntries(Object.entries(chains).map(([u, c]) => [u, c.expiries])),
    [chains],
  );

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

  // Another fixture starts again: its first preset, today, no what-if.
  const onFixture = useCallback(
    (id: string) => {
      symbolAsked.current++;
      setSymbolLoading(false);
      setSymbolProblem(null);
      startAgain();
      setLiveSymbol(null);
      setDrawerKey((k) => k + 1);
      // The same fixture again keeps its preset: nothing reloads to pick one.
      if (id !== fixtureId) {
        setFixtureId(id);
        setPreset("");
      }
    },
    [startAgain, fixtureId],
  );

  const onWhatIf = useCallback(() => {
    setGhost((active) =>
      active || !analysisHeld
        ? undefined
        : { grid: analysisHeld.curves.grid, values: analysisHeld.curves.horizon },
    );
  }, [analysisHeld]);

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

  // On a live symbol, its legs once there are any; offline, the fixture's
  // preset.
  const source = useMemo((): AnalysisSource | null => {
    if (liveSymbol !== null) {
      return draft.legs.length === 0 ? null : analysisSource(draft, fixture, preset);
    }
    if (!edited) return analysisSource(EMPTY_DRAFT, fixture, preset);
    // The preset's legs after an edit: those legs on the fixture's chain.
    return fixture && draft.legs.length > 0
      ? {
          kind: "fixture",
          fixture: fixture.id,
          preset,
          legs: draft.legs.map(({ symbol, leg }) => ({ symbol, quantity: leg.quantity })),
        }
      : null;
  }, [liveSymbol, edited, draft, fixture, preset]);
  // With nothing to analyse, nothing analysed earlier is shown: not even
  // for the one render before the answers held are cleared.
  const analysis = source ? analysisHeld : null;
  // The target in force: the one set, or else the strategy's default.
  const startingTarget = useMemo(() => defaultTarget(analysis?.view ?? null), [analysis]);
  const target = targetSet === undefined ? startingTarget : targetSet;
  const exits = useMemo(() => ({ target, limit }), [target, limit]);
  const heldId =
    held && liveSymbol !== null && legsKey(draft.legs) === held.legs ? held.id : null;
  // A held position keeps its own: what is set here is saved with it.
  const keepExits = useCallback(
    (nextTarget: number | null, nextLimit: number | null) => {
      const keep = ipc.trading?.setPositionExits;
      if (heldId === null || !keep) return;
      keep(heldId, nextTarget, nextLimit).catch((e: unknown) => setError(describe(e)));
    },
    [ipc, heldId],
  );
  const onTarget = useCallback(
    (next: number | null) => {
      setTargetSet(next);
      keepExits(next, limit);
    },
    [keepExits, limit],
  );
  const onLimit = useCallback(
    (next: number | null) => {
      setLimit(next);
      keepExits(target, next);
    },
    [keepExits, target],
  );
  const hedge = source ? hedgeHeld : null;

  const request = useCallback(
    (source: AnalysisSource, days: number, model: ModelRequest) => {
      const id = ++latest.current;
      ipc.analyze({ source, evaluateDays: days, model }).then(
        (result) => {
          if (id !== latest.current) return;
          setAnalysis(result);
          setDrawn({ source, model });
          setError(null);
          // An underlying whose model was not picked by hand moves to the
          // default its scoreboard has earned it, where that can be built.
          const { underlying, defaultDistribution, comparison } = result.view;
          const built = comparison.some(
            (m) => m.key === defaultDistribution && m.pop !== null,
          );
          if (
            pickedFor.current !== underlying &&
            model.distribution !== defaultDistribution &&
            built
          ) {
            setModel((m) => ({ ...m, distribution: defaultDistribution }));
          }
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

  // What a ticket calls to price from fresh quotes, and what the screen
  // calls every 30 seconds: the live chain of the strategy on screen,
  // loaded again.
  const liveUnderlying = liveSymbol;
  const reloadChain = useCallback(
    () =>
      liveUnderlying
        ? ipc
            .loadChain({ underlying: liveUnderlying, includeNonstandard: false })
            .then(noteChain)
        : Promise.resolve(),
    [ipc, liveUnderlying, noteChain],
  );
  // Whether or not the drawer is open. A failed reload leaves the chain's
  // age counting, which is how the screen says so.
  useEffect(() => {
    if (!liveUnderlying) return;
    const timer = setInterval(() => {
      reloadChain().catch(() => {});
    }, CHAIN_EVERY_MS);
    return () => clearInterval(timer);
  }, [liveUnderlying, reloadChain]);
  const chain = liveUnderlying ? (chains[liveUnderlying] ?? null) : null;
  // On a live chain: a template's legs as the chain last loaded places
  // them, replacing whatever legs were there. They are analysed as any
  // live legs are, entered at mid.
  const liveTemplates = chain?.templates ?? null;
  const onTemplate = useCallback(
    (id: string) => {
      const picked = liveTemplates?.find((t) => t.id === id);
      if (!picked || picked.reason !== null || liveSymbol === null) return;
      setDraft({ underlying: liveSymbol, legs: picked.legs });
      setLiveTemplate(id);
      setDays(0);
    },
    [liveTemplates, liveSymbol],
  );
  // The contracts a leg on screen can be edited onto, and the legs named
  // so that they can be: the draft's, or offline the preset's as analysed.
  const listing = useMemo(
    () => (liveSymbol !== null ? (chain?.expiries ?? []) : (fixture?.expiries ?? [])),
    [liveSymbol, chain, fixture],
  );
  const presetLegs = useMemo(
    () =>
      liveSymbol === null && !edited && analysis && source && sameSource(analysis.view.source, source)
        ? legsFromView(listing, analysis.view.legs)
        : null,
    [liveSymbol, edited, analysis, source, listing],
  );
  const editableLegs = liveSymbol !== null || edited ? draft.legs : presetLegs;
  const onLegs = useCallback(
    (legs: DraftLeg[]) => {
      setDraft({
        underlying: liveSymbol ?? fixture?.underlying ?? "",
        legs: withoutEntries(legs),
      });
      setLiveTemplate(null);
      if (liveSymbol === null) setEdited(true);
      setDays(0);
    },
    [liveSymbol, fixture],
  );
  // What `onLegs` would have analysed for these legs: a drag's previews
  // ask for exactly what letting go will.
  const sourceOfLegs = useCallback(
    (legs: DraftLeg[]): AnalysisSource | null => {
      if (legs.length === 0) return null;
      if (liveSymbol !== null) {
        return analysisSource(
          { underlying: liveSymbol, legs: withoutEntries(legs) },
          fixture,
          preset,
        );
      }
      return fixture
        ? {
            kind: "fixture",
            fixture: fixture.id,
            preset,
            legs: legs.map(({ symbol, leg }) => ({ symbol, quantity: leg.quantity })),
          }
        : null;
    },
    [liveSymbol, fixture, preset],
  );
  // Asks for the analysis of the dragged leg at the strike it is over,
  // unless a reply is still on its way: then that reply asks, when it
  // comes, for wherever the pointer has got to. A reply for a strike the
  // pointer has left is dropped, and so is one that outlives its drag.
  const previewNow = useRef(() => {});
  const previewStrike = useCallback(() => {
    const drag = dragNow.current;
    if (!drag || dragFlying.current) return;
    if (drag.strike === drag.from || drag.preview?.strike === drag.strike) return;
    const moved = moveToStrike(listing, drag.legs, drag.index, drag.strike);
    const source = moved ? sourceOfLegs(moved.legs) : null;
    if (!source) return;
    const strike = drag.strike;
    const settle = (analysis: DecodedAnalysis | null) => {
      dragFlying.current = false;
      const now = dragNow.current;
      // The same drag, still over the strike this reply is for.
      if (now && now.id === drag.id && now.strike === strike) {
        if (analysis) {
          const next = { ...now, preview: { strike, analysis } };
          dragNow.current = next;
          setStrikeDrag(next);
        }
        return;
      }
      previewNow.current();
    };
    dragFlying.current = true;
    ipc.analyze({ source, evaluateDays: days, model }).then(
      (analysis) => settle(analysis),
      () => settle(null),
    );
  }, [ipc, listing, sourceOfLegs, days, model]);
  previewNow.current = previewStrike;
  const endDrag = useCallback(() => {
    dragNow.current = null;
    setStrikeDrag(null);
  }, []);
  const strikeDragging = useMemo<StrikeDragHandlers | undefined>(() => {
    const legs = editableLegs;
    const before = analysis;
    // Wherever there are chips to edit and a chart to drag them on.
    if (!legs || !before) return undefined;
    return {
      onGrab: (index) => {
        const strike = legs[index]?.leg.strike;
        if (strike === null || strike === undefined) return;
        const drag = { id: ++dragCount.current, index, legs, from: strike, strike, before, preview: null };
        dragNow.current = drag;
        setStrikeDrag(drag);
      },
      onMove: (price) => {
        const drag = dragNow.current;
        const leg = drag?.legs[drag.index];
        if (!drag || !leg) return;
        const strike = nearestStrike(listing, leg.leg, price);
        if (strike === null || strike === drag.strike) return;
        const next = { ...drag, strike };
        dragNow.current = next;
        setStrikeDrag(next);
        previewNow.current();
      },
      onDrop: () => {
        const drag = dragNow.current;
        endDrag();
        if (!drag || drag.strike === drag.from) return;
        const moved = moveToStrike(listing, drag.legs, drag.index, drag.strike);
        if (!moved) return;
        // The curve already drawn for these legs stays until their own
        // analysis comes.
        if (drag.preview?.strike === drag.strike) setAnalysis(drag.preview.analysis);
        onLegs(moved.legs);
      },
      onCancel: endDrag,
    };
  }, [editableLegs, analysis, listing, onLegs, endDrag]);
  // A drag whose chart has gone from under it is given up.
  const canDrag = strikeDragging !== undefined;
  useEffect(() => {
    if (!canDrag) endDrag();
  }, [canDrag, endDrag]);
  // Held, the handle and the chips show the legs as they would be let go;
  // the chart shows the last analysis that came for them, over the grey
  // ghost of the position as it was.
  const draggedLegs = useMemo(() => {
    if (!strikeDrag) return null;
    return moveToStrike(listing, strikeDrag.legs, strikeDrag.index, strikeDrag.strike)?.legs ?? null;
  }, [strikeDrag, listing]);
  const handles = useMemo(
    () =>
      strikeDrag
        ? strikeHandles(strikeDrag.legs, strikeDrag)
        : editableLegs
          ? strikeHandles(editableLegs)
          : undefined,
    [strikeDrag, editableLegs],
  );
  const charted = strikeDrag
    ? strikeDrag.strike === strikeDrag.from
      ? strikeDrag.before
      : (strikeDrag.preview?.analysis ?? strikeDrag.before)
    : analysis;
  const dragGhost = useMemo<Ghost | undefined>(
    () =>
      strikeDrag
        ? { grid: strikeDrag.before.curves.grid, values: strikeDrag.before.curves.horizon }
        : undefined,
    [strikeDrag],
  );
  // The moment the live chain's quotes describe: when it moves, the shell
  // holds a new chain and the analysis is asked for again.
  const chainAsOf = chain?.loadedAsOf ?? null;

  // The quote stream (M8-06). While a live chain is on screen the shell is
  // told its symbol and legs, and streams their quotes: each event's quotes
  // go into the chain on screen at once, and the analysis is run again on
  // them at most once a second, the strip after it as after any analysis.
  // The 30-second reload carries on beside it.
  const quotesIpc = ipc.quotes;
  const [streaming, setStreaming] = useState<boolean | null>(null);
  const [streamed, setStreamed] = useState<QuotesMoved | null>(null);
  // Bumped to run the analysis again on streamed quotes.
  const [quoteTick, setQuoteTick] = useState(0);
  const reanalysis = useRef<{ last: number; timer: ReturnType<typeof setTimeout> | null }>({
    last: Number.NEGATIVE_INFINITY,
    timer: null,
  });
  const onQuoteEvent = useCallback((event: QuoteEvent) => {
    if (event.kind === "status") {
      setStreaming(event.streaming);
      return;
    }
    setStreamed(event);
    setChains((held) => {
      const chain = held[event.underlying];
      if (!chain) return held;
      // A quote stamped ahead of this machine's clock is no newer than now.
      const described = Math.min(Date.now(), Date.parse(event.asOf));
      return {
        ...held,
        [event.underlying]: {
          ...chain,
          asOf: event.asOf,
          quotedAt: Number.isFinite(described)
            ? Math.max(described, chain.quotedAt ?? described)
            : chain.quotedAt,
          expiries: applyQuotes(chain.expiries, event.quotes),
        },
      };
    });
    // Now if a second has passed since the last run; otherwise once, when
    // it has, on whatever has come by then.
    const pace = reanalysis.current;
    const run = () => {
      pace.last = Date.now();
      pace.timer = null;
      setQuoteTick((tick) => tick + 1);
    };
    const wait = pace.last + REANALYSE_EVERY_MS - Date.now();
    if (wait <= 0) run();
    else if (pace.timer === null) pace.timer = setTimeout(run, wait);
  }, []);
  const watchedLegs = useMemo(
    () => JSON.stringify(liveSymbol !== null ? draft.legs.map((l) => l.symbol) : []),
    [liveSymbol, draft],
  );
  const chainHeld = chain !== null;
  const watching = useRef(false);
  const unwatch = useCallback(() => {
    if (!watching.current) return;
    watching.current = false;
    const pace = reanalysis.current;
    if (pace.timer !== null) clearTimeout(pace.timer);
    pace.timer = null;
    quotesIpc?.unwatch().catch(() => {});
    setStreaming(null);
    setStreamed(null);
  }, [quotesIpc]);
  useEffect(() => {
    // An offline fixture opens no stream, and closes the one there was.
    if (!quotesIpc || liveSymbol === null || !chainHeld) {
      unwatch();
      return;
    }
    watching.current = true;
    quotesIpc
      .watch({ underlying: liveSymbol, legs: JSON.parse(watchedLegs) as string[] }, onQuoteEvent)
      // Without the stream the reloads are all there is, as before it.
      .catch(() => setStreaming(false));
  }, [quotesIpc, liveSymbol, chainHeld, watchedLegs, onQuoteEvent, unwatch]);
  useEffect(() => unwatch, [unwatch]);

  useEffect(() => {
    if (source) {
      request(source, days, model);
    } else {
      // Nothing to analyse: no chart, and no answer still on its way.
      latest.current++;
      setAnalysis(null);
      setError(null);
    }
  }, [source, days, model, request, chainAsOf, quoteTick]);

  // Path statistics follow the analysis on screen: asked for once it is
  // drawn, with what it was asked with, and again when the chain behind it
  // or the target moves. The evaluation date does not enter them.
  const statsAsk = useMemo(() => {
    if (!ipc.statistics || !analysis || !source || !drawn) return null;
    if (!sameSource(drawn.source, source)) return null;
    const base = JSON.stringify([drawn.source, drawn.model, target, limit]);
    return { base, key: JSON.stringify([base, analysis.view.assumptions.asOf]) };
  }, [ipc, analysis, source, drawn, target, limit]);
  const statsKey = statsAsk?.key ?? null;
  const statsBase = statsAsk?.base ?? null;
  useEffect(() => {
    const ask = ipc.statistics;
    if (!ask || statsKey === null || statsBase === null) return;
    const [asked, askedModel, askedTarget, askedLimit] = JSON.parse(statsBase) as [
      AnalysisSource,
      ModelRequest,
      number | null,
      number | null,
    ];
    let current = true;
    ask({
      analysis: { source: asked, evaluateDays: 0, model: askedModel },
      target: askedTarget,
      limit: askedLimit,
    }).then(
      (answer) => {
        if (current) setStats({ base: statsBase, key: statsKey, view: answer, error: null });
      },
      (e: unknown) => {
        if (current) setStats({ base: statsBase, key: statsKey, view: null, error: describe(e) });
      },
    );
    return () => {
      current = false;
    };
  }, [ipc, statsKey, statsBase]);
  // An answer for the same strategy, model and target on an earlier chain
  // stays on screen while the newer one is worked out.
  const paths = useMemo((): PathFigures | null => {
    if (!ipc.statistics || !analysis) return null;
    const held = statsAsk && statsHeld && statsHeld.base === statsAsk.base ? statsHeld : null;
    return {
      view: held?.view ?? null,
      pending: !held || held.key !== statsAsk?.key,
      error: held?.error ?? null,
    };
  }, [ipc, analysis, statsAsk, statsHeld]);

  // The hedge strip follows the strategy on screen: asked for on the same
  // grid as its analysis, so each candidate's change lines up with the curve.
  const hedgeRequest = useMemo<HedgeRequest | null>(
    () =>
      analysis && source
        ? {
            source,
            grid: Array.from(analysis.curves.grid),
            cost: HEDGE_COST,
            riskAversion: riskAversionAt(tightness),
            spotVolPerDollar: SPOT_VOL_PER_DOLLAR,
            hardToBorrow: false,
            position: heldId,
          }
        : null,
    [analysis, source, tightness, heldId],
  );
  useEffect(() => {
    const ask = ipc.hedge;
    if (!ask || !hedgeRequest) {
      setHedge(null);
      return;
    }
    let current = true;
    ask(hedgeRequest).then(
      (answer) => {
        if (current) setHedge(answer);
      },
      () => {
        if (current) setHedge(null);
      },
    );
    return () => {
      current = false;
    };
  }, [ipc, hedgeRequest]);

  // The hedge plan follows the analysis on screen: its strategy, its
  // evaluation date and its vol dynamics, with the strip's band. It is
  // asked for again when any of them changes or the chain behind it moves,
  // and an answer to an earlier request is dropped. A plan for the same
  // request on an earlier chain stays on screen until the newer one comes.
  const analysed = analysis !== null;
  const planBase = useMemo(() => {
    if (!ipc.hedgePlan || !analysed || !source) return null;
    const request: HedgePlanRequest = {
      analysis: { source, evaluateDays: days, model },
      cost: HEDGE_COST,
      riskAversion: riskAversionAt(tightness),
      spotVolPerDollar: SPOT_VOL_PER_DOLLAR,
      hardToBorrow: false,
    };
    return JSON.stringify(request);
  }, [ipc, analysed, source, days, model, tightness]);
  const planAsOf = analysis?.view.assumptions.asOf ?? null;
  useEffect(() => {
    const ask = ipc.hedgePlan;
    if (!ask || planBase === null) return;
    let current = true;
    ask(JSON.parse(planBase) as HedgePlanRequest).then(
      (view) => {
        if (current) setPlan({ base: planBase, view });
      },
      () => {
        if (current) setPlan(null);
      },
    );
    return () => {
      current = false;
    };
  }, [ipc, planBase, planAsOf]);
  const plan = planHeld && planHeld.base === planBase ? planHeld.view : null;
  const markers = useMemo(() => planMarkers(plan, planHover), [plan, planHover]);
  // A held position's step opens its trade as a ticket, in the draft
  // state: review is still yours to do. A proposed position's opens nothing.
  const onPlanStep = useMemo(() => {
    if (heldId === null || !trading) return undefined;
    return (step: PlanStepView) => {
      setTicketTrades(step.trades);
      setPositionTicket(null);
      setTicketOpen(true);
    };
  }, [heldId, trading]);

  // A simulated table is of one request: a new strategy or a new band
  // clears it, and whatever is still running is no longer waited for.
  useEffect(() => {
    policyAsked.current += 1;
    setPolicy({ status: "idle" });
  }, [hedgeRequest]);
  const askPolicy = ipc.policy;
  const onSimulate = useMemo(() => {
    if (!askPolicy || !hedgeRequest) return undefined;
    return () => {
      policyAsked.current += 1;
      const mine = policyAsked.current;
      setPolicy({ status: "running" });
      askPolicy(hedgeRequest).then(
        (view) => {
          if (policyAsked.current === mine) setPolicy({ status: "done", view });
        },
        () => {
          if (policyAsked.current === mine) setPolicy({ status: "failed" });
        },
      );
    };
  }, [askPolicy, hedgeRequest]);

  // A new strategy closes the explorer and any selection.
  useEffect(() => {
    setSelectedLabel(null);
    setExplorerOpen(false);
  }, [source]);

  // A selection the refreshed strip no longer offers is none.
  const found =
    selectedLabel === null
      ? -1
      : (hedge?.candidates.findIndex((c) => c.label === selectedLabel) ?? -1);
  const selected = found < 0 ? null : found;

  const onSelectCandidate = useCallback(
    (index: number | null) => {
      const picked = index !== null ? hedge?.candidates[index] : undefined;
      setSelectedLabel(picked?.label ?? null);
      const trades = picked?.trades;
      if (trades && trading) {
        // Pre-filled, in the draft state: review is still yours to do.
        setTicketTrades(trades);
        setPositionTicket(null);
        setTicketOpen(true);
      }
    },
    [hedge, trading],
  );

  if (!fixture) {
    return <main className="app loading">{error ? <p role="alert">{error}</p> : "Loading…"}</main>;
  }
  const view = analysis?.view ?? null;
  // The selected adjustment: the current horizon curve as the ghost, and
  // the curve after it.
  const choice = selected !== null ? hedge?.candidates[selected] : undefined;
  const selection =
    choice && analysis
      ? {
          ghost: { grid: analysis.curves.grid, values: analysis.curves.horizon },
          candidate: {
            grid: analysis.curves.grid,
            values: analysis.curves.horizon.map((v, i) => v + (choice.change[i] ?? 0)),
          },
        }
      : undefined;
  return (
    <main className="app">
      <TopBar
        state={account}
        onEnableLive={onEnableLive}
        orders={
          (trading || ipc.history) && (
            <>
              {ipc.history && (
                <button
                  type="button"
                  className="history-toggle"
                  aria-expanded={historyOpen}
                  onClick={() => setHistoryOpen((o) => !o)}
                >
                  History
                </button>
              )}
              {trading?.positions && (
                <button
                  type="button"
                  className="positions-toggle"
                  aria-expanded={positionsOpen}
                  onClick={() => setPositionsOpen((o) => !o)}
                >
                  Positions
                </button>
              )}
              {trading && (
                <OpenOrders
                  trading={trading}
                  refresh={`${ticketOpen}:${positionTicket !== null}`}
                  onFills={onFills}
                />
              )}
            </>
          )
        }
        settings={
          settingsIpc && (
            <button
              type="button"
              className="settings-toggle"
              aria-expanded={settingsOpen}
              onClick={() => setSettingsOpen((o) => !o)}
            >
              Settings
            </button>
          )
        }
      />
      <SymbolBar
        fixture={fixture}
        live={
          liveSymbol !== null && chain
            ? { underlying: liveSymbol, spot: chain.spot, asOf: chain.asOf }
            : null
        }
        loadedAt={chain?.at ?? null}
        quotedAt={chain?.quotedAt ?? null}
        streaming={liveSymbol !== null ? streaming : null}
        noKeys={account.status === "loaded" && account.account.balances === null}
        problem={symbolProblem}
        loading={symbolLoading}
        onSymbol={onSymbol}
        chainOpen={chainOpen}
        onChain={() => setChainOpen((o) => !o)}
        onFixture={onFixture}
      />
      <StrategyBar
        fixture={fixture}
        preset={preset}
        view={view}
        onPreset={onPreset}
        liveTemplates={liveSymbol !== null ? (liveTemplates ?? []) : null}
        liveTemplate={liveTemplate}
        onTemplate={onTemplate}
        legs={draggedLegs ?? editableLegs}
        listing={listing}
        onLegs={onLegs}
        edited={edited}
        onAddLeg={() => setChainOpen(true)}
        draft={liveSymbol !== null ? draft : EMPTY_DRAFT}
        onClearDraft={clearDraft}
        onReview={
          trading && source?.kind === "live"
            ? () => {
                setTicketTrades(undefined);
                setPositionTicket(null);
                setTicketOpen(true);
              }
            : undefined
        }
        reviewBlocked={trading && source?.kind === "fixture" ? OFFLINE_ORDERS : undefined}
      />
      <HedgeStrip
        view={hedge}
        explorerOpen={explorerOpen}
        onSuggest={() => {
          setExplorerOpen((open) => !open);
          setSelectedLabel(null);
        }}
        selected={selected}
        onSelect={onSelectCandidate}
        tightness={tightness}
        onTightness={setTightness}
        policy={policy}
        onSimulate={onSimulate}
      />
      <div className="workspace">
        <section className="chart-panel" aria-label="Risk profile">
          {error && (
            <p role="alert" className="error">
              {error}
            </p>
          )}
          {(liveSymbol !== null || edited) && !source && !error && (
            <p className="muted no-legs" data-chart="noLegs">
              {NO_LEGS}
            </p>
          )}
          <ChartPanel
            analysis={charted}
            ghost={dragGhost ?? selection?.ghost ?? ghost}
            handles={handles}
            strikeDrag={strikeDragging}
            candidate={selection?.candidate}
            exits={exits}
            onExit={(line, level) => (line === "target" ? onTarget(level) : onLimit(level))}
            plan={markers}
            onPlanHover={setPlanHover}
          />
          <DateControl
            days={days}
            view={view}
            onDays={setDays}
            whatIf={ghost !== undefined}
            onWhatIf={onWhatIf}
          />
          <ModelControls
            model={model}
            view={view}
            onModel={(next) => {
              if (next.distribution !== model.distribution) {
                pickedFor.current =
                  view?.underlying ?? liveSymbol ?? fixture?.underlying ?? null;
              }
              setModel(next);
            }}
          />
        </section>
        <StatsColumn
          view={view}
          paths={paths}
          target={target}
          onTarget={onTarget}
          limit={limit}
          onLimit={onLimit}
        >
          {plan && view && (
            <HedgePlan
              plan={plan}
              spot={view.spot}
              hover={planHover}
              onHover={setPlanHover}
              onChoose={onPlanStep}
            />
          )}
        </StatsColumn>
      </div>
      {chainOpen && <ChainDrawer
          key={drawerKey}
          ipc={ipc}
          initialSymbol={liveSymbol ?? undefined}
          onLeg={onLeg}
          onLoaded={noteChain}
          streamed={streamed}
          onClose={() => setChainOpen(false)}
        />}
      {trading && source && ticketOpen && (
        <Ticket
          key={JSON.stringify([source, ticketTrades])}
          trading={trading}
          source={source}
          trades={ticketTrades}
          reloadChain={reloadChain}
          onClose={() => setTicketOpen(false)}
        />
      )}
      {settingsIpc && settingsOpen && (
        <Settings
          ipc={settingsIpc}
          view={settings}
          problem={settingsProblem}
          onView={onSettings}
          onClose={() => setSettingsOpen(false)}
        />
      )}
      {ipc.history && historyOpen && (
        <History ipc={ipc.history} source={source} onClose={() => setHistoryOpen(false)} />
      )}
      {trading?.positions && positionsOpen && (
        <Positions
          trading={trading}
          loadChain={loadChainOf}
          listing={listings}
          refresh={`${fills}:${positionTicket !== null}`}
          onSelect={onPosition}
          onTicket={onPositionTicket}
          onClose={() => setPositionsOpen(false)}
        />
      )}
      {trading && positionTicket && (
        <Ticket
          key={JSON.stringify(positionTicket)}
          trading={trading}
          source={positionTicket.source}
          position={positionTicket.action}
          reloadChain={reloadPositionChain}
          onClose={() => setPositionTicket(null)}
        />
      )}
    </main>
  );
}
