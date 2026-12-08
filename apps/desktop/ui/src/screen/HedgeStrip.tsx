import { useState } from "react";

import type { CandidateView, HedgeView, PolicyView, ScenarioView } from "../bindings";
import { formatMoney, formatSigned } from "../format";

/** What each prompt says on the strip. */
export const PROMPT_TEXT: Record<string, string> = {
  hedgeDelta: "Delta is outside the band",
  targetReached: "Profit target reached",
  stopReached: "Loss limit reached",
  expiryRisk: "Short leg near the money into expiry",
  assignmentShortStock: "Assignment would leave you short hard-to-borrow stock",
  volOutsideBand: "Surviving-leg IV left its entry band",
  // The afternoon a leg expires (M10-04), each from its time in New York.
  expiryExerciseClosed: "3:00 pm ET: do-not-exercise instructions are closed for today's expiry",
  expiryOpeningStopped: "3:15 pm ET: no new opening orders in today's expiry",
  expiryLiquidation: "3:30 pm ET: the broker may now close expiring positions it judges at risk",
};

/** Stops on the tight-to-loose control: 0 is tightest. */
export const TIGHTNESS_STOPS = 5;
/** The stop the control starts on: γ = 1e-3, the band as it was before
 * there was a control. */
export const DEFAULT_TIGHTNESS = 2;

/**
 * Risk aversion γ at a stop of the control: 1e-2 at the tight end, 1e-4 at
 * the loose end, evenly spaced in its logarithm between.
 */
export function riskAversionAt(stop: number): number {
  return 10 ** (-2 - (2 * stop) / (TIGHTNESS_STOPS - 1));
}

/** Where the band simulation stands. */
export type PolicyState =
  | { status: "idle" }
  | { status: "running" }
  | { status: "failed" }
  | { status: "done"; view: PolicyView };

const IDLE: PolicyState = { status: "idle" };

function price(value: number | null): string {
  return value === null ? "—" : value.toFixed(2);
}

/**
 * The hedge strip: net delta against the no-trade band, the spot prices
 * that leave it, any prompts, and Suggest, which opens the explorer.
 */
export function HedgeStrip({
  view,
  explorerOpen,
  onSuggest,
  selected,
  onSelect,
  tightness = DEFAULT_TIGHTNESS,
  onTightness,
  policy = IDLE,
  onSimulate,
}: {
  view: HedgeView | null;
  explorerOpen: boolean;
  onSuggest: () => void;
  /** The candidate whose curve is drawn and ticket is open, by index. */
  selected: number | null;
  onSelect: (index: number | null) => void;
  /** The control's stop, 0 (tight) to `TIGHTNESS_STOPS − 1` (loose). */
  tightness?: number;
  /** Moves the control; absent where the band is not the user's to set. */
  onTightness?: (stop: number) => void;
  policy?: PolicyState;
  /** Runs the band simulation; absent where it is not offered. */
  onSimulate?: () => void;
}) {
  const [scenariosOpen, setScenariosOpen] = useState(false);
  if (!view) return null;
  const fitted = view.spotVol;
  return (
    <section className="hedge-strip" aria-label="Hedge">
      <div className="hedge-figures">
        <span data-hedge="delta" title="Delta as the analysis prices it, in shares">
          Δ {formatSigned(view.delta)}
        </span>
        <span data-hedge="adjustedDelta" title="Delta adjusted for IV moving with spot, in shares">
          Adjusted {formatSigned(view.adjustedDelta)}
        </span>
        <span data-hedge="band" title="The no-trade band: hedge only when adjusted delta leaves it">
          Band ±{view.halfWidth.toFixed(2)}
        </span>
        {onTightness && (
          <label
            className="tightness"
            title="How far delta may drift before a hedge: tight trades often and costs more, loose trades rarely and carries more risk"
          >
            Tight
            <input
              type="range"
              aria-label="Band tightness"
              min={0}
              max={TIGHTNESS_STOPS - 1}
              step={1}
              value={tightness}
              onChange={(event) => onTightness(Number(event.target.value))}
            />
            Loose
          </label>
        )}
        <span
          data-hedge="triggers"
          title="Spot prices below and above today's at which adjusted delta reaches the band's edge"
        >
          Triggers {price(view.triggerBelow)} · {price(view.triggerAbove)}
        </span>
        {fitted ? (
          <span
            data-hedge="spotVol"
            title="How 30-day IV has moved with spot, fitted on the days this app archived a chain and shrunk towards zero while those are few. The adjusted delta uses it."
          >
            IV response β {formatSigned(fitted.beta)} · {fitted.days} days · shrunk to{" "}
            {Math.round(fitted.shrinkage * 100)}%
          </span>
        ) : (
          <span
            data-hedge="spotVol"
            className="muted"
            title="There is no archived IV history to fit how IV moves with spot, so the adjusted delta assumes it does not."
          >
            No IV response fitted
          </span>
        )}
        {view.hardToBorrow && (
          <span
            data-hedge="hardToBorrow"
            title="The broker lists the stock as hard to borrow or not shortable, so no suggestion sells shares short."
          >
            Hard to borrow
          </span>
        )}
        {view.prompts.map((p) => (
          <span key={p} className="prompt" data-prompt={p}>
            {PROMPT_TEXT[p] ?? p}
          </span>
        ))}
        <button
          type="button"
          aria-pressed={scenariosOpen}
          onClick={() => setScenariosOpen((open) => !open)}
        >
          {scenariosOpen ? "Hide scenarios" : "Scenarios"}
        </button>
        {onSimulate && (
          <button type="button" disabled={policy.status === "running"} onClick={onSimulate}>
            {policy.status === "running" ? "Simulating…" : "Simulate bands"}
          </button>
        )}
        <button type="button" aria-pressed={explorerOpen} onClick={onSuggest}>
          {explorerOpen ? "Hide suggestions" : "Suggest"}
        </button>
      </div>
      {scenariosOpen && <Scenarios grid={view.scenarios} />}
      {policy.status === "failed" && (
        <p className="explorer-note" data-hedge="policyFailed">
          The bands could not be simulated for this position.
        </p>
      )}
      {policy.status === "done" && <PolicyTable policy={policy.view} />}
      {explorerOpen && view.candidates.length === 0 && (
        <p className="explorer-note" data-hedge="explorerNote">
          {view.explorerNote ?? "There is nothing to suggest for this position."}
        </p>
      )}
      {explorerOpen && view.candidates.length > 0 && (
        <Explorer
          candidates={view.candidates}
          cvarBefore={view.cvarBefore}
          selected={selected}
          onSelect={onSelect}
        />
      )}
    </section>
  );
}

