// The stats column's rows: labels and formatted values for an analysis.
// Formatting only; every number arrives computed.

import type { AnalysisView, ExtremeView, LegView, StatKey } from "../bindings";
import { formatMoney, formatPercent, formatPrice, formatSigned } from "../format";

export interface StatRow {
  key: StatKey;
  label: string;
  value: string;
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

function entry(cost: number): string {
  if (cost < 0) return `Credit ${formatMoney(-cost, { sign: false })}`;
  if (cost > 0) return `Debit ${formatMoney(cost, { sign: false })}`;
  return formatMoney(0);
}

export function statGroups(view: AnalysisView): StatGroup[] {
  const move = view.expectedMove;
  return [
    {
      title: "Probability",
      rows: [
        { key: "pop", label: "Prob. of profit", value: formatPercent(view.pop) },
        {
          key: "percentiles",
          label: "±1σ range",
          value: `${formatPrice(view.percentiles.low)} – ${formatPrice(view.percentiles.high)}`,
        },
        {
          key: "expectedMove",
          label: "Expected move",
          value: move.kind === "value" ? `±${move.amount.toFixed(2)}` : "Unavailable",
        },
      ],
    },
    {
      title: "Outcome",
      rows: [
        { key: "maxProfit", label: "Max profit", value: extreme(view.maxProfit) },
        { key: "maxLoss", label: "Max loss", value: extreme(view.maxLoss) },
        {
          key: "breakevens",
          label: "Breakevens",
          value: view.breakevens.length ? view.breakevens.map(formatPrice).join(" · ") : "None",
        },
        { key: "entryCost", label: "Entry", value: entry(view.entryCost) },
        { key: "pnlAtSpot", label: "P&L at spot", value: formatMoney(view.pnlAtSpot) },
      ],
    },
    {
      title: "Greeks",
      rows: [
        { key: "delta", label: "Δ Delta", value: formatSigned(view.greeks.delta) },
        { key: "gamma", label: "Γ Gamma", value: formatSigned(view.greeks.gamma) },
        { key: "theta", label: "Θ Theta", value: formatSigned(view.greeks.theta) },
        { key: "vega", label: "Vega", value: formatSigned(view.greeks.vega) },
      ],
    },
  ];
}

const MONTHS = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

/** `2026-12-18` → `Dec18`. */
export function shortDate(iso: string): string {
  const [, month, day] = iso.split("-");
  return `${MONTHS[Number(month) - 1] ?? "?"}${day ?? ""}`;
}

/** `+1 Dec18 90P`, `−2 Dec18 25C`, `+100 sh`. */
export function legLabel(leg: LegView): string {
  const quantity = `${leg.quantity < 0 ? MINUS : "+"}${Math.abs(leg.quantity)}`;
  if (leg.right === null || leg.strike === null || leg.expiry === null) return `${quantity} sh`;
  return `${quantity} ${shortDate(leg.expiry)} ${formatStrike(leg.strike)}${leg.right === "call" ? "C" : "P"}`;
}

function formatStrike(strike: number): string {
  return Number.isInteger(strike) ? String(strike) : String(Number(strike.toFixed(3)));
}
