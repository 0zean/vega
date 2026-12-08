// The stats column's rows: labels and formatted values for an analysis.
// Formatting only; every number arrives computed.

import type {
  AnalysisView,
  ExtremeView,
  GreeksView,
  LegView,
  ScoreRowView,
  StatisticsView,
  StatKey,
} from "../bindings";
import {
  formatMoney,
  formatPercent,
  formatPrice,
  formatSigned,
} from "../format";

export interface StatRow {
  key: StatKey;
  label: string;
  value: string;
  /** A second line beneath the value, such as a range across IV scenarios. */
  detail?: string;
  /** Why there is no figure, as the shell's reason code. */
  reason?: string;
}

/**
 * The path statistics on screen: the last answer for the strategy and
 * model shown, whether a newer one is on its way, and why the last request
 * failed.
 */
export interface PathFigures {
  view: StatisticsView | null;
  pending: boolean;
  error: string | null;
}

/** What a figure reads while its first answer is on the way. */
export const WAITING = "…";

/** `20,000`. */
function count(n: number): string {
  return Math.round(n).toLocaleString("en-US");
}

/** `95P 37.6% · 105C 38.6%`. */
function touchText(view: StatisticsView): string | null {
  if (view.weighted.kind !== "value" || view.weighted.touches.length === 0) return null;
  return view.weighted.touches
    .map(
      (t) =>
        `${formatStrike(t.strike)}${t.right === "call" ? "C" : "P"} ${formatPercent(t.probability.value)}`,
    )
    .join(" · ");
}

/**
 * The simulated figures: P50, P(target), expected value, CVaR and touch.
 * Until the first answer each reads [`WAITING`]; where the chosen
 * distribution leaves too thin a sample, the weighted ones give the reason
 * in place of a figure.
 */
export function pathRows(
  paths: PathFigures,
  target: number | null,
  limit: number | null = null,
): StatRow[] {
  const view = paths.view;
  // Managed P50 has a row only while there is both a target and a limit.
  const both = target !== null && limit !== null;
  if (!view) {
    const blank = paths.error ? "Unavailable" : WAITING;
    const detail = paths.error ?? undefined;
    return [
      { key: "p50", label: "P50", value: blank, detail },
      { key: "target", label: "P(target)", value: target === null ? "—" : blank },
      ...(both ? [{ key: "managed", label: "Managed P50", value: blank } as StatRow] : []),
      { key: "expectedValue", label: "Expected value", value: blank },
      { key: "cvar", label: "CVaR 95%", value: blank },
    ];
  }
  const p50: StatRow =
    view.p50.kind === "value"
      ? {
          key: "p50",
          label: "P50",
          value: formatPercent(view.p50.probability.value),
          detail:
            view.p50.medianDays === null
              ? undefined
              : `median ${view.p50.medianDays} ${view.p50.medianDays === 1 ? "day" : "days"} to half max profit`,
        }
      : {
          key: "p50",
          label: "P50",
          value: view.p50.reason === "unbounded_profit" ? "Set a target" : "Unavailable",
          detail:
            view.p50.reason === "unbounded_profit"
              ? "Max profit is unlimited, so there is no half of it"
              : view.p50.reason,
          reason: view.p50.reason,
        };
  const weighted = view.weighted;
  if (weighted.kind === "unavailable") {
    const thin =
      weighted.reason === "low_effective_sample"
        ? {
            value: "Sample too thin",
            detail: `${weighted.reason}: ${view.distribution.toUpperCase()} leaves ${count(view.effectiveSample)} of ${count(view.paths)} paths`,
          }
        : { value: "Unavailable", detail: weighted.reason };
    return [
      p50,
      { key: "target", label: "P(target)", ...thin, detail: undefined, reason: weighted.reason },
      ...(both
        ? [{ key: "managed", label: "Managed P50", ...thin, detail: undefined, reason: weighted.reason } as StatRow]
        : []),
      { key: "expectedValue", label: "Expected value", ...thin, reason: weighted.reason },
      { key: "cvar", label: "CVaR 95%", ...thin, detail: undefined, reason: weighted.reason },
    ];
  }
  // The answer on screen may be for an earlier target while a new one is
  // on its way: show a chance only beside the target it is for.
  const answered = weighted.target !== null && weighted.target.dollars === target;
  const managed =
    weighted.managed && weighted.managed.target === target && weighted.managed.limit === limit
      ? weighted.managed
      : null;
  const managedRow: StatRow[] = both
    ? [
        {
          key: "managed",
          label: "Managed P50",
          value: managed ? formatPercent(managed.probability.value) : WAITING,
          detail: managed
            ? [
                `reaching ${formatMoney(managed.target)} before ${formatMoney(managed.limit)} or the horizon`,
                managed.medianDays === null
                  ? null
                  : `median ${managed.medianDays} ${managed.medianDays === 1 ? "day" : "days"}`,
              ]
                .filter((part) => part !== null)
                .join(" · ")
            : undefined,
        },
      ]
    : [];
  const rows: StatRow[] = [
    p50,
    {
      key: "target",
      label: "P(target)",
      value:
        target === null
          ? "—"
          : answered && weighted.target
            ? formatPercent(weighted.target.probability.value)
            : WAITING,
      detail:
        answered && weighted.target
          ? `reaching ${formatMoney(weighted.target.dollars)} at a daily close`
          : undefined,
    },
    ...managedRow,
    {
      key: "expectedValue",
      label: "Expected value",
      value: formatMoney(weighted.expectedValue.value),
      detail: `± ${formatMoney(weighted.expectedValue.error, { sign: false })} over ${count(view.paths)} paths`,
    },
    { key: "cvar", label: "CVaR 95%", value: formatMoney(weighted.cvar.value) },
  ];
  const touch = touchText(view);
  if (touch) rows.push({ key: "touch", label: "Touch", value: touch });
  return rows;
}

