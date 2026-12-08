"""Generates the synthetic fixtures and reference values under fixtures/.

Standard library only. Run through `cargo xtask goldens`; `cargo xtask goldens
--check` regenerates into a scratch directory and compares bytes.

Everything here is deliberately independent of the Rust code: plain closed-form
Black-Scholes, written a second time, so a test that compares the two is a real
check and not a mirror.

Determinism:
- prices in chains are decimals rounded to 6 places;
- reference values are rounded to 12 decimal places before writing, so a
  last-bit difference in a platform's math library cannot change a file;
- JSON is written with sorted keys and LF line endings.
"""

from __future__ import annotations

import argparse
import json
import math
import random
import struct
from datetime import date, timedelta
from decimal import ROUND_HALF_EVEN, Decimal
from pathlib import Path

SQRT2 = math.sqrt(2.0)
MULTIPLIER = 100
PRICE_STEP = Decimal("0.000001")


def plain_sum(values):
    """The sum of `values`, added left to right from 0.

    Python 3.12 changed the built-in sum() of floats to compensated
    (Neumaier) summation, so the same script gave different last bits, and
    a different golden, on 3.11 and 3.12. This is the plain running sum
    every earlier Python gave, the same on every version. Exact for ints,
    Fractions and Decimals."""
    result = 0
    for value in values:
        result = result + value
    return result


# --- Closed forms ---------------------------------------------------------


def norm_cdf(x: float) -> float:
    return 0.5 * (1.0 + math.erf(x / SQRT2))


def norm_pdf(x: float) -> float:
    return math.exp(-0.5 * x * x) / math.sqrt(2.0 * math.pi)


def bs_price(spot, strike, rate, carry_yield, vol, years, call):
    """Black-Scholes value with continuous rate and yield."""
    if years <= 0.0:
        return max(spot - strike, 0.0) if call else max(strike - spot, 0.0)
    forward = spot * math.exp((rate - carry_yield) * years)
    discount = math.exp(-rate * years)
    sd = vol * math.sqrt(years)
    d1 = (math.log(forward / strike) + 0.5 * sd * sd) / sd
    d2 = d1 - sd
    if call:
        return discount * (forward * norm_cdf(d1) - strike * norm_cdf(d2))
    return discount * (strike * norm_cdf(-d2) - forward * norm_cdf(-d1))


def bs_greeks(spot, strike, rate, carry_yield, vol, years, call):
    """Delta, gamma, vega per 1.00 of vol, theta per year, rho per 1.00 of rate."""
    sd = vol * math.sqrt(years)
    d1 = (math.log(spot / strike) + (rate - carry_yield + 0.5 * vol * vol) * years) / sd
    d2 = d1 - sd
    dq = math.exp(-carry_yield * years)
    dr = math.exp(-rate * years)
    gamma = dq * norm_pdf(d1) / (spot * sd)
    vega = spot * dq * norm_pdf(d1) * math.sqrt(years)
    decay = -spot * dq * norm_pdf(d1) * vol / (2.0 * math.sqrt(years))
    if call:
        delta = dq * norm_cdf(d1)
        theta = decay - rate * strike * dr * norm_cdf(d2) + carry_yield * spot * dq * norm_cdf(d1)
        rho = strike * years * dr * norm_cdf(d2)
    else:
        delta = -dq * norm_cdf(-d1)
        theta = decay + rate * strike * dr * norm_cdf(-d2) - carry_yield * spot * dq * norm_cdf(-d1)
        rho = -strike * years * dr * norm_cdf(-d2)
    return {"delta": delta, "gamma": gamma, "vega": vega, "theta": theta, "rho": rho}


def bisect(f, lo, hi):
    f_lo = f(lo)
    for _ in range(200):
        mid = 0.5 * (lo + hi)
        f_mid = f(mid)
        if f_lo * f_mid <= 0.0:
            hi = mid
        else:
            lo, f_lo = mid, f_mid
        if hi - lo < 1e-13:
            break
    return 0.5 * (lo + hi)


def roots(f, lo, hi, step=0.01):
    """Every sign change of f on [lo, hi], refined by bisection."""
    found = []
    count = int(round((hi - lo) / step))
    xs = [lo + i * step for i in range(count + 1)]
    for a, b in zip(xs, xs[1:]):
        if f(a) * f(b) < 0.0:
            found.append(bisect(f, a, b))
    return found


def minimise(f, lo, hi):
    """Golden-section search for a single interior minimum."""
    ratio = (math.sqrt(5.0) - 1.0) / 2.0
    c, d = hi - ratio * (hi - lo), lo + ratio * (hi - lo)
    for _ in range(300):
        if f(c) < f(d):
            hi = d
        else:
            lo = c
        c, d = hi - ratio * (hi - lo), lo + ratio * (hi - lo)
    x = 0.5 * (lo + hi)
    return x, f(x)


# --- Synthetic chains -----------------------------------------------------


def q6(value) -> Decimal:
    return Decimal(repr(float(value))).quantize(PRICE_STEP, rounding=ROUND_HALF_EVEN)


def occ_symbol(root: str, expiry: date, call: bool, strike: int) -> str:
    return f"{root}{expiry:%y%m%d}{'C' if call else 'P'}{strike * 1000:08d}"


def synthetic_chain(root, as_of: date, spot, rate, carry_yield, vol, expiries, strikes):
    """European Black-Scholes mids with a spread of max(0.01, 2% of mid)."""
    contracts = []
    for expiry in expiries:
        years = (expiry - as_of).days / 365.0
        for strike in strikes:
            for call in (True, False):
                mid = q6(bs_price(float(spot), float(strike), rate, carry_yield, vol, years, call))
                half = max(Decimal("0.01"), mid * Decimal("0.02"))
                bid = max(Decimal(0), mid - half).quantize(PRICE_STEP, rounding=ROUND_HALF_EVEN)
                ask = (mid + half).quantize(PRICE_STEP, rounding=ROUND_HALF_EVEN)
                contracts.append(
                    {
                        "symbol": occ_symbol(root, expiry, call, strike),
                        "model_mid": f"{mid:.6f}",
                        "bid": f"{bid:.6f}",
                        "ask": f"{ask:.6f}",
                    }
                )
    return {
        "underlying": root,
        # 16:00 America/New_York in late November is 21:00 UTC.
        "as_of": f"{as_of.isoformat()}T21:00:00Z",
        "spot": str(spot),
        "model": {
            "kind": "black_scholes_european",
            "rate": rate,
            "carry_yield": carry_yield,
            "volatility": vol,
            "day_count": "act_365_fixed",
        },
        "contracts": contracts,
    }


# --- Fixtures F1 to F4 (docs/PLAN.md, "Shared fixtures") ------------------

TEST_AS_OF = date(2026, 11, 18)
TEST_EXPIRY = date(2026, 12, 18)
TEST_SPOT, TEST_VOL = 100.0, 0.20
TEST_YEARS = (TEST_EXPIRY - TEST_AS_OF).days / 365.0

