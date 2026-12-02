// The stats column's rows: labels and formatted values for an analysis.
// Formatting only; every number arrives computed.

import type {
  AnalysisView,
  ExtremeView,
  GreeksView,
  LegView,
  ScoreRowView,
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

/** `L0 41.7% · L1 41.7% · L2 —`: one probability per model, each labelled. */
export function comparisonText(view: AnalysisView): string {
  return view.comparison
    .map(
      (m) =>
        `${m.key.toUpperCase()} ${m.pop === null ? "—" : formatPercent(m.pop)}`,
    )
    .join(" · ");
}

/** The scoreboard's rows, best (lowest) CRPS first. */
export function scoreboardRows(view: AnalysisView): ScoreRowView[] {
  return [...(view.scoreboard?.rows ?? [])].sort((a, b) => a.crps - b.crps);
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
 * for yours, `stale` when the table is more than 90 days old. Empty for a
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
  const table = [`table of ${rates.asOf}`, ...doubts].join(", ");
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
