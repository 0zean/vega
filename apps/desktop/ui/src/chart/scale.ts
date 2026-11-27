// Linear scales for the chart. Mapping multiplies before it divides, so
// round numbers on both sides map exactly (25 ↦ 190 on [10, 50] → [40, 440]);
// d3-scale is used only to choose tick values.

import { scaleLinear } from "d3-scale";

export interface LinearScale {
  readonly domain: readonly [number, number];
  readonly range: readonly [number, number];
  (value: number): number;
  invert(pixel: number): number;
  ticks(count: number): number[];
}

export function linearScale(
  domain: readonly [number, number],
  range: readonly [number, number],
): LinearScale {
  const [d0, d1] = domain;
  const [r0, r1] = range;
  const map = (value: number) => r0 + ((value - d0) * (r1 - r0)) / (d1 - d0);
  const invert = (pixel: number) => d0 + ((pixel - r0) * (d1 - d0)) / (r1 - r0);
  const ticks = (count: number) => scaleLinear().domain([d0, d1]).ticks(count);
  return Object.assign(map, { domain, range, invert, ticks });
}