UVXY_AS_OF = date(2026, 11, 27)
UVXY_DEC = date(2026, 12, 18)
UVXY_JAN = date(2027, 1, 15)
UVXY_SPOT, UVXY_RATE, UVXY_VOL = 23.41, 0.04, 1.00
T_DEC = (UVXY_DEC - UVXY_AS_OF).days / 365.0
T_JAN = (UVXY_JAN - UVXY_AS_OF).days / 365.0
T_JAN_AT_DEC = (UVXY_JAN - UVXY_DEC).days / 365.0


def log_grid(spot, vol, years, points=301, width=3.5):
    """Evenly spaced in log price across spot * exp(+/- width * vol * sqrt(years))."""
    half = (points - 1) // 2
    step = width * vol * math.sqrt(years) / half
    return [spot * math.exp(k * step) for k in range(-half, half + 1)]


def lognormal(forward, vol, years):
    sd = vol * math.sqrt(years)

    def prob_above(level):
        return norm_cdf((math.log(forward / level) - 0.5 * sd * sd) / sd)

    def quantile_at(z):
        return forward * math.exp(-0.5 * sd * sd + z * sd)

    return prob_above, quantile_at


def position_greeks(legs, spot, rate, carry_yield, vol):
    """Legs are (quantity, strike, years, call). Units follow docs/PLAN.md."""
    total = {"delta": 0.0, "gamma": 0.0, "vega": 0.0, "theta": 0.0}
    for quantity, strike, years, call in legs:
        g = bs_greeks(spot, strike, rate, carry_yield, vol, years, call)
        for key in total:
            total[key] += quantity * g[key]
    return {
        "delta_shares": total["delta"] * MULTIPLIER,
        "gamma_shares_per_dollar": total["gamma"] * MULTIPLIER,
        "vega_dollars_per_point": total["vega"] * MULTIPLIER / 100.0,
        "theta_dollars_per_day": total["theta"] * MULTIPLIER / 365.0,
    }


def fixture_f1():
    legs = [(+1, 90.0, False), (-1, 95.0, False), (-1, 105.0, True), (+1, 110.0, True)]
    prob_above, quantile_at = lognormal(TEST_SPOT, TEST_VOL, TEST_YEARS)
    model_value = plain_sum(q * bs_price(TEST_SPOT, k, 0.0, 0.0, TEST_VOL, TEST_YEARS, c) for q, k, c in legs)
    entry_credit = 1.50
    return {
        "entry_credit_per_share": entry_credit,
        "max_profit": 150.0,
        "max_loss": -350.0,
        "breakevens": [93.5, 106.5],
        "pop_l0": prob_above(93.5) - prob_above(106.5),
        "percentile_15_87": quantile_at(-1.0),
        "percentile_50": quantile_at(0.0),
        "percentile_84_13": quantile_at(1.0),
        "model_credit_per_share": -model_value,
        "pnl_today_at_spot": (entry_credit + model_value) * MULTIPLIER,
        "greeks": position_greeks(
            [(q, k, TEST_YEARS, c) for q, k, c in legs], TEST_SPOT, 0.0, 0.0, TEST_VOL
        ),
    }


def fixture_f2():
    prob_above, _ = lognormal(TEST_SPOT, TEST_VOL, TEST_YEARS)
    model_debit = bs_price(TEST_SPOT, 100.0, 0.0, 0.0, TEST_VOL, TEST_YEARS, True) + bs_price(
        TEST_SPOT, 100.0, 0.0, 0.0, TEST_VOL, TEST_YEARS, False
    )
    entry_debit = 8.0
    spots = log_grid(TEST_SPOT, TEST_VOL, TEST_YEARS)
    curves = {"spots": spots}
    for days in (0, 15, 29, 30):
        horizon = TEST_AS_OF + timedelta(days=days)
        years = (TEST_EXPIRY - horizon).days / 365.0
        curves[f"pnl_day_{days}"] = [
            (
                bs_price(s, 100.0, 0.0, 0.0, TEST_VOL, years, True)
                + bs_price(s, 100.0, 0.0, 0.0, TEST_VOL, years, False)
                - entry_debit
            )
            * MULTIPLIER
            for s in spots
        ]
    return {
        "entry_debit_per_share": entry_debit,
        "curves": curves,
        "max_loss": -800.0,
        "breakevens": [92.0, 108.0],
        "pop_l0": (1.0 - prob_above(92.0)) + prob_above(108.0),
        "model_debit_per_share": model_debit,
    }


def fixture_f3():
    forward_dec = UVXY_SPOT * math.exp(UVXY_RATE * T_DEC)
    forward_jan = UVXY_SPOT * math.exp(UVXY_RATE * T_JAN)
    _, quantile_at = lognormal(forward_dec, UVXY_VOL, T_DEC)

    def call(strike):
        return bs_price(UVXY_SPOT, strike, UVXY_RATE, 0.0, UVXY_VOL, T_DEC, True)

    def put(strike):
        return bs_price(UVXY_SPOT, strike, UVXY_RATE, 0.0, UVXY_VOL, T_DEC, False)

    straddle = call(23.0) + put(23.0)
    strangle_1 = call(24.0) + put(22.0)
    strangle_2 = call(25.0) + put(21.0)
    return {
        "forward_dec": forward_dec,
        "forward_jan": forward_jan,
        "atm_strike_dec": 23.0,
        "atm_straddle": straddle,
        "strangle_1": strangle_1,
        "strangle_2": strangle_2,
        "expected_move": 0.6 * straddle + 0.3 * strangle_1 + 0.1 * strangle_2,
        "percentile_15_87": quantile_at(-1.0),
        "percentile_84_13": quantile_at(1.0),
    }


