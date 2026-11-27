import type { AnalysisView, FixtureView } from "../bindings";
import { legLabel } from "./stats";

/** Underlying, price and where the data comes from. */
export function SymbolBar({ fixture }: { fixture: FixtureView }) {
  return (
    <header className="symbol-bar">
      <span className="symbol">{fixture.underlying}</span>
      <span className="spot">{fixture.spot.toFixed(2)}</span>
      <span className="muted">as of {fixture.asOfDate} 16:00 ET</span>
      <span className="source">Offline · synthetic fixture</span>
    </header>
  );
}

/** Template picker and one chip per leg. */
export function StrategyBar({
  fixture,
  preset,
  view,
  onPreset,
}: {
  fixture: FixtureView;
  preset: string;
  view: AnalysisView | null;
  onPreset: (id: string) => void;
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
      <button type="button" disabled title="Order entry arrives with trading (M4)">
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
