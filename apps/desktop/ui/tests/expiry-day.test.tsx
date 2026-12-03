// @vitest-environment jsdom
// Plan unit M10-04, on screen: the expiry-day warnings the shell raises
// are said on the hedge strip in words. When each is raised is the
// shell's check 4, `apps/desktop/src-tauri/tests/m10_04_activities.rs`.

import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, test } from "vitest";
import type { HedgeView } from "../src/bindings";
import { HedgeStrip, PROMPT_TEXT } from "../src/screen/HedgeStrip";
import { readJson } from "./fixtures";

const F4_HEDGE = readJson<HedgeView>("f4_hedge.json");

function strip(prompts: string[]) {
  render(
    <HedgeStrip
      view={{ ...F4_HEDGE, prompts }}
      explorerOpen={false}
      onSuggest={() => {}}
      selected={null}
      onSelect={() => {}}
    />,
  );
  return [...screen.getByRole("region", { name: "Hedge" }).querySelectorAll(".prompt")].map((p) => ({
    code: p.getAttribute("data-prompt"),
    text: p.textContent,
  }));
}

afterEach(cleanup);

describe("expiry-day warnings on the strip", () => {
  test("M10-04 each warning the shell raises is shown in words, in the order raised", () => {
    const shown = strip(["expiryExerciseClosed", "expiryOpeningStopped", "expiryLiquidation"]);
    expect(shown.map((p) => p.code)).toEqual([
      "expiryExerciseClosed",
      "expiryOpeningStopped",
      "expiryLiquidation",
    ]);
    // Each names its time, and none is left as its code.
    expect(shown[0]?.text).toMatch(/^3:00 pm ET: do-not-exercise/);
    expect(shown[1]?.text).toMatch(/^3:15 pm ET: no new opening orders/);
    expect(shown[2]?.text).toMatch(/^3:30 pm ET: the broker may now close/);
    for (const p of shown) expect(p.text).toBe(PROMPT_TEXT[p.code ?? ""]);
  });

  test("M10-04 before 3:00 pm the strip shows the prompts it had and no warning", () => {
    const shown = strip(["expiryRisk"]);
    expect(shown).toEqual([{ code: "expiryRisk", text: PROMPT_TEXT.expiryRisk }]);
  });

  test("M10-04 at 3:00 pm only the first warning stands, beside the other prompts", () => {
    const shown = strip(["hedgeDelta", "expiryExerciseClosed"]);
    expect(shown.map((p) => p.text)).toEqual([PROMPT_TEXT.hedgeDelta, PROMPT_TEXT.expiryExerciseClosed]);
  });
});
