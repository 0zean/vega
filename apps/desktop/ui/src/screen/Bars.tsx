import type {
  AnalysisView,
  DistributionKey,
  DynamicsRequest,
  FixtureView,
  ModelRequest,
  TemplateView,
} from "../bindings";
import { type FormEvent, useEffect, useState } from "react";
import {
  EDIT_KEY,
  EDIT_LABEL,
  FLAG_TEXT,
  LEG_EDITS,
  type LegEdit,
  type Listed,
  applyEdit,
  canEdit,
  editForKey,
  liquidityFlag,
} from "../chain/edit";
import type { Draft, DraftLeg } from "../chain/rows";
import { legLabel } from "./stats";

/** Past this the chain on screen has missed a refresh and reads "stale". */
export const CHAIN_STALE_MS = 60_000;

/** An age in words: seconds up to two minutes, then whole minutes. */
export function ageText(ms: number): string {
  const seconds = Math.max(0, Math.floor(ms / 1000));
  return seconds < 120 ? `${seconds}s` : `${Math.floor(seconds / 60)} min`;
}

/**
 * The age of the newest quote on screen, counted up each second: how long
 * ago the chain was loaded or, once a streamed quote newer than that load
 * has come, how long ago that quote was made. A load's age is the age of
 * the load, not of its quotes: when the market is closed those are older,
 * and the as-of beside it says how old.
 */
function ChainAge({ loadedAt, quotedAt }: { loadedAt: number; quotedAt: number | null }) {
  const quoted = quotedAt !== null && quotedAt > loadedAt;
  const from = quoted ? quotedAt : loadedAt;
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    setNow(Date.now());
    const timer = setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(timer);
  }, [from]);
  const age = Math.max(0, now - from);
  const stale = age > CHAIN_STALE_MS;
  const what = quoted ? "quoted" : "loaded";
  return (
    <span
      className={stale ? "chain-age stale" : "chain-age muted"}
      data-chain-age={stale ? "stale" : "fresh"}
      title="The age of the newest quote on screen: of the last streamed quote, or of the last load of the chain. It is loaded again every 30 seconds; past 60 with nothing streamed the last reloads have failed."
    >
      {stale ? `stale · ${what} ${ageText(age)} ago` : `${what} ${ageText(age)} ago`}
    </span>
  );
}

/** What the symbol bar reads while quotes are not being streamed. */
export const POLLING = "polling";
/** And while they are. */
export const STREAMING = "streaming";

/** Why no symbol can be typed when the account has no keys. */
export const NO_KEYS =
  "No API keys are saved, so no live chain can be loaded. The offline fixtures still work.";

/** The live chain on screen, as last loaded. */
export interface LiveSymbol {
  underlying: string;
  spot: number;
  /** RFC 3339, UTC: the latest moment any quote describes. */
  asOf: string;
}

/**
 * Underlying, price, where the data comes from, and the drawers. A symbol
 * typed here and entered loads its live chain; the synthetic fixtures are
 * under "Offline".
 */