def fixture_f4():
    spot, rate, vol = UVXY_SPOT, UVXY_RATE, UVXY_VOL
    call_dec_25 = bs_price(spot, 25.0, rate, 0.0, vol, T_DEC, True)
    call_jan_30 = bs_price(spot, 30.0, rate, 0.0, vol, T_JAN, True)
    debit = (3.0 * call_jan_30 - 2.0 * call_dec_25) * MULTIPLIER

    def at_front_expiry(s, v=vol):
        longs = 3.0 * MULTIPLIER * bs_price(s, 30.0, rate, 0.0, v, T_JAN_AT_DEC, True)
        shorts = 2.0 * MULTIPLIER * max(s - 25.0, 0.0)
        return longs - shorts - debit

    def today(s):
        longs = 3.0 * bs_price(s, 30.0, rate, 0.0, vol, T_JAN, True)
        shorts = 2.0 * bs_price(s, 25.0, rate, 0.0, vol, T_DEC, True)
        return (longs - shorts) * MULTIPLIER - debit

    spots = [15.0, 20.0, 23.41, 25.0, 30.0, 33.0, 40.0, 50.0]
    scenarios = {"vol_1_00": 1.00, "vol_0_85": 0.85, "vol_1_15": 1.15}

    table = {}
    breakevens = {}
    valleys = {}
    for name, v in scenarios.items():
        table[name] = [at_front_expiry(s, v) for s in spots]
        breakevens[name] = roots(lambda s, v=v: at_front_expiry(s, v), 5.0, 100.0)
        where, depth = minimise(lambda s, v=v: at_front_expiry(s, v), 25.0, 60.0)
        valleys[name] = {"spot": where, "pnl": depth}

    forward_dec = spot * math.exp(rate * T_DEC)
    prob_above, _ = lognormal(forward_dec, vol, T_DEC)
    b1, b2, b3 = breakevens["vol_1_00"]

    g_dec = bs_greeks(spot, 25.0, rate, 0.0, vol, T_DEC, True)
    g_jan = bs_greeks(spot, 30.0, rate, 0.0, vol, T_JAN, True)
    vega_dec = -2.0 * g_dec["vega"]
    vega_jan = 3.0 * g_jan["vega"]
    days_dec = (UVXY_DEC - UVXY_AS_OF).days
    days_jan = (UVXY_JAN - UVXY_AS_OF).days

    return {
        "entry_dec_25_call": call_dec_25,
        "entry_jan_30_call": call_jan_30,
        "net_debit": debit,
        "spots": spots,
        "pnl_at_front_expiry": table,
        "breakevens": breakevens,
        "valley": valleys,
        "local_peak_at_25": at_front_expiry(25.0),
        "pnl_as_spot_goes_to_zero": -debit,
        "max_loss_base": valleys["vol_1_00"]["pnl"],
        "max_loss_low": min(valleys["vol_0_85"]["pnl"], -debit),
        "max_loss_high": min(valleys["vol_1_15"]["pnl"], -debit),
        "pop_l0_at_front_expiry": (prob_above(b1) - prob_above(b2)) + prob_above(b3),
        "pnl_today": {"spots": [23.41, 30.0, 40.0], "values": [today(23.41), today(30.0), today(40.0)]},
        "greeks_today": {
            "delta_shares": (3.0 * g_jan["delta"] - 2.0 * g_dec["delta"]) * MULTIPLIER,
            "gamma_shares_per_dollar": (3.0 * g_jan["gamma"] - 2.0 * g_dec["gamma"]) * MULTIPLIER,
            "theta_dollars_per_day": (3.0 * g_jan["theta"] - 2.0 * g_dec["theta"]) * MULTIPLIER / 365.0,
            "vega_dollars_per_point_dec": vega_dec,
            "vega_dollars_per_point_jan": vega_jan,
            "vega_dollars_per_point_net": vega_dec + vega_jan,
            "tenor_weighted_vega": vega_dec * math.sqrt(30.0 / days_dec)
            + vega_jan * math.sqrt(30.0 / days_jan),
        },
    }


def constant_maturity():
    """M1-09 check 2: 30-day IV from Dec (21 days, 1.00) and Jan (49 days,
    0.80), linear in total variance against time."""
    (d1, v1), (d2, v2), target = (21, 1.00), (49, 0.80), 30
    w1, w2 = v1 * v1 * d1 / 365.0, v2 * v2 * d2 / 365.0
    w = w1 + (target - d1) / (d2 - d1) * (w2 - w1)
    return {"cm30_dec_1_00_jan_0_80": math.sqrt(w / (target / 365.0))}


def quote_mid(spot, strike, rate, carry_yield, vol, years, call) -> Decimal:
    """The mid of a quote as synthetic_chain writes it: (bid + ask) / 2."""
    mid = q6(bs_price(spot, strike, rate, carry_yield, vol, years, call))
    half = max(Decimal("0.01"), mid * Decimal("0.02"))
    bid = max(Decimal(0), mid - half).quantize(PRICE_STEP, rounding=ROUND_HALF_EVEN)
    ask = (mid + half).quantize(PRICE_STEP, rounding=ROUND_HALF_EVEN)
    return (bid + ask) / 2


def arbitrage_repair():
    """M2-05 check 3: F3's Dec 30 call mid raised by 0.20 breaks only the
    butterfly 29/30/31. Lowering that call alone mends it at half the cost
    of raising its neighbours, so the least total absolute adjustment is
    the bumped mid less the neighbours' average."""
    dec = lambda strike: quote_mid(UVXY_SPOT, strike, UVXY_RATE, 0.0, UVXY_VOL, T_DEC, True)
    bumped = dec(30.0) + Decimal("0.20")
    return {"dec30_bump_0_20_optimum": float(bumped - (dec(29.0) + dec(31.0)) / 2)}


def essvi_total_variance(theta, rho, psi, k):
    """eSSVI total implied variance at log-moneyness k."""
    root = math.sqrt((psi * k + rho * theta) ** 2 + theta * theta * (1.0 - rho * rho))
    return 0.5 * (theta + rho * psi * k + root)


def essvi_noisy():
    """M2-06 check 3: two eSSVI slices quoted with a band one vol point
    either side of the true vol, and a mid drawn uniformly from the inner
    80% of the band (a seeded Mersenne Twister, so the file is the same
    everywhere). `rmse_threshold` is h / sqrt(3), the root mean square of a
    draw spread uniformly over the whole band: a fit must leave errors no
    larger than quotes scattered at random across their bands would.
    `rmse_true`, the true parameters' error against the mids, is kept for
    reference. The anchored fit cannot always reach it: it is pinned to the
    noisy at-the-money quote, and only then is θ let move inside that
    quote's band."""
    rng = random.Random(20261128)
    half = 0.01
    slices = []
    for years, theta, rho, psi in ((0.1, 0.04, -0.4, 0.15), (0.3, 0.10, -0.35, 0.24)):
        quotes = []
        errors = []
        for i in range(-12, 13):
            k = 0.05 * i
            vol = math.sqrt(essvi_total_variance(theta, rho, psi, k) / years)
            mid = vol + rng.uniform(-0.8 * half, 0.8 * half)
            quotes.append({"k": k, "bid": vol - half, "ask": vol + half, "mid": mid, "true": vol})
            errors.append((mid - vol) ** 2)
        slices.append(
            {
                "years": years,
                "true": {"theta": theta, "rho": rho, "psi": psi},
                "quotes": quotes,
                "rmse_true": math.sqrt(plain_sum(errors) / len(errors)),
            }
        )
    return {"half_width": half, "rmse_threshold": half / math.sqrt(3.0), "slices": slices}


