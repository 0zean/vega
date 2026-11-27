// Display formatting. Fixed to en-US so text is the same on every machine.

const MINUS = "−";

const dollars = new Intl.NumberFormat("en-US", {
  minimumFractionDigits: 2,
  maximumFractionDigits: 2,
});
const wholeDollars = new Intl.NumberFormat("en-US", { maximumFractionDigits: 0 });

/** `+$150.00`, `−$350.00`, `$0.00`. A true minus sign, not a hyphen. */
export function formatMoney(value: number, { sign = true, cents = true } = {}): string {
  const body = (cents ? dollars : wholeDollars).format(Math.abs(value));
  const rounded = Number((cents ? Math.abs(value).toFixed(2) : Math.abs(value).toFixed(0)));
  if (rounded === 0) return `$${body}`;
  if (value < 0) return `${MINUS}$${body}`;
  return sign ? `+$${body}` : `$${body}`;
}

/** A price to two decimals: `93.50`. */
export function formatPrice(value: number): string {
  return value.toFixed(2);
}

/** A tick label: at most two decimals, no trailing zeros. */
export function formatTick(value: number): string {
  return String(Number(value.toFixed(2)));
}

/** A probability as a percentage to one decimal: `74.4%`. */
export function formatPercent(probability: number): string {
  return `${(probability * 100).toFixed(1)}%`;
}

/** A signed number with a true minus sign: `+3.54`, `−0.74`. */
export function formatSigned(value: number, digits = 2): string {
  const body = Math.abs(value).toFixed(digits);
  if (Number(body) === 0) return body;
  return value < 0 ? `${MINUS}${body}` : `+${body}`;
}
