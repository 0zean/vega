import { useEffect, useMemo, useRef, useState } from "react";
import { type Ghost, type Viewport, chartModel } from "../chart/model";
import { hitTest, renderChart, sizeCanvas } from "../chart/render";
import type { DecodedAnalysis } from "../payload";

const DEFAULT_SIZE = { width: 880, height: 520 };

/** The risk-profile chart, sized to its container, with a hover crosshair. */
export function ChartPanel({
  analysis,
  ghost,
  candidate,
}: {
  analysis: DecodedAnalysis | null;
  /** While a what-if is active: the position it is compared against. */
  ghost?: Ghost;
  /** While an adjustment is selected: the position after it. */
  candidate?: Ghost;
}) {
  const wrapper = useRef<HTMLDivElement>(null);
  const canvas = useRef<HTMLCanvasElement>(null);
  const [size, setSize] = useState(DEFAULT_SIZE);
  const [crosshair, setCrosshair] = useState<number | undefined>(undefined);

  useEffect(() => {
    const element = wrapper.current;
    if (!element || typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(([entry]) => {
      if (!entry) return;
      const { width, height } = entry.contentRect;
      if (width > 0 && height > 0) setSize({ width: Math.floor(width), height: Math.floor(height) });
    });
    observer.observe(element);
    return () => observer.disconnect();
  }, []);

  const viewport: Viewport = useMemo(
    () => ({ ...size, dpr: typeof window === "undefined" ? 1 : window.devicePixelRatio || 1 }),
    [size],
  );
  const model = useMemo(
    () => (analysis ? chartModel(analysis, crosshair, ghost, candidate) : null),
    [analysis, crosshair, ghost, candidate],
  );

  useEffect(() => {
    const element = canvas.current;
    if (!element || !model) return;
    const ctx = element.getContext("2d");
    if (!ctx) return;
    sizeCanvas(element, viewport);
    renderChart(ctx, model, viewport);
  }, [model, viewport]);

  return (
    <div className="chart" ref={wrapper}>
      <canvas
        ref={canvas}
        role="img"
        aria-label="Risk profile: profit and loss against the underlying's price"
        onMouseMove={(event) => {
          if (!model) return;
          const bounds = event.currentTarget.getBoundingClientRect();
          setCrosshair(hitTest(model, viewport, event.clientX - bounds.left)?.index);
        }}
        onMouseLeave={() => setCrosshair(undefined)}
      />
    </div>
  );
}
