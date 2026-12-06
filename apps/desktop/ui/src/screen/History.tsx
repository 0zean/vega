import { useCallback, useEffect, useRef, useState } from "react";
import type {
  AnalysisSource,
  BacktestProgress,
  BacktestRequest,
  BacktestTradeView,
  BacktestView,
  CalibrationView,
  FidelityView,
  JournalReportView,
} from "../bindings";
import { formatMoney, formatPercent } from "../format";
import { describeError, type HistoryIpc, isSuperseded } from "../ipc";

/** The fidelity label, as DESIGN section 10 names the three sources. */
export const FIDELITY_LABEL: Record<FidelityView, string> = {
  quoted: "Quoted",
  tradeBased: "Trade-based",
  synthetic: "Synthetic",
};

/** What each fidelity means for the figures under it. */
export const FIDELITY_MEANS: Record<FidelityView, string> = {
  quoted: "Option prices are recorded quotes.",
  tradeBased: "Option prices are each day's closing trades, not quotes.",
  synthetic:
    "Option prices are a model's, not the market's: no option was ever quoted at them. Read the figures as how the structure behaves, not as what it would have made.",
};

/** Why a trade closed, in words. */
export const EXIT_REASON: Record<string, string> = {
  profitTarget: "target",
  stopLoss: "stop",
  daysToExpiry: "days to expiry",
  signal: "signal",
  expiry: "expired",
};

/** The periods offered, in closes; null is the whole history. */
export const PERIODS: { label: string; days: number | null }[] = [
  { label: "1 year", days: 252 },
  { label: "3 years", days: 756 },
  { label: "All", days: null },
];

/** Said where the rule has no strategy to replay. */
export const NO_STRATEGY = "Choose a strategy first: the rule replays the one on screen.";

/** Said under the journal's tables: what is not scored, and why. */
export const P50_NOT_SCORED =
  "P50 is not scored: the journal does not record whether a trade reached its target before it was closed.";

/** The rule as a line: `Enter at 45 DTE, exit at 50% of max profit or 21 DTE`. */
export function ruleText(rule: {
  entryDte: number;
  profitTarget: number | null;
  exitDte: number | null;
}): string {
  const exits = [
    rule.profitTarget === null ? null : `${Math.round(rule.profitTarget * 100)}% of max profit`,
    rule.exitDte === null ? null : `${rule.exitDte} DTE`,
  ].filter((e): e is string => e !== null);
  return `Enter at ${rule.entryDte} DTE, ${
    exits.length === 0 ? "hold to expiry" : `exit at ${exits.join(" or ")}`
  }`;
}

/** `12 of 20 (60.0%)`, or a dash with nothing closed. */
export function winRateText(view: { wins: number; closed: number; winRate: number | null }): string {
  return view.winRate === null
    ? "—"
    : `${formatPercent(view.winRate)} (${view.wins} of ${view.closed})`;
}

/** Decimal text from the shell as signed dollars. */
function dollars(text: string | null, sign = true): string {
  return text === null ? "—" : formatMoney(Number(text), { sign });
}

/** A field's text as a whole number of at least `least`, or null. */
function whole(text: string, least: number): number | null {
  if (!/^\d+$/.test(text.trim())) return null;
  const n = Number(text.trim());
  return n >= least ? n : null;
}

type Run =
  | { status: "idle" }
  | { status: "running"; progress: BacktestProgress | null }
  | { status: "done"; view: BacktestView; rule: string }
  | { status: "failed"; message: string };

function Trades({ trades }: { trades: BacktestTradeView[] }) {
  return (
    <table className="history-trades" aria-label="Trades">
      <thead>
        <tr>
          <th scope="col">Entered</th>
          <th scope="col">Exited</th>
          <th scope="col">Why</th>
          <th scope="col">Entry</th>
          <th scope="col">P&amp;L</th>
        </tr>
      </thead>
      <tbody>
        {trades.map((trade) => (
          <tr key={trade.entered} data-trade={trade.entered}>
            <th scope="row">{trade.entered}</th>
            <td>{trade.exited ?? "open"}</td>
            <td>
              {trade.reason === null ? "—" : (EXIT_REASON[trade.reason] ?? trade.reason)}
              {trade.approximate && (
                <span title="Settled on the last price before the close, not the closing price.">
                  {" "}
                  (approximate)
                </span>
              )}
            </td>
            <td>{dollars(trade.entryCost)}</td>
            <td>{dollars(trade.pnl)}</td>
          </tr>
        ))}
      </tbody>
    </table>
  );
}

