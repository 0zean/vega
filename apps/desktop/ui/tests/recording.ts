// A ChartContext that records every call and property write, so drawing can
// be snapshotted and inspected without a canvas.

import type { ChartContext } from "../src/chart/context";

export interface Call {
  op: string;
  args: (number | string | number[])[];
}

export class RecordingContext implements ChartContext {
  readonly calls: Call[] = [];
  private state = {
    strokeStyle: "" as string | CanvasGradient | CanvasPattern,
    fillStyle: "" as string | CanvasGradient | CanvasPattern,
    lineWidth: 1,
    font: "",
    textAlign: "start" as CanvasTextAlign,
    textBaseline: "alphabetic" as CanvasTextBaseline,
  };

  private record(op: string, ...args: Call["args"]): void {
    this.calls.push({ op, args });
  }

  get strokeStyle() { return this.state.strokeStyle; }
  set strokeStyle(v) { this.state.strokeStyle = v; this.record("strokeStyle=", String(v)); }
  get fillStyle() { return this.state.fillStyle; }
  set fillStyle(v) { this.state.fillStyle = v; this.record("fillStyle=", String(v)); }
  get lineWidth() { return this.state.lineWidth; }
  set lineWidth(v) { this.state.lineWidth = v; this.record("lineWidth=", v); }
  get font() { return this.state.font; }
  set font(v) { this.state.font = v; this.record("font=", v); }
  get textAlign() { return this.state.textAlign; }
  set textAlign(v) { this.state.textAlign = v; this.record("textAlign=", v); }
  get textBaseline() { return this.state.textBaseline; }
  set textBaseline(v) { this.state.textBaseline = v; this.record("textBaseline=", v); }

  save() { this.record("save"); }
  restore() { this.record("restore"); }
  setTransform(a: number, b: number, c: number, d: number, e: number, f: number) {
    this.record("setTransform", a, b, c, d, e, f);
  }
  clearRect(x: number, y: number, w: number, h: number) { this.record("clearRect", x, y, w, h); }
  fillRect(x: number, y: number, w: number, h: number) { this.record("fillRect", x, y, w, h); }
  beginPath() { this.record("beginPath"); }
  closePath() { this.record("closePath"); }
  moveTo(x: number, y: number) { this.record("moveTo", x, y); }
  lineTo(x: number, y: number) { this.record("lineTo", x, y); }
  rect(x: number, y: number, w: number, h: number) { this.record("rect", x, y, w, h); }
  arc(x: number, y: number, r: number, start: number, end: number) {
    this.record("arc", x, y, r, start, end);
  }
  stroke() { this.record("stroke"); }
  fill() { this.record("fill"); }
  clip() { this.record("clip"); }
  setLineDash(segments: number[]) { this.record("setLineDash", [...segments]); }
  fillText(text: string, x: number, y: number) { this.record("fillText", text, x, y); }

  /** One line per call, numbers at full precision. */
  text(): string {
    return this.calls
      .map(({ op, args }) =>
        [op, ...args.map((a) => (Array.isArray(a) ? `[${a.join(",")}]` : String(a)))].join(" "),
      )
      .join("\n") + "\n";
  }

  /** Every number passed to any call. */
  numbers(): number[] {
    return this.calls.flatMap(({ args }) =>
      args.flatMap((a) => (Array.isArray(a) ? a : typeof a === "number" ? [a] : [])),
    );
  }
}