export interface StatGroup {
  title: string;
  rows: StatRow[];
}

const MINUS = "−";

function extreme(value: ExtremeView): string {
  switch (value.kind) {
    case "bounded":
      return formatMoney(value.amount);
    case "unbounded":
      return "Unlimited";
    case "modelDependent":
      return `${formatMoney(value.low)} to ${formatMoney(value.high)}`;
  }
}

/** "−$294.73 to −$113.85 across IV scenarios", when the extreme depends on the vol. */
function acrossScenarios(range: ExtremeView | null): string | undefined {
  if (!range) return undefined;
  if (range.kind === "unbounded") return undefined;
  return `${extreme(range)} across IV scenarios`;
}

function entry(cost: number): string {
  if (cost < 0) return `Credit ${formatMoney(-cost, { sign: false })}`;
  if (cost > 0) return `Debit ${formatMoney(cost, { sign: false })}`;
  return formatMoney(0);
}

/** The models the comparison row lists: all but an L4 that is not offered here. */
function compared(view: AnalysisView): AnalysisView["comparison"] {
  return view.comparison.filter(
    (m) => !(m.key === "l4" && m.reason === "not_volatility_etp"),
  );
}

/** `L0 41.7% · L1 41.7% · L2 —`: one probability per model, each labelled. */
export function comparisonText(view: AnalysisView): string {
  return compared(view)
    .map(
      (m) =>
        `${m.key.toUpperCase()} ${m.pop === null ? "—" : formatPercent(m.pop)}`,
    )
    .join(" · ");
}

/** What a reason code for a missing model means, in a few words. */
const WHY_NOT: Record<string, string> = {
  no_surface: "no vol surface",
  no_history: "no price history",
  history_too_short: "price history too short",
  history_unusable: "price history unusable",
  history_failed: "price history could not be fetched",
};

/** `L2 no price history · L3 no price history`: why each dash is one; null with none. */
export function comparisonReasons(view: AnalysisView): string | null {
  const missing = compared(view).filter((m) => m.pop === null);
  if (missing.length === 0) return null;
  return missing
    .map((m) => {
      const reason = m.reason ?? "unavailable";
      return `${m.key.toUpperCase()} ${WHY_NOT[reason] ?? reason}`;
    })
    .join(" · ");
}