function percent(share: number): string {
  const points = Math.round(share * 100);
  return `${points > 0 ? "+" : ""}${points}%`;
}

/** Today's value under each spot move and IV shock, as a change from now. */
function Scenarios({ grid }: { grid: ScenarioView }) {
  return (
    <table className="explorer scenarios" aria-label="Scenarios">
      <caption>
        Change in the position's value today, by move in spot and shock to 30-day IV (in points).
        Worth {formatMoney(grid.current)} now.
      </caption>
      <thead>
        <tr>
          <th scope="col">IV</th>
          {grid.spotMoves.map((move, j) => (
            <th scope="col" key={move} title={`Spot ${(grid.spots[j] ?? 0).toFixed(2)}`}>
              {percent(move)}
            </th>
          ))}
        </tr>
      </thead>
      <tbody>
        {grid.ivShocks.map((shock, i) => (
          <tr key={shock}>
            <th scope="row">{formatSigned(shock * 100)}</th>
            {(grid.values[i] ?? []).map((value, j) => (
              <td key={grid.spotMoves[j]} data-scenario={`${i}:${j}`}>
                {formatMoney(value - grid.current)}
              </td>
            ))}
          </tr>
        ))}
      </tbody>
    </table>
  );
}

/** The band replayed to the first expiry at five widths. */
function PolicyTable({ policy }: { policy: PolicyView }) {
  return (
    <table className="explorer policy" aria-label="Band simulation">
      <caption>
        The band replayed to the first expiry on {policy.paths.toLocaleString("en-US")} simulated
        paths, hedging at most {policy.steps} times. A wider band costs less and leaves more
        variance. Yours is ±{policy.halfWidth.toFixed(2)}.
      </caption>
      <thead>
        <tr>
          <th scope="col">Band</th>
          <th scope="col">Mean cost</th>
          <th scope="col">Hedged variance</th>
          <th scope="col">Of unhedged</th>
          <th scope="col">Trades</th>
        </tr>
      </thead>
      <tbody>
        {policy.rows.map((row) => (
          <tr
            key={row.halfWidth ?? "never"}
            data-policy={row.halfWidth === null ? "never" : row.halfWidth.toFixed(2)}
            aria-current={row.halfWidth === policy.halfWidth ? "true" : undefined}
          >
            <th scope="row">
              {row.halfWidth === null
                ? "Never hedge"
                : row.halfWidth === 0
                  ? "Every step"
                  : `±${row.halfWidth.toFixed(2)}`}
            </th>
            <td>{formatMoney(row.meanCost)}</td>
            <td>{Math.round(row.hedgedVariance).toLocaleString("en-US")}</td>
            <td>
              {policy.unhedgedVariance > 0
                ? `${Math.round((row.hedgedVariance / policy.unhedgedVariance) * 100)}%`
                : "—"}
            </td>
            <td>{row.trades.toFixed(1)}</td>
          </tr>
        ))}
      </tbody>
    </table>
  );
}

/** The candidates, best first: risk removed per dollar of friction. */
function Explorer({
  candidates,
  cvarBefore,
  selected,
  onSelect,
}: {
  candidates: CandidateView[];
  cvarBefore: number;
  selected: number | null;
  onSelect: (index: number | null) => void;
}) {
  return (
    <table className="explorer" aria-label="Adjustments">
      <caption>
        Ranked by tail risk removed per dollar of friction. CVaR now{" "}
        {formatMoney(cvarBefore)}.
      </caption>
      <thead>
        <tr>
          <th scope="col">Adjustment</th>
          <th scope="col" title="Paid at a realistic fill; negative is received">
            Cash
          </th>
          <th scope="col" title="CVaR at the first expiry after the adjustment">
            CVaR after
          </th>
          <th scope="col" title="CVaR removed per dollar the fill costs over mid">
            Per $
          </th>
        </tr>
      </thead>
      <tbody>
        {candidates.map((c, i) => (
          <tr
            key={c.label}
            data-candidate={c.kind}
            aria-selected={selected === i}
            className={selected === i ? "selected" : undefined}
            onClick={() => onSelect(selected === i ? null : i)}
          >
            <th scope="row">
              <button type="button">{c.label}</button>
            </th>
            <td>{formatMoney(Number(c.cash))}</td>
            <td>{formatMoney(c.cvar)}</td>
            <td>{c.perDollar === null ? "—" : formatSigned(c.perDollar)}</td>
          </tr>
        ))}
      </tbody>
    </table>
  );
}
