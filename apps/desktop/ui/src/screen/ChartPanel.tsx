import { useEffect, useMemo, useRef, useState } from "react";
import {
  type Exits,
  type Ghost,
  type PlanMarker,
  type StrikeHandle,
  type Viewport,
  chartModel,
} from "../chart/model";
import {
  type ExitLine,
  exitAt,
  exitLevelAt,
  handleAt,
  hitTest,
  layout,
  planMarkerAt,
  priceAt,
  renderChart,
  sizeCanvas,
} from "../chart/render";
import type { DecodedAnalysis } from "../payload";

const DEFAULT_SIZE = { width: 880, height: 520 };

/** What the chart tells its owner about a handle being dragged. */
export interface StrikeDragHandlers {
  /** The handle of the leg at this place was taken hold of. */
  onGrab: (leg: number) => void;
  /** The pointer is over this price. */
  onMove: (price: number) => void;
  /** Let go on the chart: the leg stays where it is now. */
  onDrop: () => void;
  /** Escape, or let go off the chart: the leg goes back. */
  onCancel: () => void;
}

/**
 * The risk-profile chart, sized to its container, with a hover crosshair.
 * The target and limit lines can be dragged: the line follows the pointer
 * to the dollar, and letting go sets it. Each leg's handle on the price
 * axis can be dragged along it: letting go on the chart drops it, and
 * Escape or letting go anywhere else gives the drag up. The price axis
 * stays as it was for as long as a handle is held.
 */
export function ChartPanel({
  analysis,
  ghost,
  candidate,
  exits,
  onExit,
  plan,
  onPlanHover,
  handles,
  strikeDrag,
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
  /** A handle on the price axis for each leg that can be dragged. */
  handles?: StrikeHandle[];
  /** What dragging a handle does; without it the handles are not drawn. */
  strikeDrag?: StrikeDragHandlers;
}) {
  const wrapper = useRef<HTMLDivElement>(null);
  const canvas = useRef<HTMLCanvasElement>(null);
  const [size, setSize] = useState(DEFAULT_SIZE);
  const [crosshair, setCrosshair] = useState<number | undefined>(undefined);
  // The line being dragged and where it is now; nothing is set until it
  // is let go.
  const [drag, setDrag] = useState<{ line: ExitLine; level: number } | null>(null);
  const [over, setOver] = useState(false);
  // The price range as it was when a handle was taken hold of: held, the
  // axis does not move however the curve under it changes.
  const [grabbed, setGrabbed] = useState<[number, number] | null>(null);
  const [overHandle, setOverHandle] = useState(false);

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
  const model = useMemo(() => {
    if (!analysis) return null;
    const drawn = chartModel(analysis, crosshair, ghost, candidate, shown, plan);
    return {
      ...drawn,
      handles: strikeDrag ? handles : undefined,
      domain: (strikeDrag && grabbed) ?? undefined,
    };
  }, [analysis, crosshair, ghost, candidate, shown, plan, handles, strikeDrag, grabbed]);

  // A held handle is let go of wherever the button comes up, and Escape
  // gives it up: both are heard on the window. Off the chart the drag is
  // given up; on it, the chart's own handler drops the leg.
  const cancel = strikeDrag?.onCancel;
  const holding = grabbed !== null && strikeDrag !== undefined;
  useEffect(() => {
    if (!holding || !cancel) return;
    const giveUp = () => {
      setGrabbed(null);
      cancel();
    };
    const onUp = (event: MouseEvent) => {
      if (event.target !== canvas.current) giveUp();
    };
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") giveUp();
    };
    window.addEventListener("mouseup", onUp);
    window.addEventListener("keydown", onKey);
    return () => {
      window.removeEventListener("mouseup", onUp);
      window.removeEventListener("keydown", onKey);
    };
  }, [holding, cancel]);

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
        data-handles={(model?.handles ?? []).map((h) => `${h.leg}@${h.strike}`).join(" ")}
        data-held={holding ? (model?.handles?.find((h) => h.held)?.leg ?? "") : ""}
        style={
          overHandle || holding
            ? { cursor: "ew-resize" }
            : over || drag
              ? { cursor: "ns-resize" }
              : undefined
        }
        onMouseDown={(event) => {
          if (!model) return;
          const bounds = event.currentTarget.getBoundingClientRect();
          const [px, py] = [event.clientX - bounds.left, event.clientY - bounds.top];
          // A handle is taken before a line it lies on.
          const leg = strikeDrag ? handleAt(model, viewport, px, py) : null;
          if (leg !== null && strikeDrag) {
            const [low, high] = layout(model, viewport).x.domain;
            setGrabbed([low, high]);
            setCrosshair(undefined);
            strikeDrag.onGrab(leg);
            return;
          }
          if (!onExit) return;
          const line = exitAt(model, viewport, px, py);
          if (line) setDrag({ line, level: exitLevelAt(model, viewport, line, py) });
        }}
        onMouseMove={(event) => {
          if (!model) return;
          const bounds = event.currentTarget.getBoundingClientRect();
          const [px, py] = [event.clientX - bounds.left, event.clientY - bounds.top];
          if (holding) {
            strikeDrag?.onMove(priceAt(model, viewport, px));
            return;
          }
          if (drag) {
            const level = exitLevelAt(model, viewport, drag.line, py);
            if (level !== drag.level) setDrag({ line: drag.line, level });
            return;
          }
          setOver(onExit !== undefined && exitAt(model, viewport, px, py) !== null);
          setOverHandle(strikeDrag !== undefined && handleAt(model, viewport, px, py) !== null);
          setCrosshair(hitTest(model, viewport, px)?.index);
          onPlanHover?.(planMarkerAt(model, viewport, px));
        }}
        onMouseUp={() => {
          if (holding) {
            setGrabbed(null);
            strikeDrag?.onDrop();
            return;
          }
          if (!drag) return;
          setDrag(null);
          if (exits?.[drag.line] !== drag.level) onExit?.(drag.line, drag.level);
        }}
        onMouseLeave={() => {
          // A drag that leaves the chart is given up: nothing is set.
          // A held handle is not: the pointer may come back with it.
          setDrag(null);
          setOver(false);
          setOverHandle(false);
          setCrosshair(undefined);
          onPlanHover?.(null);
        }}
      />
    </div>
  );
}