export function SymbolBar({
  fixture,
  live,
  loadedAt = null,
  quotedAt = null,
  streaming = null,
  noKeys = false,
  problem = null,
  loading = false,
  chainOpen,
  onChain,
  onFixture,
  onSymbol,
}: {
  /** When the live chain shown was last loaded, on this machine's clock. */
  loadedAt?: number | null;
  /** The moment the newest streamed quote on screen describes. */
  quotedAt?: number | null;
  /** Whether quotes are being streamed; null where there is no stream. */
  streaming?: boolean | null;
  fixture: FixtureView;
  /** The live chain on screen; null while a fixture is. */
  live: LiveSymbol | null;
  /** The account has no keys: no live chain can be asked for. */
  noKeys?: boolean;
  /** Why the symbol last entered could not be loaded. */
  problem?: string | null;
  /** A symbol has been entered and its chain has not arrived yet. */
  loading?: boolean;
  chainOpen: boolean;
  onChain: () => void;
  onFixture: (id: string) => void;
  /** Asks for a symbol's live chain; absent where there is no way to. */
  onSymbol?: (symbol: string) => void;
}) {
  const asOf = live?.asOf ?? "";
  const [typed, setTyped] = useState("");
  // Once a symbol is on screen the box is free for the next one.
  const shown = live?.underlying ?? null;
  const [seen, setSeen] = useState(shown);
  if (seen !== shown) {
    setSeen(shown);
    setTyped("");
  }
  const submit = (e: FormEvent) => {
    e.preventDefault();
    const symbol = typed.trim().toUpperCase();
    if (symbol && onSymbol) onSymbol(symbol);
  };
  return (
    <header className="symbol-bar">
      <span className="symbol">{live ? live.underlying : fixture.underlying}</span>
      <form className="symbol-entry" onSubmit={submit}>
        <input
          aria-label="Symbol"
          placeholder="Symbol"
          size={7}
          spellCheck={false}
          autoCapitalize="characters"
          value={typed}
          disabled={noKeys || !onSymbol}
          title={noKeys ? NO_KEYS : "Type a symbol and press Enter to load its live chain"}
          onChange={(e) => setTyped(e.target.value)}
        />
      </form>
      <select
        className="offline"
        aria-label="Offline"
        value={live ? "" : fixture.id}
        onChange={(e) => e.target.value && onFixture(e.target.value)}
      >
        {live && <option value="">Offline…</option>}
        <optgroup label="Offline">
          {fixture.fixtures.map((f) => (
            <option key={f.id} value={f.id}>
              {f.underlying} · synthetic
            </option>
          ))}
        </optgroup>
      </select>
      {noKeys && (
        <span className="muted symbol-note" data-symbol="noKeys">
          {NO_KEYS}
        </span>
      )}
      {loading && <span className="muted">Loading…</span>}
      {problem && (
        <span role="alert" className="symbol-problem">
          {problem}
        </span>
      )}
      <span className="spot">
        {(live ? live.spot : fixture.spot).toFixed(2)}
      </span>
      <span className="muted">
        {live
          ? `as of ${asOf.slice(0, 10)} ${asOf.slice(11, 16)} UTC`
          : `as of ${fixture.asOfDate} 16:00 ET`}
      </span>
      <span className="source">
        {live ? "Live chain" : "Offline · synthetic fixture"}
      </span>
      {live && loadedAt !== null && <ChainAge loadedAt={loadedAt} quotedAt={quotedAt} />}
      {live && streaming !== null && (
        <span
          className={streaming ? "stream-state muted" : "stream-state polling"}
          data-stream={streaming ? "streaming" : "polling"}
          title={
            streaming
              ? "Quotes for the legs and the strikes nearest the money are streamed as they change."
              : "The quote stream is not connected. The chain is still loaded again every 30 seconds, and streaming resumes by itself."
          }
        >
          {streaming ? STREAMING : POLLING}
        </span>
      )}
      <button
        type="button"
        className="drawer-toggle"
        aria-pressed={chainOpen}
        onClick={onChain}
      >
        Chain
      </button>
    </header>
  );
}

/** Legs added from the live chain: while there are any, they are what is analysed. */
function DraftLegs({ draft, onClear }: { draft: Draft; onClear: () => void }) {
  if (draft.legs.length === 0) return null;
  return (
    <div className="draft">
      <span className="muted">{draft.underlying} live</span>
      <ul
        className="legs"
        aria-label="Live legs"
        title="Analysed on the chain last loaded, entered at mid"
      >
        {draft.legs.map(({ symbol, leg }) => (
          <li
            key={symbol}
            className={leg.quantity < 0 ? "chip short" : "chip long"}
          >
            {legLabel(leg)}
          </li>
        ))}
      </ul>
      <button
        type="button"
        className="clear"
        aria-label="Clear live legs"
        onClick={onClear}
      >
        ×
      </button>
    </div>
  );
}

/** The template picker's entry while live legs are analysed. */
const LIVE = "live";
/** And its entry offline once a leg of the preset has been edited. */
const EDITED = "edited";

/** What each edit's button shows. */
const EDIT_GLYPH: Record<LegEdit, string> = {
  strikeUp: "K ▲",
  strikeDown: "K ▼",
  expiryEarlier: "◀ Exp",
  expiryLater: "Exp ▶",
  quantityUp: "+1",
  quantityDown: "−1",
  flip: "Flip",
  remove: "Remove",
};

/**
 * The legs as chips that can be edited in place. A chip is selected by
 * focus or a click; the selected chip takes the keys, and the toolbar
 * beside the chips does the same edits by button. An edit that would name
 * a contract the chain does not list is disabled, and a key for it does
 * nothing.
 */
