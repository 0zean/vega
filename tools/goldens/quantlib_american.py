"""Writes fixtures/quantlib/american_grid.json: QuantLib values of American
options on a 60-case grid, the reference for plan unit M2-02.

Needs QuantLib (`pip install QuantLib==1.44`). Unlike generate.py it is not
part of `cargo xtask goldens`: it is run by hand when the grid changes, and
its output is committed. Run it from the repository root:

    python tools/goldens/quantlib_american.py

Each case is valued by QuantLib's finite-difference engine on 2000, 4000
and 8000 square grids (50 damping steps). Its error halves as the grid
doubles, so the recorded value is the Richardson extrapolation
2 * FD(8000) - FD(4000). The script refuses to write unless:
- the same extrapolation one grid coarser, 2 * FD(4000) - FD(2000), agrees
  within 5e-5 per 100 of spot, so the extrapolation has converged; and
- QuantLib's Leisen-Reimer tree at 4,001 steps, an independent method,
  agrees within 1e-3. It is only a coarse check: with early exercise its
  values converge slowly and jump at some step counts (an at-the-money put
  that is never exercised early is off by about 1e-3 at 8,001 and 16,001
  steps, while the finite differences match the European closed form to
  1e-7).

Time is days / 365 on both sides (Actual/365 Fixed from a fixed evaluation
date), rates and yields are continuously compounded, and values are rounded
to 10 decimal places so the file is stable.
"""

from __future__ import annotations

import json
from pathlib import Path

import QuantLib as ql

OUT = Path("fixtures/quantlib/american_grid.json")
TODAY = ql.Date(27, ql.November, 2026)
CONVERGED = 5e-5
SANE = 1e-3

# (spot, rate, carry yield, vol, days): six markets, each with puts and
# calls at five strikes, 80% to 120% of spot.
MARKETS = [
    (100.0, 0.05, 0.00, 0.20, 365),  # the textbook put
    (23.41, 0.04, 0.30, 1.00, 49),  # UVXY with a heavy borrow cost
    (100.0, 0.02, 0.05, 0.30, 182),  # dividend payer
    (100.0, 0.08, 0.02, 0.40, 730),  # long-dated, high rate
    (50.0, 0.04, 0.00, 0.80, 30),  # short-dated, high vol
    (100.0, 0.00, 0.10, 0.60, 91),  # zero rate: puts are never exercised early
]
MONEYNESS = [0.8, 0.9, 1.0, 1.1, 1.2]


def value(right: str, spot, strike, rate, carry, vol, days, engine) -> float:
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
    if isinstance(engine, int):
        option.setPricingEngine(ql.FdBlackScholesVanillaEngine(process, engine, engine, 50))
    else:
        option.setPricingEngine(ql.BinomialVanillaEngine(process, "lr", 4001))
    return option.NPV()


def main() -> None:
    cases = []
    worst = 0.0
    for spot, rate, carry, vol, days in MARKETS:
        for m in MONEYNESS:
            strike = round(spot * m, 4)
            for right in ("call", "put"):
                fd = {n: value(right, spot, strike, rate, carry, vol, days, n) for n in (2000, 4000, 8000)}
                reference = 2.0 * fd[8000] - fd[4000]
                coarser = 2.0 * fd[4000] - fd[2000]
                tree = value(right, spot, strike, rate, carry, vol, days, "lr")
                case = f"{right} S={spot} K={strike} r={rate} q={carry} vol={vol} days={days}"
                drift = abs(reference - coarser) * 100.0 / spot
                gap = abs(reference - tree) * 100.0 / spot
                worst = max(worst, drift)
                if drift > CONVERGED:
                    raise SystemExit(f"the extrapolation has not converged ({drift:.2e}) on {case}")
                if gap > SANE:
                    raise SystemExit(f"the tree disagrees by {gap:.2e} per 100 of spot on {case}")
                cases.append(
                    {
                        "right": right,
                        "spot": spot,
                        "strike": strike,
                        "rate": rate,
                        "carry_yield": carry,
                        "vol": vol,
                        "days": days,
                        "value": round(reference, 10),
                    }
                )
    OUT.parent.mkdir(parents=True, exist_ok=True)
    document = {
        "source": (
            f"QuantLib {ql.__version__}, FdBlackScholesVanillaEngine with 50 damping steps, "
            "Richardson-extrapolated: 2 * FD(8000 x 8000) - FD(4000 x 4000)"
        ),
        "checked_against": "2 * FD(4000) - FD(2000), and BinomialVanillaEngine lr 4001 steps",
        "largest_extrapolation_drift_per_100_spot": float(f"{worst:.3e}"),
        "cases": cases,
    }
    OUT.write_text(json.dumps(document, indent=2, sort_keys=True) + "\n", encoding="utf-8", newline="\n")
    print(f"wrote {len(cases)} cases to {OUT}; extrapolation drift at most {worst:.2e} per 100 of spot")


if __name__ == "__main__":
    main()