function Result({ view, rule }: { view: BacktestView; rule: string }) {
  const stuck = view.couldNotExit > 0;
  return (
    <section aria-label="Backtest" className="history-result">
      <p>
        <span className={`badge fidelity ${view.fidelity}`} data-fidelity={view.fidelity}>
          {FIDELITY_LABEL[view.fidelity]}
        </span>{" "}
        <strong>{view.underlying}</strong> · {rule}
      </p>
      <p className="muted" data-history="fidelity">
        {FIDELITY_MEANS[view.fidelity]}
        {view.fidelity === "synthetic" &&
          ` Implied vol is held at ${view.ratio.toFixed(2)} × the ${view.realisedDays}-day realised vol, today's ratio.`}
      </p>
      {view.caveats.map((caveat) => (
        <p key={caveat} role="alert" className="warning">
          {caveat}
        </p>
      ))}
      <dl>
        <div data-figure="winRate">
          <dt>Win rate</dt>
          <dd>{winRateText(view)}</dd>
        </div>
        <div data-figure="averagePnl">
          <dt>Average P&amp;L</dt>
          <dd>{dollars(view.averagePnl)}</dd>
        </div>
        <div data-figure="maxDrawdown">
          <dt>Worst drawdown</dt>
          <dd>{dollars(view.maxDrawdown, false)}</dd>
        </div>
        <div data-figure="totalPnl">
          <dt>Total P&amp;L</dt>
          <dd>{dollars(view.totalPnl)}</dd>
        </div>
        <div data-figure="range">
          <dt>Best / worst trade</dt>
          <dd>
            {dollars(view.best)} / {dollars(view.worst)}
          </dd>
        </div>
        <div data-figure="couldNotExit" className={stuck ? "unavailable" : undefined}>
          <dt>Could not exit</dt>
          <dd>{view.couldNotExit}</dd>
        </div>
      </dl>
      <p className="muted" data-history="period">
        {view.from} to {view.to}: {view.days} closes
        {view.skipped > 0 && `, ${view.skipped} too early to price`}
        {view.couldNotEnter > 0 &&
          `. On ${view.couldNotEnter} the rule wanted to open and a leg had no two-sided quote`}
        .
      </p>
      {view.trades.length === 0 ? (
        <p className="muted" data-history="no-trades">
          The rule opened no trade in this period.
        </p>
      ) : (
        <Trades trades={view.trades} />
      )}
    </section>
  );
}

function CalibrationTable({ label, table }: { label: string; table: CalibrationView }) {
  return (
    <table className="calibration" aria-label={label}>
      <thead>
        <tr>
          <th scope="col">Predicted</th>
          <th scope="col">Realised</th>
          <th scope="col">Trades</th>
        </tr>
      </thead>
      <tbody>
        {table.rows.map((row) => (
          <tr key={row.predicted}>
            <td>{formatPercent(row.predicted)}</td>
            <td>{formatPercent(row.realised)}</td>
            <td>{row.count}</td>
          </tr>
        ))}
      </tbody>
      {table.brier !== null && (
        <tfoot>
          <tr>
            <th scope="row" colSpan={2}>
              Brier score
            </th>
            <td data-figure="brier">{table.brier.toFixed(3)}</td>
          </tr>
        </tfoot>
      )}
    </table>
  );
}

function Journal({ report }: { report: JournalReportView }) {
  if (report.trades === 0 && report.unpriced === 0) {
    return (
      <p className="muted" data-history="no-journal">
        No closed trades yet.
      </p>
    );
  }
  const notes = [
    report.closedEarly > 0
      ? `${report.closedEarly} closed before the horizon: what POP predicted for them is not known, so they are not scored.`
      : null,
    report.noForecast > 0
      ? `${report.noForecast} had no analysis stored at entry.`
      : null,
    report.unpriced > 0
      ? `${report.unpriced} left out: a fill reported only its net price.`
      : null,
  ].filter((n): n is string => n !== null);
  return (
    <>
      <p data-history="journal-totals">
        {report.trades} closed, {report.wins} with a profit, realised{" "}
        {dollars(report.realisedPnl)}.
      </p>
      {report.pop.rows.length === 0 ? (
        <p className="muted" data-history="no-pop">
          No closed trade can be scored against its POP yet.
        </p>
      ) : (
        <>
          <h4>POP at entry against profit at the horizon</h4>
          <CalibrationTable label="POP calibration" table={report.pop} />
        </>
      )}
      {notes.map((note) => (
        <p key={note} className="muted" data-history="journal-note">
          {note}
        </p>
      ))}
      {report.p50.rows.length === 0 ? (
        <p className="muted" data-history="p50">
          {P50_NOT_SCORED}
        </p>
      ) : (
        <>
          <h4>P50 at entry against reaching the target first</h4>
          <CalibrationTable label="P50 calibration" table={report.p50} />
        </>
      )}
    </>
  );
}

/**
 * The history view: a rule replayed over the underlying's past, and the
 * journal's closed trades against what the screen predicted.
 *
 * The rule is the strategy on screen, opened so many days before its first
 * expiry and closed at a share of its max profit or so many days out. A
 * run is asked for, reports how far it is, and can be stopped; the rest of
 * the screen is never waiting on it. What comes back is labelled with
 * where its option prices came from before any figure is shown.
 */
