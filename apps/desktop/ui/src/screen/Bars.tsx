import type { AnalysisView, FixtureView } from "../bindings";
import type { Draft } from "../chain/rows";
import { legLabel } from "./stats";

/** Underlying, price, where the data comes from, and the drawers. */
export function SymbolBar({
  fixture,
  chainOpen,
  onChain,
}: {
  fixture: FixtureView;
  chainOpen: boolean;
  onChain: () => void;
}) {
  return (
    <header className="symbol-bar">
      <span className="symbol">{fixture.underlying}</span>
      <span className="spot">{fixture.spot.toFixed(2)}</span>
      <span className="muted">as of {fixture.asOfDate} 16:00 ET</span>
      <span className="source">Offline · synthetic fixture</span>
      <button type="button" className="drawer-toggle" aria-pressed={chainOpen} onClick={onChain}>
        Chain
      </button>
    </header>
  );
}

/** Legs added from the live chain. They are not analysed until M1-12. */
function DraftLegs({ draft, onClear }: { draft: Draft; onClear: () => void }) {
  if (draft.legs.length === 0) return null;
  return (
    <div className="draft">
      <span className="muted">{draft.underlying} live</span>
      <ul className="legs" aria-label="Live legs" title="Live legs are not analysed yet (M1-12)">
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
      <select aria-label="Template" value={preset} onChange={(e) => onPreset(e.target.value)}>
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
