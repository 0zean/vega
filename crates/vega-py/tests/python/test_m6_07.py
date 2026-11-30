"""Plan unit M6-07 check 1, from Python: vega.analyze(F1) equals the Rust
engine's analysis of F1 and the generated goldens.

Run by `crates/vega-py/tests/m6_07_python_bindings.rs` with the wheel
installed, as

    python test_m6_07.py <expected.json> <anchors.json>

where expected.json holds the request the Rust test analysed and the
analysis it got, and anchors.json is fixtures/goldens/anchors.json. Runs
under pytest too, given the same two paths in VEGA_M6_07_EXPECTED and
VEGA_M6_07_ANCHORS.
"""

import json
import math
import os
import sys

import vega

TOLERANCE = 1e-12


def numbers(value, path=""):
    """Every number in a JSON value, by its dotted path."""
    if isinstance(value, bool) or value is None or isinstance(value, str):
        return {}
    if isinstance(value, (int, float)):
        return {path: float(value)}
    items = value.items() if isinstance(value, dict) else enumerate(value)
    out = {}
    for key, item in items:
        out.update(numbers(item, f"{path}.{key}" if path else str(key)))
    return out


def strings(value, path=""):
    """Every string in a JSON value (decimals, dates, codes), by path."""
    if isinstance(value, str):
        return {path: value}
    if not isinstance(value, (dict, list)):
        return {}
    items = value.items() if isinstance(value, dict) else enumerate(value)
    out = {}
    for key, item in items:
        out.update(strings(item, f"{path}.{key}" if path else str(key)))
    return out


def load(path):
    with open(path, encoding="utf-8") as f:
        return json.load(f)


def paths():
    if len(sys.argv) == 3:
        return sys.argv[1], sys.argv[2]
    return os.environ["VEGA_M6_07_EXPECTED"], os.environ["VEGA_M6_07_ANCHORS"]


def test_m6_07_analyze_f1_equals_the_rust_engine():
    expected = load(paths()[0])
    assert vega.F1 == expected["request"], "vega.F1 is not the request Rust analysed"
    ours = vega.analyze(vega.F1)
    theirs = expected["analysis"]
    # The same fields, the same text, and every number within 1e-12
    # (relative above 1). Not bit for bit: inside Python the C runtime's
    # exp and log can differ from a native process's in the last bit.
    assert sorted(ours) == sorted(theirs), (sorted(ours), sorted(theirs))
    a, b = numbers(ours), numbers(theirs)
    assert sorted(a) == sorted(b), set(a) ^ set(b)
    for key in a:
        assert abs(a[key] - b[key]) <= TOLERANCE * max(1.0, abs(b[key])), (key, a[key], b[key])
    assert strings(ours) == strings(theirs)


def test_m6_07_analyze_f1_equals_the_goldens():
    golden = load(paths()[1])["f1"]
    result = vega.analyze(vega.F1)
    assert result["max_profit"]["bounded"]["amount"] == "150"
    assert result["max_loss"]["bounded"]["amount"] == "-350"
    assert [float(b) for b in result["breakevens"]] == golden["breakevens"]
    table = [
        (result["pop"], golden["pop_l0"]),
        (result["pnl_at_spot"], golden["pnl_today_at_spot"]),
        (result["greeks"]["delta_shares"], golden["greeks"]["delta_shares"]),
        (result["greeks"]["gamma_shares_per_dollar"], golden["greeks"]["gamma_shares_per_dollar"]),
        (result["greeks"]["vega_per_point"], golden["greeks"]["vega_dollars_per_point"]),
        (result["greeks"]["theta_per_day"], golden["greeks"]["theta_dollars_per_day"]),
        (result["percentiles"]["low"], golden["percentile_15_87"]),
        (result["percentiles"]["median"], golden["percentile_50"]),
        (result["percentiles"]["high"], golden["percentile_84_13"]),
    ]
    for ours, theirs in table:
        # 1e-12, relative above 1: a dollar figure's last bits are noise
        # times the 100-share multiplier.
        assert abs(ours - theirs) <= TOLERANCE * max(1.0, abs(theirs)), (ours, theirs)
        assert math.isfinite(ours)


def test_m6_07_a_bad_request_raises_value_error():
    bad = dict(vega.F1, spot="-1")
    try:
        vega.analyze(bad)
    except ValueError as error:
        assert "price" in str(error).lower() or "negative" in str(error).lower(), error
    else:
        raise AssertionError("a negative spot was accepted")


if __name__ == "__main__":
    tests = [value for name, value in sorted(globals().items()) if name.startswith("test_")]
    for test in tests:
        test()
        print(f"ok {test.__name__}")
    print(f"{len(tests)} passed")