export function History({
  ipc,
  source,
  onClose,
}: {
  ipc: HistoryIpc;
  /** The strategy on screen; null when there is none. */
  source: AnalysisSource | null;
  onClose: () => void;
}) {
  const [entry, setEntry] = useState("45");
  const [target, setTarget] = useState("50");
  const [exit, setExit] = useState("21");
  const [period, setPeriod] = useState(1);
  const [run, setRun] = useState<Run>({ status: "idle" });
  const [journal, setJournal] = useState<JournalReportView | null>(null);
  const [journalProblem, setJournalProblem] = useState<string | null>(null);
  const asked = useRef(0);
  const running = useRef(false);

  useEffect(() => {
    let live = true;
    ipc.journalReport().then(
      (report) => {
        if (live) setJournal(report);
      },
      (e: unknown) => {
        if (live) setJournalProblem(describeError(e));
      },
    );
    return () => {
      live = false;
    };
  }, [ipc]);

  // Closing the view stops a run nobody is waiting for.
  useEffect(
    () => () => {
      if (running.current) void ipc.cancelBacktest().catch(() => {});
    },
    [ipc],
  );

  const entryDte = whole(entry, 1);
  const profitTarget = target.trim() === "" ? null : whole(target, 1);
  const exitDte = exit.trim() === "" ? null : whole(exit, 0);
  const problem =
    source === null
      ? NO_STRATEGY
      : entryDte === null
        ? "The entry is a whole number of days, at least 1."
        : target.trim() !== "" && profitTarget === null
          ? "The target is a whole percentage above zero, or empty for none."
          : exit.trim() !== "" && exitDte === null
            ? "The exit is a whole number of days, or empty to hold to expiry."
            : exitDte !== null && exitDte >= entryDte
              ? "The exit must be nearer the expiry than the entry."
              : null;

  const start = useCallback(() => {
    if (source === null || entryDte === null || problem !== null) return;
    const rule = {
      entryDte,
      profitTarget: profitTarget === null ? null : profitTarget / 100,
      exitDte,
    };
    const request: BacktestRequest = {
      source,
      ...rule,
      lookbackDays: PERIODS[period]?.days ?? null,
    };
    const mine = ++asked.current;
    running.current = true;
    setRun({ status: "running", progress: null });
    ipc
      .backtest(request, (progress) => {
        if (asked.current === mine) setRun({ status: "running", progress });
      })
      .then(
        (view) => {
          if (asked.current !== mine) return;
          running.current = false;
          setRun({ status: "done", view, rule: ruleText(rule) });
        },
        (e: unknown) => {
          if (asked.current !== mine) return;
          running.current = false;
          setRun(isSuperseded(e) ? { status: "idle" } : { status: "failed", message: describeError(e) });
        },
      );
  }, [ipc, source, entryDte, profitTarget, exitDte, period, problem]);

  const stop = useCallback(() => {
    // Whatever the run answers now is not shown.
    asked.current += 1;
    running.current = false;
    setRun({ status: "idle" });
    void ipc.cancelBacktest().catch(() => {});
  }, [ipc]);

  const busy = run.status === "running";
  const progress = run.status === "running" ? run.progress : null;
  return (
    <aside className="history" aria-label="History">
      <header>
        <h2>History</h2>
        <button type="button" onClick={onClose} aria-label="Close history">
          ×
        </button>
      </header>
      <form
        className="history-rule"
        aria-label="Rule"
        onSubmit={(e) => {
          e.preventDefault();
          start();
        }}
      >
        <label>
          Enter at
          <input
            aria-label="Entry days to expiry"
            inputMode="numeric"
            value={entry}
            onChange={(e) => setEntry(e.target.value)}
          />
          DTE
        </label>
        <label>
          exit at
          <input
            aria-label="Profit target percent"
            inputMode="numeric"
            value={target}
            onChange={(e) => setTarget(e.target.value)}
          />
          % of max profit
        </label>
        <label>
          or
          <input
            aria-label="Exit days to expiry"
            inputMode="numeric"
            value={exit}
            onChange={(e) => setExit(e.target.value)}
          />
          DTE
        </label>
        <label>
          over
          <select
            aria-label="Period"
            value={period}
            onChange={(e) => setPeriod(Number(e.target.value))}
          >
            {PERIODS.map((p, i) => (
              <option key={p.label} value={i}>
                {p.label}
              </option>
            ))}
          </select>
        </label>
        {busy ? (
          <button type="button" onClick={stop}>
            Cancel
          </button>
        ) : (
          <button type="submit" disabled={problem !== null}>
            Run
          </button>
        )}
      </form>
      {problem && !busy && (
        <p className="muted" data-history="problem">
          {problem}
        </p>
      )}
      {busy && (
        <p role="status" data-history="progress">
          {progress === null
            ? "Starting…"
            : `Replaying: ${progress.done} of ${progress.total} closes`}
          {progress !== null && (
            <progress value={progress.done} max={Math.max(progress.total, 1)} />
          )}
        </p>
      )}
      {run.status === "failed" && (
        <p role="alert" className="warning">
          {run.message}
        </p>
      )}
      {run.status === "done" && <Result view={run.view} rule={run.rule} />}
      <section aria-label="Journal calibration" className="history-journal">
        <h3>Your closed trades</h3>
        {journalProblem ? (
          <p className="muted" data-history="journal-problem">
            {journalProblem}
          </p>
        ) : journal === null ? (
          <p className="muted">Loading…</p>
        ) : (
          <Journal report={journal} />
        )}
      </section>
    </aside>
  );
}