function EditableLegs({
  legs,
  listing,
  onLegs,
}: {
  legs: DraftLeg[];
  listing: Listed[];
  onLegs: (legs: DraftLeg[]) => void;
}) {
  const [picked, setPicked] = useState<number | null>(null);
  const selected = picked !== null && picked < legs.length ? picked : null;
  const chosen = selected !== null ? legs[selected] : undefined;
  const make = (index: number, edit: LegEdit) => {
    const result = applyEdit(listing, legs, index, edit);
    if (!result) return;
    setPicked(result.index);
    onLegs(result.legs);
  };
  return (
    <>
      <ul className="legs" aria-label="Legs">
        {legs.map(({ leg }, i) => {
          const flag = liquidityFlag(listing, leg);
          return (
            // Keyed by place, so a chip keeps the focus while its contract
            // changes under it.
            <li
              key={i}
              tabIndex={0}
              aria-selected={selected === i}
              className={[
                "chip",
                leg.quantity < 0 ? "short" : "long",
                "editable",
                flag ? "flagged" : "",
                selected === i ? "selected" : "",
              ]
                .filter(Boolean)
                .join(" ")}
              data-flag={flag ?? undefined}
              title={flag ? FLAG_TEXT[flag] : "Select to edit: ↑ ↓ strike, Shift+↑ ↓ expiry, + − quantity, Delete"}
              onFocus={() => setPicked(i)}
              onClick={() => setPicked(i)}
              onKeyDown={(e) => {
                const edit = editForKey(e.key, e.shiftKey);
                if (!edit) return;
                e.preventDefault();
                make(i, edit);
              }}
            >
              {legLabel(leg)}
            </li>
          );
        })}
      </ul>
      {selected !== null && chosen && (
        <div className="leg-editor" role="toolbar" aria-label="Edit leg">
          {LEG_EDITS.map((edit) => (
            <button
              key={edit}
              type="button"
              aria-label={EDIT_LABEL[edit]}
              title={EDIT_KEY[edit] ? `${EDIT_LABEL[edit]} (${EDIT_KEY[edit]})` : EDIT_LABEL[edit]}
              disabled={!canEdit(listing, chosen, edit)}
              onClick={() => make(selected, edit)}
            >
              {EDIT_GLYPH[edit]}
            </button>
          ))}
        </div>
      )}
    </>
  );
}

/** A template's entry: its name, and why it cannot be picked if it cannot. */
function templateOption(id: string, label: string, reason: string | null) {
  return (
    <option key={id} value={id} disabled={reason !== null} title={reason ?? undefined}>
      {reason === null ? label : `${label} (${reason})`}
    </option>
  );
}

/**
 * Template picker, one chip per leg, and any legs added from the chain.
 *
 * Offline it lists the fixture's own strategies, with their stated entries,
 * and the six templates on the fixture's chain. On a live chain it lists the
 * six templates on that chain. A template with no default there is listed,
 * disabled, with the reason.
 */
export function StrategyBar({
  fixture,
  preset,
  view,
  onPreset,
  liveTemplates = null,
  liveTemplate = null,
  onTemplate,
  legs = null,
  listing = [],
  onLegs,
  edited = false,
  onAddLeg,
  draft,
  onClearDraft,
  onReview,
  reviewBlocked,
}: {
  fixture: FixtureView;
  preset: string;
  view: AnalysisView | null;
  onPreset: (id: string) => void;
  /** The templates on the live chain on screen; null while a fixture is. */
  liveTemplates?: TemplateView[] | null;
  /** The live template whose legs are on screen, until they are edited. */
  liveTemplate?: string | null;
  onTemplate?: (id: string) => void;
  /** The legs on screen, named so they can be edited; null where they
   * cannot be (no chain listing to edit them on). */
  legs?: DraftLeg[] | null;
  /** The contracts the chain on screen lists. */
  listing?: Listed[];
  onLegs?: (legs: DraftLeg[]) => void;
  /** Offline: the legs are no longer the preset's. */
  edited?: boolean;
  /** Opens the chain drawer to add a leg from. */
  onAddLeg?: () => void;
  draft: Draft;
  onClearDraft: () => void;
  /** Opens the order ticket; absent where orders cannot be sent. */
  onReview?: () => void;
  /** Why no ticket can be opened, when it is not for want of a broker. */
  reviewBlocked?: string;
}) {
  return (
    <div className="strategy-bar">
      {liveTemplates !== null ? (
        <select
          aria-label="Template"
          value={liveTemplate ?? LIVE}
          onChange={(e) => onTemplate?.(e.target.value)}
        >
          {liveTemplate === null && (
            <option value={LIVE} disabled>
              {draft.legs.length > 0 ? "Live legs" : "Template…"}
            </option>
          )}
          <optgroup label="Templates">
            {liveTemplates.map((t) => templateOption(t.id, t.label, t.reason))}
          </optgroup>
        </select>
      ) : (
        <select
          aria-label="Template"
          value={edited ? EDITED : preset}
          onChange={(e) => onPreset(e.target.value)}
        >
          {edited && (
            <option value={EDITED} disabled>
              Edited legs
            </option>
          )}
          <optgroup label={`${fixture.underlying} fixture`}>
            {fixture.presets
              .filter((p) => !p.template)
              .map((p) => (
                <option key={p.id} value={p.id}>
                  {p.label}
                </option>
              ))}
          </optgroup>
          <optgroup label="Templates">
            {fixture.presets
              .filter((p) => p.template)
              .map((p) => templateOption(p.id, p.label, p.reason))}
          </optgroup>
        </select>
      )}
      {legs !== null && onLegs ? (
        <EditableLegs legs={legs} listing={listing} onLegs={onLegs} />
      ) : (
        <ul className="legs" aria-label="Legs">
          {(view?.legs ?? []).map((leg) => {
            const label = legLabel(leg);
            return (
              <li
                key={label}
                className={leg.quantity < 0 ? "chip short" : "chip long"}
              >
                {label}
              </li>
            );
          })}
        </ul>
      )}
      {onAddLeg && (
        <button type="button" className="add-leg" onClick={onAddLeg}>
          + Leg
        </button>
      )}
      <DraftLegs draft={draft} onClear={onClearDraft} />
      <button
        type="button"
        className="review"
        disabled={!onReview}
        title={
          onReview
            ? "Open the order ticket for this strategy"
            : (reviewBlocked ?? "Orders cannot be sent here")
        }
        onClick={onReview}
      >
        Review order
      </button>
    </div>
  );
}

