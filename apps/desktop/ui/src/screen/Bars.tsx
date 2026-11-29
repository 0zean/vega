import type { AnalysisView, FixtureView } from "../bindings";
import type { Draft } from "../chain/rows";
import { legLabel } from "./stats";

/** Underlying, price, where the data comes from, and the drawers. */
export function SymbolBar({
  fixture,
  live,
  chainOpen,
  onChain,
}: {
  fixture: FixtureView;
  /** The analysis shown, when it is of live legs. */
  live: AnalysisView | null;
  chainOpen: boolean;
  onChain: () => void;
}) {
  const asOf = live?.assumptions.asOf ?? "";
  return (
    <header className="symbol-bar">
      <span className="symbol">{live ? live.underlying : fixture.underlying}</span>
      <span className="spot">{(live ? live.spot : fixture.spot).toFixed(2)}</span>
      <span className="muted">
        {live ? `as of ${asOf.slice(0, 10)} ${asOf.slice(11, 16)} UTC` : `as of ${fixture.asOfDate} 16:00 ET`}
      </span>
      <span className="source">{live ? "Live chain" : "Offline · synthetic fixture"}</span>
      <button type="button" className="drawer-toggle" aria-pressed={chainOpen} onClick={onChain}>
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
      <ul className="legs" aria-label="Live legs" title="Analysed on the chain last loaded, entered at mid">
        {draft.legs.map(({ symbol, leg }) => (
          <li key={symbol} className={leg.quantity < 0 ? "chip short" : "chip long"}>
            {legLabel(leg)}
          </li>
        ))}
      </ul>
      <button type="button" className="clear" aria-label="Clear live legs" onClick={onClear}>
        ×
      </button>
    </div>
  );
}

/** The template picker's entry while live legs are analysed. */
const LIVE = "live";

/** Template picker, one chip per leg, and any legs added from the chain. */
export function StrategyBar({
  fixture,
  preset,
  view,
  onPreset,
  draft,
  onClearDraft,
}: {
  fixture: FixtureView;
  preset: string;
  view: AnalysisView | null;
  onPreset: (id: string) => void;
  draft: Draft;
  onClearDraft: () => void;
}) {
  return (
    <div className="strategy-bar">
      <select
        aria-label="Template"
        value={draft.legs.length > 0 ? LIVE : preset}
        onChange={(e) => onPreset(e.target.value)}
      >
        {draft.legs.length > 0 && (
          <option value={LIVE} disabled>
            Live legs
          </option>
        )}
        {fixture.presets.map((p) => (
          <option key={p.id} value={p.id}>
            {p.label}
          </option>
        ))}
      </select>
      <ul className="legs" aria-label="Legs">
        {(view?.legs ?? []).map((leg) => {
          const label = legLabel(leg);
          return (
            <li key={label} className={leg.quantity < 0 ? "chip short" : "chip long"}>
              {label}
            </li>
          );
        })}
      </ul>
      <DraftLegs draft={draft} onClear={onClearDraft} />
      <button type="button" className="review" disabled title="Order entry arrives with trading (M4)">
        Review order
      </button>
    </div>
  );
}

/** The evaluation date, from today to the horizon. */
export function DateControl({
  days,
  view,
  onDays,
}: {
  days: number;
  view: AnalysisView | null;
  onDays: (days: number) => void;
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
        {view ? `${view.evaluatedOn} · ${shown === 0 ? "today" : `T+${shown}`}` : "—"}
      </output>
      <span className="legend">
        <span className="swatch horizon" /> At expiry {view?.horizon ?? ""}
        <span className="swatch evaluated" /> On evaluation date
      </span>
    </div>
  );
}
