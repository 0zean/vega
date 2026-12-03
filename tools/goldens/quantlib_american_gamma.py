"""Writes fixtures/quantlib/american_gamma_grid.json: QuantLib gammas of
American options on a 252-case grid, the reference for plan unit M11-02.

Needs QuantLib (`pip install QuantLib==1.44`). Like quantlib_american.py it
is not part of `cargo xtask goldens`: it is run by hand when the grid
changes, and its output is committed. Run it from the repository root:

    python tools/goldens/quantlib_american_gamma.py

The markets are quantlib_american.py's six. Each has puts and calls at 21
strikes, 80% to 120% of spot in steps of 2%, so the exercise boundary lies
at a different place between the tree's nodes from one case to the next:
that is what a gamma read off a tree swings with.

Each gamma is QuantLib's finite-difference engine's on a 4000 square grid
(50 damping steps). The script refuses to write unless the 2000 grid agrees
within 0.1% of the largest gamma in that case's market. Where the option is
exercised at once the gamma is zero.

Time is days / 365 (Actual/365 Fixed from a fixed evaluation date), rates
and yields are continuously compounded, gamma is per share per unit of
spot, and values are rounded to 10 decimal places so the file is stable.
"""

from __future__ import annotations

import json
from pathlib import Path

import QuantLib as ql

from quantlib_american import MARKETS, TODAY

OUT = Path("fixtures/quantlib/american_gamma_grid.json")
CONVERGED = 1e-3
MONEYNESS = [round(0.80 + 0.02 * i, 2) for i in range(21)]
GRIDS = (2000, 4000)


def gamma(right: str, spot, strike, rate, carry, vol, days, grid: int) -> float:
    ql.Settings.instance().evaluationDate = TODAY
    day_count = ql.Actual365Fixed()
    process = ql.BlackScholesMertonProcess(
        ql.QuoteHandle(ql.SimpleQuote(spot)),
        ql.YieldTermStructureHandle(ql.FlatForward(TODAY, carry, day_count, ql.Continuous)),
        ql.YieldTermStructureHandle(ql.FlatForward(TODAY, rate, day_count, ql.Continuous)),
        ql.BlackVolTermStructureHandle(ql.BlackConstantVol(TODAY, ql.NullCalendar(), vol, day_count)),
    )
    option = ql.VanillaOption(
        ql.PlainVanillaPayoff(ql.Option.Call if right == "call" else ql.Option.Put, strike),
        ql.AmericanExercise(TODAY, TODAY + days),
    )
    option.setPricingEngine(ql.FdBlackScholesVanillaEngine(process, grid, grid, 50))
    return option.gamma()


def main() -> None:
    cases = []
    worst = 0.0
    for spot, rate, carry, vol, days in MARKETS:
        found = []
        for m in MONEYNESS:
            strike = round(spot * m, 4)
            for right in ("call", "put"):
                coarse, fine = (gamma(right, spot, strike, rate, carry, vol, days, n) for n in GRIDS)
                found.append((right, strike, coarse, fine))
        peak = max(fine for _, _, _, fine in found)
        for right, strike, coarse, fine in found:
            case = f"{right} S={spot} K={strike} r={rate} q={carry} vol={vol} days={days}"
            drift = abs(fine - coarse) / peak
            worst = max(worst, drift)
            if drift > CONVERGED:
                raise SystemExit(f"the gamma has not converged ({drift:.2e} of the peak) on {case}")
            cases.append(
                {
                    "right": right,
                    "spot": spot,
                    "strike": strike,
                    "rate": rate,
                    "carry_yield": carry,
                    "vol": vol,
                    "days": days,
                    "gamma": round(fine, 10) + 0.0,
                    "peak": round(peak, 10),
                }
            )
    OUT.parent.mkdir(parents=True, exist_ok=True)
    document = {
        "source": (
            f"QuantLib {ql.__version__}, FdBlackScholesVanillaEngine gamma on a 4000 x 4000 grid "
            "with 50 damping steps"
        ),
        "checked_against": "the same on a 2000 x 2000 grid",
        "largest_drift_as_a_share_of_the_market_peak": float(f"{worst:.3e}"),
        "peak": "the largest gamma among the cases of the same market",
        "cases": cases,
    }
    OUT.write_text(json.dumps(document, indent=2, sort_keys=True) + "\n", encoding="utf-8", newline="\n")
    print(f"wrote {len(cases)} cases to {OUT}; drift at most {worst:.2e} of a market's peak gamma")


if __name__ == "__main__":
    main()