/** The vol-dynamics control's entries, in order. */
export const DYNAMICS: { kind: DynamicsRequest["kind"]; label: string }[] = [
  { kind: "stickyStrike", label: "Sticky strike" },
  { kind: "stickyMoneyness", label: "Sticky moneyness" },
  { kind: "spotVolBeta", label: "Spot-vol beta" },
  { kind: "termRoll", label: "Term roll" },
  { kind: "manual", label: "Manual" },
];

/** Spot-vol beta at 30 days when first chosen: strongly positive, as for UVXY. */
export const DEFAULT_BETA = 0.9;

/** What the app asks for until the controls change: sticky strike, ±15 points, L0. */
export const DEFAULT_MODEL: ModelRequest = {
  dynamics: { kind: "stickyStrike" },
  bandPoints: 15,
  distribution: "l0",
};

/** The distribution control's entries, in order. */
export const DISTRIBUTIONS: { key: DistributionKey; label: string }[] = [
  { key: "l0", label: "L0 lognormal" },
  { key: "l1", label: "L1 market-implied" },
  { key: "l2", label: "L2 historical" },
  { key: "l3", label: "L3 calibrated" },
  { key: "l4", label: "L4 volatility ETP" },
];

/** The reason L4 carries for an underlying it is not offered for. */
export const NOT_VOLATILITY_ETP = "not_volatility_etp";

/**
 * The models the analysis did not offer here: L4, for an underlying not
 * marked a volatility ETP. Until an analysis says otherwise, L4 is not
 * offered.
 */
export function notOffered(view: AnalysisView | null): Set<DistributionKey> {
  const l4 = view?.comparison.find((m) => m.key === "l4");
  return new Set<DistributionKey>(
    !l4 || l4.reason === NOT_VOLATILITY_ETP ? ["l4"] : [],
  );
}

function dynamicsOf(
  kind: DynamicsRequest["kind"],
  current: DynamicsRequest,
): DynamicsRequest {
  switch (kind) {
    case "spotVolBeta":
      return {
        kind,
        beta: current.kind === "spotVolBeta" ? current.beta : DEFAULT_BETA,
      };
    case "manual":
      return {
        kind,
        offsets: current.kind === "manual" ? current.offsets : [],
      };
    default:
      return { kind };
  }
}

/** Distinct option expiries of the legs shown, ascending. */
function expiriesOf(view: AnalysisView | null): string[] {
  const all = (view?.legs ?? []).flatMap((leg) =>
    leg.expiry ? [leg.expiry] : [],
  );
  return [...new Set(all)].sort();
}

function numberOr(text: string, fallback: number): number {
  const value = Number(text);
  return text.trim() !== "" && Number.isFinite(value) ? value : fallback;
}