# M3-05 check 1: forty days of daily realised variance, in percent squared
# (1.00 is a 1% day), written by hand with a calm spell, a shock and its
# decay.
HAR_HAND_RV = [
    "0.82", "0.91", "0.77", "0.85", "1.02", "0.96", "0.88", "0.79", "0.83", "0.90",
    "0.87", "0.95", "1.10", "0.99", "0.92", "0.86", "0.81", "0.84", "0.93", "0.89",
    "0.85", "0.80", "2.85", "2.20", "1.75", "1.62", "1.40", "1.31", "1.18", "1.25",
    "1.09", "1.02", "0.97", "1.06", "0.94", "0.90", "0.98", "0.88", "0.86", "0.91",
]


def har_hand():
    """M3-05 check 1: the HAR regression on HAR_HAND_RV, solved exactly.

    For each day t from 21 to n - 2 the regressors are 1, rv[t], the mean of
    rv[t-4..t] and the mean of rv[t-21..t], and the target is rv[t+1]. The
    normal equations are solved in exact rational arithmetic, so the
    coefficients are the least-squares solution to the last bit of a double
    and owe nothing to the Rust solver's method."""
    from fractions import Fraction

    rv = [Fraction(Decimal(v)) for v in HAR_HAND_RV]
    rows, targets = [], []
    for t in range(21, len(rv) - 1):
        week = plain_sum(rv[t - 4 : t + 1]) / 5
        month = plain_sum(rv[t - 21 : t + 1]) / 22
        rows.append([Fraction(1), rv[t], week, month])
        targets.append(rv[t + 1])
    n = 4
    a = [[plain_sum(r[i] * r[j] for r in rows) for j in range(n)] for i in range(n)]
    b = [plain_sum(r[i] * y for r, y in zip(rows, targets)) for i in range(n)]
    # Gauss-Jordan on exact fractions.
    for col in range(n):
        pivot = next(r for r in range(col, n) if a[r][col] != 0)
        a[col], a[pivot] = a[pivot], a[col]
        b[col], b[pivot] = b[pivot], b[col]
        for r in range(n):
            if r != col and a[r][col] != 0:
                f = a[r][col] / a[col][col]
                a[r] = [x - f * y for x, y in zip(a[r], a[col])]
                b[r] -= f * b[col]
    beta = [float(b[i] / a[i][i]) for i in range(n)]
    return {
        "rv": [float(Decimal(v)) for v in HAR_HAND_RV],
        "intercept": beta[0],
        "daily": beta[1],
        "weekly": beta[2],
        "monthly": beta[3],
    }


# --- M3-06: filtered historical simulation ------------------------------

MASK64 = (1 << 64) - 1


def splitmix64(state):
    state = (state + 0x9E3779B97F4A7C15) & MASK64
    z = state
    z = ((z ^ (z >> 30)) * 0xBF58476D1CE4E5B9) & MASK64
    z = ((z ^ (z >> 27)) * 0x94D049BB133111EB) & MASK64
    return state, z ^ (z >> 31)


def rotl(x, k):
    return ((x << k) | (x >> (64 - k))) & MASK64


class Xoshiro:
    """xoshiro256++ seeded by SplitMix64, as `vega_quant::paths` seeds a
    stream: the stream index is mixed through SplitMix64 and xored into the
    seed, then four SplitMix64 outputs are the state."""

    def __init__(self, seed, index):
        _, mixed = splitmix64(index)
        state = seed ^ mixed
        self.s = []
        for _ in range(4):
            state, out = splitmix64(state)
            self.s.append(out)

    def next(self):
        s = self.s
        result = (rotl((s[0] + s[3]) & MASK64, 23) + s[0]) & MASK64
        t = (s[1] << 17) & MASK64
        s[2] ^= s[0]
        s[3] ^= s[1]
        s[1] ^= s[2]
        s[0] ^= s[3]
        s[2] ^= t
        s[3] = rotl(s[3], 45)
        return result

    def index(self, n):
        return (self.next() * n) >> 64


def float_bits(x):
    return struct.unpack("<Q", struct.pack("<d", x))[0]


def fhs_bootstrap():
    """M3-06 check 1: L2's bootstrap simulation replayed independently.

    Only integer arithmetic and IEEE +, -, *, / and sqrt are used, each in
    the Rust code's order, so every value is the exact double the Rust code
    must produce; they are written as bit patterns, which rounding to 12
    decimals would destroy. Inputs: 41 skewed raw residuals, standardised
    to mean 0 and variance 1 (divisor n), a HAR model and the month of
    variance proxies the simulation starts from.

    As of M11-04 this is the simulation with variance feedback. Day k of
    path i has the variance v the model forecasts from the path's last 22
    proxies (intercept + daily * newest + weekly * mean of the last 5 +
    monthly * mean of all 22, floored at zero), and adds
    drift / 252 + sqrt(v) * z[j], with j the high word of stream i's next
    64 bits times the number of residuals; the square of sqrt(v) * z[j] is
    then the newest proxy and the oldest is dropped. `drift` is the mean
    log return per year."""
    raw = []
    for i in range(41):
        t = ((i * 17) % 41) / 8.0 - 2.5
        raw.append(t + 0.15 * t * t - 0.04 * t * t * t)
    model = [2e-5, 0.35, 0.30, 0.25]
    recent = [1e-4 * (1.0 + 0.04 * ((i * 7) % 22 - 10)) for i in range(22)]
    steps = 10
    spot, drift, seed, paths = 100.0, -0.35, 20261129, 4000
    percents = [1, 5, 25, 50, 75, 95, 99]

    n = float(len(raw))
    total = 0.0
    for v in raw:
        total += v
    mean = total / n
    centred = [v - mean for v in raw]
    squares = 0.0
    for d in centred:
        squares += d * d
    sd = math.sqrt(squares / n)
    z = [d / sd for d in centred]

    def average(values):
        total = 0.0
        for v in values:
            total += v
        return total / float(len(values))

    intercept, daily, weekly, monthly = model
    daily_drift = drift / 252.0
    terminal = []
    for i in range(paths):
        stream = Xoshiro(seed, i)
        window = list(recent)
        cumulative = 0.0
        for _ in range(steps):
            forecast = (
                intercept
                + daily * window[-1]
                + weekly * average(window[-5:])
                + monthly * average(window)
            )
            variance = forecast if forecast > 0.0 else 0.0
            shock = math.sqrt(variance) * z[stream.index(len(z))]
            cumulative += daily_drift + shock
            window = window[1:] + [shock * shock]
        terminal.append(cumulative)
    ordered = sorted(terminal)
    quantiles = []
    for percent in percents:
        k = math.ceil(percent / 100.0 * paths)
        quantiles.append(ordered[min(max(k, 1), paths) - 1])
    return {
        "raw_residuals": [float_bits(v) for v in raw],
        "model": [float_bits(v) for v in model],
        "recent": [float_bits(v) for v in recent],
        "days": steps,
        "spot": spot,
        "drift": float_bits(drift),
        "seed": seed,
        "paths": paths,
        "percents": percents,
        "first_paths": [float_bits(v) for v in terminal[:3]],
        "log_quantiles": [float_bits(v) for v in quantiles],
    }


