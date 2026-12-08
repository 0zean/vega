import { useEffect, useMemo, useRef, useState } from "react";
import {
  type Exits,
  type Ghost,
  type PlanMarker,
  type Viewport,
  chartModel,
} from "../chart/model";
import {
  type ExitLine,
  exitAt,
  exitLevelAt,
  hitTest,
  planMarkerAt,
  renderChart,
  sizeCanvas,
} from "../chart/render";
import type { DecodedAnalysis } from "../payload";

const DEFAULT_SIZE = { width: 880, height: 520 };

/**
 * The risk-profile chart, sized to its container, with a hover crosshair.
 * The target and limit lines can be dragged: the line follows the pointer
 * to the dollar, and letting go sets it.
 */
export function ChartPanel({
  analysis,
  ghost,
  candidate,
  exits,
  onExit,
  plan,
  onPlanHover,
}: {
  analysis: DecodedAnalysis | null;
  /** While a what-if is active: the position it is compared against. */
  ghost?: Ghost;
  /** While an adjustment is selected: the position after it. */
  candidate?: Ghost;
  /** The profit target and loss limit, drawn as lines. */
  exits?: Exits;
  /** A line was dragged to a new level, in whole dollars. */
  onExit?: (line: ExitLine, level: number) => void;
  /** The hedge plan's steps, drawn as markers. */
  plan?: PlanMarker[];
  /** The pointer came onto a plan marker, or left it. */
  onPlanHover?: (key: string | null) => void;
}) {
  const wrapper = useRef<HTMLDivElement>(null);
  const canvas = useRef<HTMLCanvasElement>(null);
  const [size, setSize] = useState(DEFAULT_SIZE);
  const [crosshair, setCrosshair] = useState<number | undefined>(undefined);
  // The line being dragged and where it is now; nothing is set until it
  // is let go.
  const [drag, setDrag] = useState<{ line: ExitLine; level: number } | null>(null);
  const [over, setOver] = useState(false);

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
  const shown = useMemo<Exits | undefined>(
    () => (drag && exits ? { ...exits, [drag.line]: drag.level } : exits),
    [exits, drag],
  );
  const model = useMemo(
    () => (analysis ? chartModel(analysis, crosshair, ghost, candidate, shown, plan) : null),
    [analysis, crosshair, ghost, candidate, shown, plan],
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
        data-target={shown?.target ?? ""}
        data-limit={shown?.limit ?? ""}
        style={over || drag ? { cursor: "ns-resize" } : undefined}
        onMouseDown={(event) => {
          if (!model || !onExit) return;
          const bounds = event.currentTarget.getBoundingClientRect();
          const [px, py] = [event.clientX - bounds.left, event.clientY - bounds.top];
          const line = exitAt(model, viewport, px, py);
          if (line) setDrag({ line, level: exitLevelAt(model, viewport, line, py) });
        }}
        onMouseMove={(event) => {
          if (!model) return;
          const bounds = event.currentTarget.getBoundingClientRect();
          const [px, py] = [event.clientX - bounds.left, event.clientY - bounds.top];
          if (drag) {
            const level = exitLevelAt(model, viewport, drag.line, py);
            if (level !== drag.level) setDrag({ line: drag.line, level });
            return;
          }
          setOver(onExit !== undefined && exitAt(model, viewport, px, py) !== null);
          setCrosshair(hitTest(model, viewport, px)?.index);
          onPlanHover?.(planMarkerAt(model, viewport, px));
        }}
        onMouseUp={() => {
          if (!drag) return;
          setDrag(null);
          if (exits?.[drag.line] !== drag.level) onExit?.(drag.line, drag.level);
        }}
        onMouseLeave={() => {
          // A drag that leaves the chart is given up: nothing is set.
          setDrag(null);
          setOver(false);
          setCrosshair(undefined);
          onPlanHover?.(null);
        }}
      />
    </div>
  );
}