/**
 * What the scoreboard's gate says of the default model: whether L3 has
 * earned it over L0, and on what. Null where the board has no L3.
 */
export function gateText(view: AnalysisView): string | null {
  const gate = view.scoreboard?.gate;
  if (!gate) return null;
  const statistic =
    gate.statistic === null ? "no test statistic" : `statistic ${gate.statistic.toFixed(2)}`;
  const on = `${statistic} against ${gate.critical.toFixed(3)} over ${gate.origins} shared origins (at least ${gate.minOrigins} needed)`;
  return gate.l3IsDefault
    ? `L3 is this underlying's default: it has scored better than L0 by more than chance explains (${on}).`
    : `L0 is this underlying's default: L3 has not scored better than L0 by more than chance explains (${on}).`;
}

/** The scoreboard's rows, best (lowest) CRPS first; ties keep their order. */
export function scoreboardRows(view: AnalysisView): ScoreRowView[] {
  return [...(view.scoreboard?.rows ?? [])].sort((a, b) => a.rank - b.rank);
}

/** A row's rank as shown: `1`, or `=2` where rows tie. */
export function rankText(row: ScoreRowView): string {
  return `${row.tied ? "=" : ""}${row.rank}`;
}

/** What a row's PIT histogram says, for its tooltip. */
export function pitText(row: ScoreRowView): string {
  return `Where ${row.origins} outcomes fell in this model's own forecasts, by tenth: ${row.pitTenths.join(", ")}. Even counts are a calibrated model's; a hump says its forecasts were too wide, a U too narrow. KS statistic ${row.ks.toFixed(3)} (0 is perfectly even).`;
}

/** `3 not fitted` where the model could not be fitted at some origins. */
export function unfittedText(row: ScoreRowView): string | null {
  return row.unfitted > 0 ? `${row.unfitted} not fitted` : null;
}

/** `scored from 2024` for a model whose scores start when option history does. */
export function scoredFrom(row: ScoreRowView): string | null {
  return row.scoredFrom === null
    ? null
    : `scored from ${row.scoredFrom.slice(0, 4)}`;
}

export function statGroups(view: AnalysisView): StatGroup[] {
  const move = view.expectedMove;
  return [
    {
      title: "Probability",
      rows: [
        {
          key: "pop",
          label: "Prob. of profit",
          value: formatPercent(view.pop),
        },
        {
          key: "popByModel",
          label: "POP by model",
          value: comparisonText(view),
          detail: comparisonReasons(view) ?? undefined,
        },
        {
          key: "percentiles",
          label: "±1σ range",
          value: `${formatPrice(view.percentiles.low)} – ${formatPrice(view.percentiles.high)}`,
        },
        {
          key: "expectedMove",
          label: "Expected move",
          value:
            move.kind === "value"
              ? `±${move.amount.toFixed(2)}`
              : "Unavailable",
        },
      ],
    },
    {
      title: "Outcome",
      rows: [
        {
          key: "maxProfit",
          label: "Max profit",
          value: extreme(view.maxProfit),
          detail: acrossScenarios(view.maxProfitRange),
        },
        {
          key: "maxLoss",
          label: "Max loss",
          value: extreme(view.maxLoss),
          detail: acrossScenarios(view.maxLossRange),
        },
        {
          key: "breakevens",
          label: "Breakevens",
          value: view.breakevens.length
            ? view.breakevens.map(formatPrice).join(" · ")
            : "None",
        },
        { key: "entryCost", label: "Entry", value: entry(view.entryCost) },
        {
          key: "pnlAtSpot",
          label: "P&L at spot",
          value: formatMoney(view.pnlAtSpot),
        },
      ],
    },
    {
      title: "Greeks",
      rows: [
        {
          key: "delta",
          label: "Δ Delta",
          value: formatSigned(view.greeks.delta),
        },
        {
          key: "gamma",
          label: "Γ Gamma",
          value: formatSigned(view.greeks.gamma),
        },
        {
          key: "theta",
          label: "Θ Theta",
          value: formatSigned(view.greeks.theta),
        },
        { key: "vega", label: "Vega", value: formatSigned(view.greeks.vega) },
      ],
    },
  ];
}

