import type { CandidateView, HedgeView } from "../bindings";
import { formatMoney, formatSigned } from "../format";

/** What each prompt says on the strip. */
export const PROMPT_TEXT: Record<string, string> = {
  hedgeDelta: "Delta is outside the band",
  targetReached: "Profit target reached",
  expiryRisk: "Short leg near the money into expiry",
  assignmentShortStock: "Assignment would leave you short hard-to-borrow stock",
  volOutsideBand: "Surviving-leg IV left its entry band",
  // The afternoon a leg expires (M10-04), each from its time in New York.
  expiryExerciseClosed: "3:00 pm ET: do-not-exercise instructions are closed for today's expiry",
  expiryOpeningStopped: "3:15 pm ET: no new opening orders in today's expiry",
  expiryLiquidation: "3:30 pm ET: the broker may now close expiring positions it judges at risk",
};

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
}: {
  view: HedgeView | null;
  explorerOpen: boolean;
  onSuggest: () => void;
  /** The candidate whose curve is drawn and ticket is open, by index. */
  selected: number | null;
  onSelect: (index: number | null) => void;
}) {
  if (!view) return null;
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
        <span
          data-hedge="triggers"
          title="Spot prices below and above today's at which adjusted delta reaches the band's edge"
        >
          Triggers {price(view.triggerBelow)} · {price(view.triggerAbove)}
        </span>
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
        <button type="button" aria-pressed={explorerOpen} onClick={onSuggest}>
          {explorerOpen ? "Hide suggestions" : "Suggest"}
        </button>
      </div>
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