/** How surviving legs' vols move, and the IV band drawn around them. */
export function ModelControls({
  model,
  view,
  onModel,
}: {
  model: ModelRequest;
  view: AnalysisView | null;
  onModel: (model: ModelRequest) => void;
}) {
  const d = model.dynamics;
  const offset = (expiry: string) =>
    d.kind === "manual"
      ? (d.offsets.find((o) => o.expiry === expiry)?.points ?? 0)
      : 0;
  const setOffset = (expiry: string, points: number) => {
    if (d.kind !== "manual") return;
    const offsets = [
      ...d.offsets.filter((o) => o.expiry !== expiry),
      { expiry, points },
    ];
    offsets.sort((a, b) => a.expiry.localeCompare(b.expiry));
    onModel({ ...model, dynamics: { kind: "manual", offsets } });
  };
  // A model the analysis could not build is offered but disabled. L4 is
  // not offered at all unless the underlying is a volatility ETP.
  const unavailable = new Set(
    (view?.comparison ?? []).filter((m) => m.pop === null).map((m) => m.key),
  );
  const hidden = notOffered(view);
  const offered = DISTRIBUTIONS.filter(
    (m) => !hidden.has(m.key) || m.key === model.distribution,
  );
  return (
    <div className="model-controls">
      <label>
        Distribution
        <select
          aria-label="Distribution"
          value={model.distribution}
          onChange={(e) =>
            onModel({
              ...model,
              distribution: e.target.value as DistributionKey,
            })
          }
        >
          {offered.map((m) => (
            <option key={m.key} value={m.key} disabled={unavailable.has(m.key)}>
              {m.label}
            </option>
          ))}
        </select>
      </label>
      <label>
        Vol dynamics
        <select
          aria-label="Vol dynamics"
          value={d.kind}
          onChange={(e) =>
            onModel({
              ...model,
              dynamics: dynamicsOf(
                e.target.value as DynamicsRequest["kind"],
                d,
              ),
            })
          }
        >
          {DYNAMICS.map((m) => (
            <option key={m.kind} value={m.kind}>
              {m.label}
            </option>
          ))}
        </select>
      </label>
      {d.kind === "spotVolBeta" && (
        <label>
          β at 30 days
          <input
            type="number"
            step={0.05}
            aria-label="Spot-vol beta"
            value={d.beta}
            onChange={(e) =>
              onModel({
                ...model,
                dynamics: {
                  kind: "spotVolBeta",
                  beta: numberOr(e.target.value, d.beta),
                },
              })
            }
          />
        </label>
      )}
      {d.kind === "manual" &&
        expiriesOf(view).map((expiry) => (
          <label key={expiry}>
            {expiry} ± pts
            <input
              type="number"
              step={1}
              aria-label={`Vol offset ${expiry}`}
              value={offset(expiry)}
              onChange={(e) =>
                setOffset(expiry, numberOr(e.target.value, offset(expiry)))
              }
            />
          </label>
        ))}
      <label>
        IV band ±
        <input
          type="number"
          min={0}
          step={1}
          aria-label="IV band"
          value={model.bandPoints}
          onChange={(e) =>
            onModel({
              ...model,
              bandPoints: Math.max(
                0,
                numberOr(e.target.value, model.bandPoints),
              ),
            })
          }
        />
        pts
      </label>
    </div>
  );
}

/** The evaluation date, from today to the horizon, and the what-if toggle. */
export function DateControl({
  days,
  view,
  onDays,
  whatIf,
  onWhatIf,
}: {
  days: number;
  view: AnalysisView | null;
  onDays: (days: number) => void;
  /** Whether a what-if is active: the chart keeps a ghost of the position it started from. */
  whatIf: boolean;
  onWhatIf: () => void;
}) {
  const max = view?.daysToHorizon ?? 0;
  const shown = view?.evaluateDays ?? 0;
  return (
    <div className="date-control">
      <label htmlFor="evaluate-at">Evaluate at</label>
      <input
        id="evaluate-at"
        type="range"
        min={0}
        max={max}
        step={1}
        value={Math.min(days, max)}
        disabled={!view}
        onChange={(e) => onDays(Number(e.target.value))}
      />
      <output htmlFor="evaluate-at" aria-label="Evaluation date">
        {view
          ? `${view.evaluatedOn} · ${shown === 0 ? "today" : `T+${shown}`}`
          : "—"}
      </output>
      <button
        type="button"
        className="what-if"
        aria-pressed={whatIf}
        disabled={!view}
        title="Keep the current horizon curve as a grey ghost, then change the model, date or legs to compare"
        onClick={onWhatIf}
      >
        {whatIf ? "End what-if" : "What-if"}
      </button>
      <span className="legend">
        <span>
          <span className="swatch horizon" /> At expiry {view?.horizon ?? ""}
        </span>
        <span>
          <span className="swatch evaluated" /> On evaluation date
        </span>
        {view?.bandPoints != null && (
          <span>
            <span className="swatch band" /> IV ±{view.bandPoints} pts
          </span>
        )}
        {whatIf && (
          <span>
            <span className="swatch ghost" /> Before the what-if
          </span>
        )}
      </span>
    </div>
  );
}