export interface GreeksRow {
  /** `Dec18` for an expiry, `Net` for the total. */
  label: string;
  delta: string;
  gamma: string;
  theta: string;
  vega: string;
}

function greeksRow(label: string, g: GreeksView): GreeksRow {
  return {
    label,
    delta: formatSigned(g.delta),
    gamma: formatSigned(g.gamma),
    theta: formatSigned(g.theta),
    vega: formatSigned(g.vega),
  };
}

/** One row per expiry, then the net; empty for a single expiry, where the net says it all. */
export function greeksTable(view: AnalysisView): GreeksRow[] {
  if (view.greeksByExpiry.length < 2) return [];
  return [
    ...view.greeksByExpiry.map((b) => greeksRow(shortDate(b.expiry), b.greeks)),
    greeksRow("Net", view.greeks),
  ];
}

/** `+0.24%`, `−1.00%`. */
function signedPercent(x: number): string {
  const text = `${Math.abs(x * 100).toFixed(2)}%`;
  return x < 0 ? `${MINUS}${text}` : `+${text}`;
}

/**
 * The chain's own model behind a live analysis, as parts of the assumptions
 * line: `eSSVI surface: Dec18 fitted, Jan15 fallback` and
 * `carry Dec18 −1.00%, Jan15 0.00% (assumed)`. Empty for a fixture's flat
 * parameters.
 */
export function marketLine(view: AnalysisView): string[] {
  const market = view.assumptions.market;
  if (!market || market.length === 0) return [];
  const surface = market
    .map((e) => `${shortDate(e.expiry)} ${e.quality}`)
    .join(", ");
  const carry = market
    .map(
      (e) =>
        `${shortDate(e.expiry)} ${e.carryAssumed ? "0.00% (assumed)" : signedPercent(e.carryYield)}`,
    )
    .join(", ");
  return [`eSSVI surface: ${surface}`, `carry ${carry}`];
}

/**
 * The risk-free rate at each expiry, with the date of the table it comes
 * from and whether to doubt it: `assumed` when the built-in table stands in
 * for yours, `stale` when the table is more than 90 days old. A table read
 * from FRED says so, with the day its yields were observed. Empty for a
 * fixture, whose rate is its own.
 */
export function ratesLine(view: AnalysisView): string[] {
  const rates = view.assumptions.rates;
  if (!rates || rates.tenors.length === 0) return [];
  const each = rates.tenors
    .map((t) => `${shortDate(t.expiry)} ${(t.rate * 100).toFixed(2)}%`)
    .join(", ");
  const doubts = [
    rates.flags.includes("assumed") ? "assumed" : null,
    rates.flags.includes("stale_rates") ? "stale" : null,
  ].filter((d) => d !== null);
  const whose = rates.source === "fred" ? "FRED" : "table";
  const table = [`${whose} of ${rates.asOf}`, ...doubts].join(", ");
  return [`rate ${each} (${table})`];
}

const MONTHS = [
  "Jan",
  "Feb",
  "Mar",
  "Apr",
  "May",
  "Jun",
  "Jul",
  "Aug",
  "Sep",
  "Oct",
  "Nov",
  "Dec",
];

/** `2026-12-18` → `Dec18`. */
export function shortDate(iso: string): string {
  const [, month, day] = iso.split("-");
  return `${MONTHS[Number(month) - 1] ?? "?"}${day ?? ""}`;
}

/** `+1 Dec18 90P`, `−2 Dec18 25C`, `+100 sh`. */
export function legLabel(leg: LegView): string {
  const quantity = `${leg.quantity < 0 ? MINUS : "+"}${Math.abs(leg.quantity)}`;
  if (leg.right === null || leg.strike === null || leg.expiry === null)
    return `${quantity} sh`;
  return `${quantity} ${shortDate(leg.expiry)} ${formatStrike(leg.strike)}${leg.right === "call" ? "C" : "P"}`;
}

function formatStrike(strike: number): string {
  return Number.isInteger(strike)
    ? String(strike)
    : String(Number(strike.toFixed(3)));
}
