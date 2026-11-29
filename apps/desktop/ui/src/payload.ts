// Decodes the binary analysis messages the shell replies with. The layout is
// defined in apps/desktop/src-tauri/src/payload.rs; its constants arrive
// through the generated bindings.

import { type AnalysisView, PAYLOAD } from "./bindings";

/** The curves of an analysis, aligned point for point with `grid`. */
export interface Curves {
  grid: Float64Array;
  /** Profit and loss on the evaluation date. */
  evaluated: Float64Array;
  /** Profit and loss at the horizon. */
  horizon: Float64Array;
  /** Density of the price distribution at the horizon, per $1. */
  density: Float64Array;
  /** Profit and loss at the horizon at the IV band's edges, when it has one. */
  band?: { low: Float64Array; high: Float64Array };
}

export interface DecodedAnalysis {
  view: AnalysisView;
  curves: Curves;
}

export class PayloadError extends Error {}

// Float64Array reads in the platform's byte order; the payload is
// little-endian, which every platform Vega ships on is.
const LITTLE_ENDIAN = new Uint8Array(new Uint16Array([1]).buffer)[0] === 1;

function magic(bytes: Uint8Array, at: number): string {
  return String.fromCharCode(...bytes.subarray(at, at + 4));
}

/**
 * The curves of a curve block starting at `offset`, which must be a
 * multiple of 8. The arrays are views into `buffer`, not copies.
 */
export function decodeCurveBlock(buffer: ArrayBuffer, offset = 0): Float64Array[] {
  if (!LITTLE_ENDIAN) throw new PayloadError("big-endian platforms are not supported");
  if (offset % 8 !== 0) throw new PayloadError("curve block is not 8-byte aligned");
  const bytes = new Uint8Array(buffer);
  if (bytes.length < offset + PAYLOAD.curveHeaderBytes) throw new PayloadError("truncated");
  if (magic(bytes, offset) !== PAYLOAD.curveMagic) throw new PayloadError("bad curve magic");
  const header = new DataView(buffer, offset, PAYLOAD.curveHeaderBytes);
  const count = header.getUint32(4, true);
  const points = header.getUint32(8, true);
  const start = offset + PAYLOAD.curveHeaderBytes;
  if (bytes.length !== start + 8 * count * points) throw new PayloadError("truncated");
  return Array.from(
    { length: count },
    (_, i) => new Float64Array(buffer, start + 8 * points * i, points),
  );
}

/** An analysis message: the JSON header, then the curve block. */
export function decodeAnalysis(buffer: ArrayBuffer): DecodedAnalysis {
  const bytes = new Uint8Array(buffer);
  if (bytes.length < 8) throw new PayloadError("truncated");
  if (magic(bytes, 0) !== PAYLOAD.analysisMagic) throw new PayloadError("bad analysis magic");
  const length = new DataView(buffer, 4, 4).getUint32(0, true);
  if (bytes.length < 8 + length) throw new PayloadError("truncated");
  const view = JSON.parse(new TextDecoder().decode(bytes.subarray(8, 8 + length))) as AnalysisView;
  const blockStart = Math.ceil((8 + length) / 8) * 8;
  const curves = decodeCurveBlock(buffer, blockStart);
  const [grid, evaluated, horizon, density, low, high] = curves;
  const banded = view.bandPoints !== null;
  const expected = PAYLOAD.analysisCurves.length + (banded ? PAYLOAD.bandCurves.length : 0);
  if (!grid || !evaluated || !horizon || !density || curves.length !== expected) {
    throw new PayloadError(`this analysis carries ${expected} curves, not ${curves.length}`);
  }
  const band = banded && low && high ? { low, high } : undefined;
  return { view, curves: { grid, evaluated, horizon, density, ...(band ? { band } : {}) } };
}