# --- M3-08: path statistics by quadrature -------------------------------


def probability_quadrature(forward, vol, years, pnl, points=200_000, level=0.95):
    """Expected value and CVaR of `pnl` at a lognormal terminal price.

    Midpoints of `points` equal-probability cells, each mapped to its
    price through the normal quantile: their mean is the expected value,
    and sorting their P&L gives its quantile function on the same cells,
    so the mean of the worst (1 - level) share is CVaR. Both are accurate
    to well under a cent here."""
    from statistics import NormalDist

    unit = NormalDist()
    sd = vol * math.sqrt(years)
    values = []
    for i in range(points):
        z = unit.inv_cdf((i + 0.5) / points)
        values.append(pnl(forward * math.exp(-0.5 * sd * sd + z * sd)))
    ev = math.fsum(values) / points
    values.sort()
    k = round((1.0 - level) * points)
    return {"ev": ev, "cvar_95": math.fsum(values[:k]) / k}


def path_statistics():
    """M3-08 checks 3 and 4: F2 at expiry and F4 at its front expiry, under
    L0 with the fixtures' stated market."""
    f2 = probability_quadrature(
        TEST_SPOT, TEST_VOL, TEST_YEARS, lambda s: (abs(s - 100.0) - 8.0) * MULTIPLIER
    )
    spot, rate, vol = UVXY_SPOT, UVXY_RATE, UVXY_VOL
    debit = (
        3.0 * bs_price(spot, 30.0, rate, 0.0, vol, T_JAN, True)
        - 2.0 * bs_price(spot, 25.0, rate, 0.0, vol, T_DEC, True)
    ) * MULTIPLIER

    def f4_pnl(s):
        longs = 3.0 * MULTIPLIER * bs_price(s, 30.0, rate, 0.0, vol, T_JAN_AT_DEC, True)
        return longs - 2.0 * MULTIPLIER * max(s - 25.0, 0.0) - debit

    f4 = probability_quadrature(spot * math.exp(rate * T_DEC), vol, T_DEC, f4_pnl)
    return {"f2_at_expiry": f2, "f4_at_front_expiry": f4}


# --- M10-01: F1's path statistics under L0 ------------------------------


def touch_closed_form(spot, barrier, drift, vol, years):
    """P(a GBM price trades through `barrier` within `years`), by the
    reflection principle on the log price, whose drift is the price's less
    half the variance. A barrier above spot is touched from below."""
    nu = drift - 0.5 * vol * vol
    b = math.log(barrier / spot)
    sd = vol * math.sqrt(years)
    side = 1.0 if b >= 0.0 else -1.0
    return norm_cdf(side * (-b + nu * years) / sd) + math.exp(2.0 * nu * b / (vol * vol)) * norm_cdf(
        side * (-b - nu * years) / sd
    )


def f1_path_statistics():
    """M10-01 checks 1 and 5: F1 at its 1.50 credit under L0. The worst 5%
    of outcomes all end beyond a long strike, so CVaR is the max loss."""

    def pnl(s):
        puts = max(90.0 - s, 0.0) - max(95.0 - s, 0.0)
        calls = max(s - 110.0, 0.0) - max(s - 105.0, 0.0)
        return (1.50 + puts + calls) * MULTIPLIER

    stats = probability_quadrature(TEST_SPOT, TEST_VOL, TEST_YEARS, pnl)
    return {
        "f1": {
            **stats,
            "touch_95": touch_closed_form(TEST_SPOT, 95.0, 0.0, TEST_VOL, TEST_YEARS),
            "touch_105": touch_closed_form(TEST_SPOT, 105.0, 0.0, TEST_VOL, TEST_YEARS),
            # M3-08's anchor, 0.091948, from the same formula.
            "touch_110": touch_closed_form(TEST_SPOT, 110.0, 0.0, TEST_VOL, TEST_YEARS),
        }
    }


# --- M3-09: P50 in comparable mode --------------------------------------


class Normals:
    """Box-Muller normals from one `Xoshiro` stream, as `vega_quant::paths`:
    uniforms on (0, 1] from 53 bits, the cosine draw first and the sine one
    kept for the next call."""

    def __init__(self, seed, index):
        self.rng = Xoshiro(seed, index)
        self.spare = None

    def uniform(self):
        return ((self.rng.next() >> 11) + 1) * (1.0 / (1 << 53))

    def next(self):
        if self.spare is not None:
            z, self.spare = self.spare, None
            return z
        radius = math.sqrt(-2.0 * math.log(self.uniform()))
        angle = 2.0 * math.pi * self.uniform()
        self.spare = radius * math.sin(angle)
        return radius * math.cos(angle)


class LegGrid:
    """An M3-07 grid with the standard spec: 201 spot and 9 vol nodes, even
    in their logs, every day left from `days` down to 1, cubic Lagrange on
    the four nearest nodes along spot and vol."""

    def __init__(self, call, strike, days, spot, vol, rate):
        vol_high = 1.5 * vol
        half_width = 3.0 * vol_high * math.sqrt(days / 365.0)
        self.spot_axis = self.axis(spot * math.exp(-half_width), spot * math.exp(half_width), 201)
        self.vol_axis = self.axis(vol / 1.5, vol_high, 9)
        self.call, self.strike, self.days = call, strike, days
        spots = [self.node(self.spot_axis, i) for i in range(201)]
        vols = [self.node(self.vol_axis, j) for j in range(9)]
        self.values = {}
        for left in range(1, days + 1):
            years = left / 365.0
            for j, v in enumerate(vols):
                self.values[(left, j)] = [
                    bs_price(x, strike, rate, 0.0, v, years, call) for x in spots
                ]

    @staticmethod
    def axis(low, high, points):
        start = math.log(low)
        return (start, (math.log(high) - start) / (points - 1), points)

    @staticmethod
    def node(axis, i):
        start, step, _ = axis
        return math.exp(start + i * step)

    @staticmethod
    def stencil(axis, x):
        start, step, points = axis
        position = min(max((math.log(x) - start) / step, 0.0), points - 1.0)
        first = min(max(math.floor(position) - 1, 0), points - 4)
        t = position - first
        return first, [
            -(t - 1.0) * (t - 2.0) * (t - 3.0) / 6.0,
            t * (t - 2.0) * (t - 3.0) / 2.0,
            -t * (t - 1.0) * (t - 3.0) / 2.0,
            t * (t - 1.0) * (t - 2.0) / 6.0,
        ]

    def value(self, spot, left, vol):
        if left == 0:
            return max(spot - self.strike, 0.0) if self.call else max(self.strike - spot, 0.0)
        i0, wx = self.stencil(self.spot_axis, spot)
        j0, wv = self.stencil(self.vol_axis, vol)
        total = 0.0
        for dj, w_vol in enumerate(wv):
            row = self.values[(left, j0 + dj)]
            total += w_vol * plain_sum(w * row[i0 + k] for k, w in enumerate(wx))
        return total


