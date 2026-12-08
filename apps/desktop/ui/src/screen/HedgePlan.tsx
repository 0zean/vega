import type { HedgePlanView, PlanStepView } from "../bindings";
import type { PlanMarker } from "../chart/model";
import { formatMoney, formatPrice } from "../format";

/** A side of the plan: below spot or above it. */
export type PlanSide = "below" | "above";

/** What a side with no steps reads. */
export const NO_HEDGE = "No hedge needed in this range";

const HEADINGS: Record<PlanSide, string> = { below: "If it falls", above: "If it rises" };
const SIDES: PlanSide[] = ["below", "above"];

/** A step's name on screen: its side and its place on it, nearest first. */
export function planKey(side: PlanSide, index: number): string {
  return `${side}:${index}`;
}

/** The trade in a few words: "sell 6 shares", "close all". */
export function tradeText(step: PlanStepView): string {
  const [first] = step.trades;
  if (step.kind === "shares" && first) {
    return `${first.quantity > 0 ? "buy" : "sell"} ${Math.abs(first.quantity)} shares`;
  }
  return step.label.charAt(0).toLowerCase() + step.label.slice(1);
}

/** "Falls to 21.10 (−9.9%) · sell 6 shares · costs $0.25 · P&L −$84". */
export function planRowText(side: PlanSide, step: PlanStepView): string {
  const percent = `${step.change < 0 ? "−" : "+"}${(Math.abs(step.change) * 100).toFixed(1)}%`;
  return [
    `${side === "below" ? "Falls" : "Rises"} to ${formatPrice(step.price)} (${percent})`,
    tradeText(step),
    `costs ${formatMoney(step.cost, { sign: false })}`,
    `P&L ${formatMoney(step.pnl, { cents: false })}`,
  ].join(" · ");
}

/** The plan's steps as chart markers, the one pointed at highlighted. */
export function planMarkers(plan: HedgePlanView | null, hover: string | null): PlanMarker[] {
  if (!plan) return [];
  return SIDES.flatMap((side) =>
    plan[side].steps.map((step, index) => ({
      key: planKey(side, index),
      price: step.price,
      label: tradeText(step),
      highlighted: hover === planKey(side, index),
    })),
  );
}

/**
 * Whether the underlying is already at or past a side's first step: the
 * price the plan waits for has come, and the trade is to do now.
 */
export function isNow(plan: HedgePlanView, side: PlanSide, index: number, spot: number): boolean {
  const first = plan[side].steps[0];
  if (index !== 0 || !first) return false;
  return side === "below" ? spot <= first.price : spot >= first.price;
}

/**
 * The hedge plan under the statistics: what to do, and at what price, if
 * the underlying falls and if it rises, nearest spot first. Pointing at a
 * row highlights its marker on the chart. With `onChoose`, the position is
 * one that is held and a row opens its trade as a ticket.
 */
export function HedgePlan({
  plan,
  spot,
  hover,
  onHover,
  onChoose,
}: {
  plan: HedgePlanView;
  /** The underlying's price on screen now. */
  spot: number;
  /** The step pointed at, here or on the chart. */
  hover: string | null;
  onHover: (key: string | null) => void;
  onChoose?: (step: PlanStepView) => void;
}) {
  return (
    <section className="hedge-plan" aria-label="Hedge plan">
      <h2>Hedge plan</h2>
      {SIDES.map((side) => (
        <div key={side} data-plan-side={side} data-ended={plan[side].ended}>
          <h3>{HEADINGS[side]}</h3>
          {plan[side].steps.length === 0 ? (
            <p className="muted">{NO_HEDGE}</p>
          ) : (
            <ol>
              {plan[side].steps.map((step, index) => {
                const key = planKey(side, index);
                const text = planRowText(side, step);
                const now = onChoose !== undefined && isNow(plan, side, index, spot);
                return (
                  <li
                    key={key}
                    data-plan={key}
                    data-highlighted={hover === key ? "true" : undefined}
                    data-now={now ? "true" : undefined}
                    onMouseEnter={() => onHover(key)}
                    onMouseLeave={() => onHover(null)}
                  >
                    {onChoose ? (
                      <button type="button" onClick={() => onChoose(step)}>
                        {text}
                      </button>
                    ) : (
                      <span>{text}</span>
                    )}
                    {now && <strong className="now">now</strong>}
                  </li>
                );
              })}
            </ol>
          )}
        </div>
      ))}
    </section>
  );
}
