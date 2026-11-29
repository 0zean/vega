# QuantLib reference values

`american_grid.json` holds QuantLib 1.44's values of 60 American options, the
reference for plan unit M2-02's grid check
(`crates/vega-quant/tests/m2_02_american_pricer.rs`).

It is written by `tools/goldens/quantlib_american.py`, which needs QuantLib
(`pip install QuantLib==1.44`), and is committed. It is not part of
`cargo xtask goldens`, so `verify` never needs QuantLib. Never edit it by
hand; rerun the script if the grid changes:

    python tools/goldens/quantlib_american.py

The grid is six markets (one with a 30% borrow cost on UVXY's spot) times
puts and calls at strikes from 80% to 120% of spot. Each value is QuantLib's
finite-difference engine, Richardson-extrapolated from 4000 and 8000 square
grids. The script checks that this has converged (the extrapolation one grid
coarser agrees within 5e-5 per 100 of spot) and that QuantLib's own
Leisen–Reimer tree agrees within 1e-3. Time is days / 365.
