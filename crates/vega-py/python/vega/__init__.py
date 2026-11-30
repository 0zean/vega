"""Vega's analysis engine from Python.

``analyze(request)`` runs the same analysis the desktop screen shows, in the
same Rust code, and returns it as a dict. A request names the underlying,
the as-of instant, spot, the legs, the entry cost and the market::

    import vega
    result = vega.analyze(vega.F1)
    result["pop"], result["max_profit"], result["greeks"]

Prices and strikes are strings, so decimals arrive exactly; vols and rates
are floats. ``entry_cost`` is dollars paid (negative for a credit), or
``"mid"`` with ``quotes`` given. See the ``vega-py`` crate for every field.
"""

import json

from . import _vega

__version__ = _vega.__version__

__all__ = ["F1", "F2", "analyze"]


def _condor_leg(strike, right, quantity):
    return {"expiry": "2026-12-18", "strike": strike, "right": right, "quantity": quantity}


# Shared fixture F1 (docs/PLAN.md): an iron condor on TEST at spot 100, flat
# vol 0.20, r = 0, entered for a 1.50 credit, 30 days before expiry.
F1 = {
    "underlying": "TEST",
    "as_of": "2026-11-18T21:00:00Z",
    "spot": "100",
    "legs": [
        _condor_leg("90", "put", 1),
        _condor_leg("95", "put", -1),
        _condor_leg("105", "call", -1),
        _condor_leg("110", "call", 1),
    ],
    "entry_cost": "-150",
    "vol": 0.2,
    "rate": 0.0,
    "carry_yield": 0.0,
}

# Shared fixture F2: a long straddle on F1's market, entered for an 8.00
# debit.
F2 = dict(
    F1,
    legs=[_condor_leg("100", "call", 1), _condor_leg("100", "put", 1)],
    entry_cost="800",
)


def analyze(request):
    """The analysis of ``request`` (a dict), as a dict."""
    return json.loads(_vega.analyze_json(json.dumps(request)))
