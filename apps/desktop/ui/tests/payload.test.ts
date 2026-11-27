import { describe, expect, test } from "vitest";
import { PayloadError, decodeAnalysis, decodeCurveBlock } from "../src/payload";
import { readBinary, readJson } from "./fixtures";

interface CurveGolden {
  grid: number[];
  evaluated: number[];
  horizon: number[];
  density: number[];
}

describe("payload", () => {
  // Plan check M0-15 3: the decoding half.
  test("M0-15 F1's curve block decodes to the JSON golden element for element", () => {
    const golden = readJson<CurveGolden>("f1_curves.json");
    const curves = decodeCurveBlock(readBinary("f1_curves.bin"));
    expect(curves).toHaveLength(4);
    const [grid, evaluated, horizon, density] = curves;
    for (const [decoded, expected] of [
      [grid, golden.grid],
      [evaluated, golden.evaluated],
      [horizon, golden.horizon],
      [density, golden.density],
    ] as const) {
      expect(decoded).toBeInstanceOf(Float64Array);
      expect(decoded?.length).toBe(expected.length);
      // Exact: Object.is distinguishes even -0 from 0.
      expected.forEach((value, i) => expect(Object.is(decoded?.[i], value)).toBe(true));
    }
    expect(golden.grid).toHaveLength(305);
  });

  test("M0-15 an analysis message decodes to its header and the same curves", () => {
    const { view, curves } = decodeAnalysis(readBinary("f1_analysis.bin"));
    const golden = readJson<CurveGolden>("f1_curves.json");
    expect(view.underlying).toBe("TEST");
    expect(view.points).toBe(305);
    expect(view.maxProfit).toEqual({ kind: "bounded", amount: 150, at: 95 });
    expect(view.breakevens).toEqual([93.5, 106.5]);
    expect(Array.from(curves.horizon)).toEqual(golden.horizon);
  });

  test("M0-15 damaged payloads are refused", () => {
    const good = readBinary("f1_curves.bin");
    const badMagic = good.slice(0);
    new Uint8Array(badMagic)[0] = 0x58;
    expect(() => decodeCurveBlock(badMagic)).toThrow(PayloadError);
    expect(() => decodeCurveBlock(good.slice(0, good.byteLength - 8))).toThrow(PayloadError);
    expect(() => decodeAnalysis(good)).toThrow(PayloadError);
  });
});