def p50_short_put_spread():
    """M3-09 check 1: comparable-mode P50 for the short put spread fixture,
    -1 TEST Dec 95 put and +1 Dec 90 put at a 0.50 credit, on F1's market
    (spot 100, r = 0, vol 0.20, 30 days), replayed independently.

    Each path is GBM stepped once per calendar day from its own normal
    stream; at each close the position is valued through the legs' grids at
    the entry vol, and the path counts once its P&L reaches half the max
    profit, $25. Hits and the median day are integers, so platform
    differences in the last bit of a price cannot reach them."""
    spot, vol, rate, days, seed, paths = 100.0, 0.20, 0.0, 30, 20261129, 4000
    credit = 0.50 * MULTIPLIER
    legs = [(-1.0, LegGrid(False, 95.0, days, spot, vol, rate)), (1.0, LegGrid(False, 90.0, days, spot, vol, rate))]
    target = 0.5 * credit
    dt = (days / 365.0) / days
    hit_days = []
    for i in range(paths):
        normals = Normals(seed, i)
        x = spot
        for day in range(1, days + 1):
            x = x * math.exp((rate - 0.5 * vol * vol) * dt + vol * math.sqrt(dt) * normals.next())
            value = 0.0
            for quantity, grid in legs:
                value += quantity * MULTIPLIER * grid.value(x, days - day, vol)
            if value + credit >= target:
                hit_days.append(day)
                break
    hit_days.sort()
    return {
        "seed": seed,
        "paths": paths,
        "hits": len(hit_days),
        "p50": len(hit_days) / paths,
        "median_days": hit_days[(len(hit_days) + 1) // 2 - 1],
    }


def managed_iron_condor():
    """M10-08 check 4: F1, the iron condor entered at a 1.50 credit, managed
    to a $75 target and a -$150 loss limit on TEST's market (spot 100,
    r = 0, vol 0.20, 30 days).

    An independent replay: GBM stepped once per calendar day on streams of
    its own seed, each leg valued at every close by Black-Scholes itself,
    not through the engine's price grids. A path ends at the first close
    whose P&L is at or above the target (a hit) or at or below the limit (a
    stop); the horizon ends the rest. The engine's figure is on other paths,
    so the two agree within their standard errors, not to the digit."""
    spot, vol, rate, days, seed, paths = TEST_SPOT, TEST_VOL, 0.0, 30, 20261208, 10_000
    legs = [(+1, 90.0, False), (-1, 95.0, False), (-1, 105.0, True), (+1, 110.0, True)]
    credit = 1.50 * MULTIPLIER
    target, limit = 75.0, -150.0
    dt = 1.0 / 365.0
    hit_days, stopped = [], 0
    for i in range(paths):
        normals = Normals(seed, i)
        x = spot
        for day in range(1, days + 1):
            x = x * math.exp((rate - 0.5 * vol * vol) * dt + vol * math.sqrt(dt) * normals.next())
            left = (days - day) / 365.0
            value = 0.0
            for quantity, strike, call in legs:
                if left > 0.0:
                    price = bs_price(x, strike, rate, 0.0, vol, left, call)
                else:
                    price = max(x - strike, 0.0) if call else max(strike - x, 0.0)
                value += quantity * MULTIPLIER * price
            pnl = value + credit
            if pnl >= target:
                hit_days.append(day)
                break
            if pnl <= limit:
                stopped += 1
                break
    hit_days.sort()
    p = len(hit_days) / paths
    return {
        "seed": seed,
        "paths": paths,
        "target": target,
        "limit": limit,
        "hits": len(hit_days),
        "stopped": stopped,
        "probability": p,
        "error": math.sqrt(p * (1.0 - p) / paths),
        "median_days": hit_days[(len(hit_days) + 1) // 2 - 1],
    }


def scenario_grid_f4():
    """M5-01 check 2: F4 valued today across spot -20% to +20% in 5% steps
    and IV shocks of -15, 0 and +15 points at the 30-day tenor, each leg's
    vol moved by the shock times sqrt(30 / its days to expiry)."""
    spot, rate, vol = UVXY_SPOT, UVXY_RATE, UVXY_VOL
    days_dec = (UVXY_DEC - UVXY_AS_OF).days
    days_jan = (UVXY_JAN - UVXY_AS_OF).days
    moves = [i / 20.0 for i in range(-4, 5)]
    shocks = [-0.15, 0.0, 0.15]
    spots = [spot * (1.0 + m) for m in moves]

    def value(s, shock):
        v_dec = vol + shock * math.sqrt(30.0 / days_dec)
        v_jan = vol + shock * math.sqrt(30.0 / days_jan)
        longs = 3.0 * bs_price(s, 30.0, rate, 0.0, v_jan, T_JAN, True)
        shorts = 2.0 * bs_price(s, 25.0, rate, 0.0, v_dec, T_DEC, True)
        return (longs - shorts) * MULTIPLIER

    return {
        "spot_moves": moves,
        "iv_shocks": shocks,
        "spots": spots,
        "values": {
            name: [value(s, shock) for s in spots]
            for name, shock in zip(["iv_minus_15", "iv_0", "iv_plus_15"], shocks)
        },
        "current": value(spot, 0.0),
    }


def adjustments_f4():
    """M5-04 checks 1, 3 and 5: the adjustment candidates for F4 on F3,
    costed at mid +/- 0.5 half-spread (shares around spot with a $0.01
    half-spread), and ranked by CVaR removed per dollar of friction.

    Adjusted delta is M5-02's with c = 0.02 per $ scaled by tenor. Risk is
    each resulting position's P&L from its model value today to the Dec
    expiry, over lognormal terminal prices: path i's draw is the first
    normal of stream i under the seed. CVaR is the mean of the worst
    ceil((1 - 0.95) n) outcomes."""
    spot, rate, vol = UVXY_SPOT, UVXY_RATE, UVXY_VOL
    chain = synthetic_chain(
        "UVXY", UVXY_AS_OF, Decimal("23.41"), UVXY_RATE, 0.0, UVXY_VOL, [UVXY_DEC, UVXY_JAN], range(10, 51)
    )
    quotes = {c["symbol"]: (Decimal(c["bid"]), Decimal(c["ask"])) for c in chain["contracts"]}
    dec, jan = UVXY_DEC, UVXY_JAN
    expiry_years = {dec: T_DEC, jan: T_JAN}
    sym = lambda expiry, strike: occ_symbol("UVXY", expiry, True, strike)

    # Adjusted delta: Black-Scholes plus each expiry's vega times c scaled.
    g_dec = bs_greeks(spot, 25.0, rate, 0.0, vol, T_DEC, True)
    g_jan = bs_greeks(spot, 30.0, rate, 0.0, vol, T_JAN, True)
    delta = (3.0 * g_jan["delta"] - 2.0 * g_dec["delta"]) * MULTIPLIER
    vega_dec, vega_jan = -2.0 * g_dec["vega"], 3.0 * g_jan["vega"]
    c = 0.02
    adjusted = delta + 100.0 * c * (
        vega_dec * math.sqrt(30.0 / (dec - UVXY_AS_OF).days)
        + vega_jan * math.sqrt(30.0 / (jan - UVXY_AS_OF).days)
    )
    shares = -round(adjusted)

    # Positions are {instrument: quantity}; an option is (expiry, strike).
    position = {(dec, 25): -2, (jan, 30): 3}
    candidates = [
        ("shares", {"UVXY": shares}),
        ("roll_down", {(dec, 25): 2, (dec, 24): -2}),
        ("roll_up", {(dec, 25): 2, (dec, 26): -2}),
        ("add_long", {(jan, 30): 1}),
        ("remove_long", {(jan, 30): -1}),
        ("close_half", {(dec, 25): 1, (jan, 30): -1}),
        ("close_all", {(dec, 25): 2, (jan, 30): -3}),
    ]

    fill, share_half = Decimal("0.5"), Decimal("0.01")

    def cost(trades):
        cash = at_mid = Decimal(0)
        for instrument, n in trades.items():
            if instrument == "UVXY":
                mid, half, size = Decimal("23.41"), share_half, Decimal(n)
            else:
                bid, ask = quotes[sym(*instrument)]
                mid, half, size = (bid + ask) / 2, (ask - bid) / 2, Decimal(n) * MULTIPLIER
            price = mid + fill * half if n > 0 else mid - fill * half
            cash += size * price
            at_mid += size * mid
        return cash, cash - at_mid

    def after(trades):
        result = dict(position)
        for instrument, n in trades.items():
            result[instrument] = result.get(instrument, 0) + n
        return {k: v for k, v in result.items() if v != 0}

    def value(holding, s, horizon):
        total = 0.0
        for instrument, n in holding.items():
            if instrument == "UVXY":
                total += n * s
                continue
            expiry, strike = instrument
            if horizon:
                left = (expiry - dec).days / 365.0
                worth = max(s - strike, 0.0) if left == 0 else bs_price(s, strike, rate, 0.0, vol, left, True)
            else:
                worth = bs_price(s, strike, rate, 0.0, vol, expiry_years[expiry], True)
            total += n * MULTIPLIER * worth
        return total

    seed, paths, level = 20261130, 20000, 0.95
    drift, scale = (rate - 0.5 * vol * vol) * T_DEC, vol * math.sqrt(T_DEC)
    terminals = [spot * math.exp(drift + scale * Normals(seed, i).next()) for i in range(paths)]

    def risk(holding):
        if not holding:
            return 0.0, 0.0
        now = value(holding, spot, False)
        pnl = [value(holding, s, True) - now for s in terminals]
        mean = plain_sum(pnl) / len(pnl)
        variance = plain_sum((x - mean) ** 2 for x in pnl) / len(pnl)
        k = min(max(math.ceil((1.0 - level) * len(pnl)), 1), len(pnl))
        tail = sorted(pnl)[:k]
        return plain_sum(tail) / k, variance

    before, _ = risk(position)
    rows = []
    for kind, trades in candidates:
        cash, friction = cost(trades)
        cvar, variance = risk(after(trades))
        reduction = cvar - before
        rows.append(
            {
                "kind": kind,
                "trades": [[k if k == "UVXY" else sym(*k), n] for k, n in trades.items()],
                "cash": str(cash.normalize()),
                "friction": str(friction.normalize()),
                "cvar": cvar,
                "variance": variance,
                "per_dollar": reduction / float(friction),
            }
        )
    ranked = sorted(range(len(rows)), key=lambda i: -rows[i]["per_dollar"])
    return {
        "adjusted_delta": adjusted,
        "seed": seed,
        "paths": paths,
        "level": level,
        "cvar_before": before,
        "candidates": rows,
        "ranking": [rows[i]["kind"] for i in ranked],
    }


# --- M6-04: journal calibration ------------------------------------------

# Thirty closed trades as (POP shown at entry, closed with a profit), written
# by hand to spread across seven bins, with a bin edge (0.70) and 1.00.
JOURNAL = [
    ("0.62", True), ("0.71", True), ("0.55", False), ("0.83", True), ("0.68", False),
    ("0.74", True), ("0.41", False), ("0.66", True), ("0.90", True), ("0.58", True),
    ("0.77", False), ("0.35", False), ("0.81", True), ("0.69", True), ("0.52", False),
    ("0.70", True), ("0.63", False), ("0.86", True), ("0.47", True), ("0.75", True),
    ("0.60", False), ("0.92", True), ("0.57", False), ("0.79", True), ("0.44", False),
    ("1.00", True), ("0.65", True), ("0.73", False), ("0.88", True), ("0.54", True),
]


def journal_calibration():
    """M6-04 check 2: the Brier score and calibration rows of JOURNAL, in
    exact rational arithmetic. Bins have width 0.1, the last including 1."""
    from fractions import Fraction

    entries = [(Fraction(Decimal(p)), won) for p, won in JOURNAL]
    brier = plain_sum((p - (1 if won else 0)) ** 2 for p, won in entries) / len(entries)
    bins = {}
    for p, won in entries:
        bins.setdefault(min(int(p * 10), 9), []).append((p, won))
    rows = [
        {
            "predicted": float(plain_sum(p for p, _ in group) / len(group)),
            "realised": float(Fraction(plain_sum(1 for _, won in group if won), len(group))),
            "count": len(group),
        }
        for _, group in sorted(bins.items())
    ]
    return {
        "entries": [{"pop": float(Decimal(p)), "won": won} for p, won in JOURNAL],
        "brier": float(brier),
        "rows": rows,
    }


# --- M6-06: L4 fitted to seeded synthetic data ---------------------------

ETP_TRUE = {
    "spot": 50.0,
    "decay": -1.5,
    "vol": 0.85,
    "reversion": 6.0,
    "jump_rate": 8.0,
    "jump_mean": 0.20,
}
ETP_DAYS = 5040
ETP_SEED = 606
# Four times the RMS error of the Rust fit over 40 seeded 20-year series of
# this model (measured 2026-11-30): absolute for decay, relative otherwise.
ETP_TOLERANCE = {
    "decay": 0.04,
    "vol": 0.06,
    "reversion": 0.65,
    "jump_rate": 0.65,
    "jump_mean": 0.60,
}


def etp_synthetic():
    """M6-06 check 4: twenty years of daily log prices from L4, simulated
    here, independently of the Rust simulator. The log price is a decaying
    trend plus a deviation y that reverts at rate kappa, with exponential
    upward jumps arriving at rate lambda, compensated so the mean log
    return is decay per year. Each day's diffusion step is the exact OU
    one; normals from stream 0 of the seed, jump draws from stream 1."""
    t = ETP_TRUE
    dt = 1.0 / 252.0
    k, lam, eta = t["reversion"], t["jump_rate"], t["jump_mean"]
    keep = math.exp(-k * dt)
    sd = math.sqrt((1.0 - math.exp(-2.0 * k * dt)) / (2.0 * k))
    normals, jumps = Normals(ETP_SEED, 0), Normals(ETP_SEED, 1)
    x, y = math.log(t["spot"]), 0.0
    logs = [x]
    for _ in range(ETP_DAYS):
        z = normals.next()
        u = jumps.uniform()
        count, p = 0, math.exp(-lam * dt)
        cumulative = p
        while u > cumulative:
            count += 1
            p *= lam * dt / count
            cumulative += p
        jump = plain_sum(-eta * math.log(jumps.uniform()) for _ in range(count))
        dy = y * (keep - 1.0) + t["vol"] * sd * z + (jump - lam * eta * dt)
        y += dy
        x += t["decay"] * dt + dy
        logs.append(x)
    return {
        "true": ETP_TRUE,
        "tolerance": ETP_TOLERANCE,
        "dt": dt,
        "seed": ETP_SEED,
        "log_prices": logs,
    }


# --- M11-05: the slope drift fitted to seeded synthetic data --------------

SLOPE_TRUE = {"base": -1.5, "sensitivity": 1.2, "vol": 0.30}
# The slope itself: a mean, a standard deviation and a daily persistence.
SLOPE_MEAN, SLOPE_SD, SLOPE_KEEP = -0.8, 1.0, 0.98
SLOPE_DAYS = 5040
SLOPE_SEED = 1105


def slope_synthetic():
    """M11-05 check 5: twenty years of daily log prices whose drift follows
    a slope proxy, d = base + sensitivity * (slope - mean slope of the
    sample). The slope is a seeded AR(1) (stream 1); the price's shocks are
    stream 0. Each tolerance is four standard errors of the least-squares
    estimate on this sample: vol / sqrt(years) for the base, and that over
    the slope's standard deviation for the sensitivity."""
    t = SLOPE_TRUE
    dt = 1.0 / 252.0
    shocks, wander = Normals(SLOPE_SEED, 0), Normals(SLOPE_SEED, 1)
    innovation = SLOPE_SD * math.sqrt(1.0 - SLOPE_KEEP * SLOPE_KEEP)
    slopes = [SLOPE_MEAN + SLOPE_SD * wander.next()]
    for _ in range(SLOPE_DAYS):
        slopes.append(SLOPE_MEAN + SLOPE_KEEP * (slopes[-1] - SLOPE_MEAN) + innovation * wander.next())
    # The last slope has no return after it, so it is not in the mean.
    neutral = plain_sum(slopes[:-1]) / SLOPE_DAYS
    x = math.log(40.0)
    logs = [x]
    for k in range(SLOPE_DAYS):
        decay = t["base"] + t["sensitivity"] * (slopes[k] - neutral)
        x += decay * dt + t["vol"] * math.sqrt(dt) * shocks.next()
        logs.append(x)
    spread = math.sqrt(plain_sum((s - neutral) ** 2 for s in slopes[:-1]) / SLOPE_DAYS)
    years = SLOPE_DAYS * dt
    base_error = t["vol"] / math.sqrt(years)
    return {
        "true": {"base": t["base"], "sensitivity": t["sensitivity"], "neutral": neutral},
        "tolerance": {"base": 4.0 * base_error, "sensitivity": 4.0 * base_error / spread},
        "vol": t["vol"],
        "dt": dt,
        "seed": SLOPE_SEED,
        "slopes": slopes,
        "log_prices": logs,
    }


def anchors():
    reference = (100.0, 100.0, 0.05, 0.0, 0.2, 1.0)
    call_greeks = bs_greeks(*reference, True)
    put_greeks = bs_greeks(*reference, False)
    return {
        "normal": {
            "cdf_1_96": norm_cdf(1.96),
            "cdf_minus_1": norm_cdf(-1.0),
            "pdf_0": norm_pdf(0.0),
        },
        "black_scholes": {
            "inputs": {"spot": 100.0, "strike": 100.0, "rate": 0.05, "carry_yield": 0.0, "vol": 0.2, "years": 1.0},
            "call": bs_price(*reference, True),
            "put": bs_price(*reference, False),
            "call_delta": call_greeks["delta"],
            "put_delta": put_greeks["delta"],
            "gamma": call_greeks["gamma"],
            "vega": call_greeks["vega"],
            "call_theta": call_greeks["theta"],
            "put_theta": put_greeks["theta"],
            "call_rho": call_greeks["rho"],
            "put_rho": put_greeks["rho"],
        },
        "f1": fixture_f1(),
        "f2": fixture_f2(),
        "f3": fixture_f3(),
        "f4": fixture_f4(),
        "m1_09": constant_maturity(),
        "m2_05": arbitrage_repair(),
        "m3_05": har_hand(),
        "m3_06": fhs_bootstrap(),
        "m3_08": path_statistics(),
        "m3_09": p50_short_put_spread(),
        "m5_01": scenario_grid_f4(),
        "m5_04": adjustments_f4(),
        "m6_04": journal_calibration(),
        "m10_01": f1_path_statistics(),
        "m10_08": managed_iron_condor(),
    }


# --- Output ---------------------------------------------------------------


def stable(value):
    """Rounds every float so platform math differences cannot reach the file."""
    if isinstance(value, float):
        rounded = round(value, 12)
        return 0.0 if rounded == 0.0 else rounded
    if isinstance(value, dict):
        return {key: stable(item) for key, item in value.items()}
    if isinstance(value, list):
        return [stable(item) for item in value]
    return value


def write_json(path: Path, value) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    text = json.dumps(stable(value), indent=1, sort_keys=True) + "\n"
    path.write_bytes(text.encode("utf-8"))


def generate(out: Path) -> list[str]:
    files = {
        "chains/test_synthetic.json": synthetic_chain(
            "TEST", TEST_AS_OF, Decimal("100"), 0.0, 0.0, TEST_VOL, [TEST_EXPIRY], range(80, 121)
        ),
        "chains/uvxy_synthetic.json": synthetic_chain(
            "UVXY", UVXY_AS_OF, Decimal("23.41"), UVXY_RATE, 0.0, UVXY_VOL, [UVXY_DEC, UVXY_JAN], range(10, 51)
        ),
        "goldens/anchors.json": anchors(),
        "goldens/essvi_noisy.json": essvi_noisy(),
        "goldens/etp_synthetic.json": etp_synthetic(),
        "goldens/slope_synthetic.json": slope_synthetic(),
    }
    for relative, value in files.items():
        write_json(out / relative, value)
    return sorted(files)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--out", type=Path, required=True, help="directory to write into")
    args = parser.parse_args()
    for relative in generate(args.out):
        print(relative)


if __name__ == "__main__":
    main()
