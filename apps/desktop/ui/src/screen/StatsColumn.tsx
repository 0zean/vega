import { type ReactNode, useState } from "react";
import { type AnalysisView, STAT_DEFINITIONS, type StatKey } from "../bindings";
import { formatSigned } from "../format";
import {
  type PathFigures,
  type StatGroup,
  greeksTable,
  marketLine,
  pathRows,
  ratesLine,
  pitText,
  rankText,
  gateText,
  scoreboardRows,
  scoredFrom,
  unfittedText,
  statGroups,
} from "./stats";

/** Why a profit target is refused. */
export const TARGET_ABOVE_ZERO = "A profit target is an amount above zero.";
/** Why a loss limit is refused. */
export const LIMIT_BELOW_ZERO =
  "A loss limit is an amount below zero: −150 closes at a $150 loss.";

const EXIT_ENTRY = {
  target: { label: "Target $", name: "Profit target", reason: TARGET_ABOVE_ZERO, ok: (n: number) => n > 0 },
  limit: { label: "Limit $", name: "Loss limit", reason: LIMIT_BELOW_ZERO, ok: (n: number) => n < 0 },
} as const;

/**
 * Where a profit target or a loss limit is typed, in dollars of profit and
 * loss. It is sent on Enter or when the box is left; an empty box is none.
 * A target at or below zero, a limit at or above it, and anything that is
 * not an amount stay in the box, marked, with the reason, and are not sent.
 */
function ExitEntry({
  kind,
  level,
  onLevel,
}: {
  kind: keyof typeof EXIT_ENTRY;
  level: number | null;
  onLevel: (level: number | null) => void;
}) {
  const { label, name, reason, ok } = EXIT_ENTRY[kind];
  const [typed, setTyped] = useState(level === null ? "" : String(level));
  // A level set from outside (another strategy, a dragged line) is what
  // the box then shows.
  const [seen, setSeen] = useState(level);
  if (seen !== level) {
    setSeen(level);
    setTyped(level === null ? "" : String(level));
  }
  const text = typed.trim().replace("−", "-").replace(/^(-?)\$/, "$1");
  const amount = text === "" ? null : Number(text);
  const bad = amount !== null && !(Number.isFinite(amount) && ok(amount));
  const send = () => {
    if (!bad && amount !== level) onLevel(amount);
  };
  return (
    <dd className="target-entry">
      <label>
        {label}
        <input
          aria-label={name}
          inputMode="decimal"
          size={7}
          value={typed}
          aria-invalid={bad || undefined}
          onChange={(e) => setTyped(e.target.value)}
          onBlur={send}
          onKeyDown={(e) => {
            if (e.key === "Enter") send();
          }}
        />
      </label>
      {bad && (
        <span className="problem" role="alert">
          {reason}
        </span>
      )}
    </dd>
  );
}

function assumptionsLine(view: AnalysisView): string {
  const a = view.assumptions;
  return [
    a.distribution,
    a.volDynamics,
    a.pricer,
    `σ ${(a.vol * 100).toFixed(0)}%`,
    ...marketLine(view),
    ...ratesLine(view),
    `as of ${view.assumptions.asOf.replace("T", " ").replace("Z", " UTC")}`,
  ].join(" · ");
}

/** Each expiry's Greeks and the net, for positions spanning several expiries. */
function GreeksByExpiry({ view }: { view: AnalysisView }) {
  const rows = greeksTable(view);
  if (rows.length === 0) return null;
  return (
    <section>
      <h2>By expiry</h2>
      <table
        className="greeks"
        aria-label="Greeks by expiry"
        title={STAT_DEFINITIONS.greeksByExpiry}
      >
        <thead>
          <tr>
            <th scope="col">Expiry</th>
            <th scope="col">Δ</th>
            <th scope="col">Γ</th>
            <th scope="col">Θ</th>
            <th scope="col">Vega</th>
          </tr>
        </thead>
        <tbody>
          {rows.map((r) => (
            <tr key={r.label} className={r.label === "Net" ? "net" : undefined}>
              <th scope="row">{r.label}</th>
              <td>{r.delta}</td>
              <td>{r.gamma}</td>
              <td>{r.theta}</td>
              <td>{r.vega}</td>
            </tr>
          ))}
        </tbody>
      </table>
      <p className="muted tenor-vega">
        Tenor-weighted vega {formatSigned(view.tenorWeightedVega)}
      </p>
    </section>
  );
}

/** Every model's past forecasts scored on what happened, best CRPS first. */
function Scoreboard({ view }: { view: AnalysisView }) {
  const board = view.scoreboard;
  if (!board) return null;
  return (
    <section>
      <h2>Scoreboard</h2>
      <table
        className="scoreboard"
        aria-label="Scoreboard"
        title={`${board.horizonDays}-trading-day forecasts on ${board.source}, scored on non-overlapping origins. CRPS and log score are over the ${board.commonOrigins} origins every model was scored on, so no model is ranked on years another did not see. CRPS is a share of the price at each origin; lower is better. Log score: higher is better.`}
      >
        <thead>
          <tr>
            <th scope="col" title="Rank by CRPS; = marks a tie">
              #
            </th>
            <th scope="col">Model</th>
            <th
              scope="col"
              title="Continuous ranked probability score, as a share of the price: lower is better"
            >
              CRPS
            </th>
            <th scope="col" title="Log score: higher is better">
              Log
            </th>
            <th scope="col" title="Forecasts of this model that were scored, over all its years">
              N
            </th>
            <th scope="col" title="Of those, the origins the best model was scored on too">
              Shared
            </th>
            <th
              scope="col"
              title="Calibration: where outcomes fell in the model's own forecasts, by tenth. Flat is calibrated."
            >
              PIT
            </th>
          </tr>
        </thead>
        <tbody>
          {scoreboardRows(view).map((row) => {
            const from = scoredFrom(row);
            const unfitted = unfittedText(row);
            const tallest = Math.max(1, ...row.pitTenths);
            return (
              <tr key={row.key}>
                <td data-score="rank">{rankText(row)}</td>
                <th scope="row">
                  {row.label}
                  {from && <span className="scored-from"> {from}</span>}
                  {unfitted && (
                    <span
                      className="scored-from"
                      data-score="unfitted"
                      title="Origins where a forecast was due and this model could not be fitted. They are not scored."
                    >
                      {" "}
                      {unfitted}
                    </span>
                  )}
                </th>
                <td data-score="crps">{(row.crps * 100).toFixed(2)}%</td>
                <td>{row.logScore.toFixed(2)}</td>
                <td data-score="origins">{row.origins}</td>
                <td data-score="shared">{row.sharedOrigins}</td>
                <td data-score="pit">
                  <span className="pit" role="img" aria-label={pitText(row)} title={pitText(row)}>
                    {row.pitTenths.map((count, tenth) => (
                      <i
                        // Ten fixed bins: the index is the tenth.
                        key={tenth}
                        style={{ height: `${Math.round((count / tallest) * 100)}%` }}
                      />
                    ))}
                  </span>
                </td>
              </tr>
            );
          })}
        </tbody>
      </table>
      <p className="muted" data-score="common">
        On {board.source}.{" "}
        {board.commonOrigins > 0
          ? `Scores are over the ${board.commonOrigins} origins every model has.`
          : "The models share no origin, so each is scored on its own and the ranks compare different periods."}
      </p>
      {gateText(view) && (
        <p className="muted" data-score="gate">
          {gateText(view)}
        </p>
      )}
    </section>
  );
}

/**
 * Statistics beside the chart. Each explains itself on hover or focus.
 * With `paths`, the simulated figures follow the probabilities: they are
 * asked for after the curves and fill in when they arrive.
 */
export function StatsColumn({
  view,
  paths = null,
  target = null,
  onTarget,
  limit = null,
  onLimit,
  children,
}: {
  view: AnalysisView | null;
  paths?: PathFigures | null;
  /** The profit target and the loss limit, as profit and loss in dollars. */
  target?: number | null;
  onTarget?: (target: number | null) => void;
  limit?: number | null;
  onLimit?: (limit: number | null) => void;
  /** Shown under the statistics: the hedge plan. */
  children?: ReactNode;
}) {
  const [open, setOpen] = useState<StatKey | null>(null);
  if (!view) return <aside className="stats" aria-label="Statistics" />;

  const [probability, ...rest] = statGroups(view);
  const simulated: StatGroup[] = paths ? [{ title: "Paths", rows: pathRows(paths, target, limit) }] : [];
  const groups = [...(probability ? [probability] : []), ...simulated, ...rest];

  return (
    <aside className="stats" aria-label="Statistics">
      {groups.map((group) => (
        <section
          key={group.title}
          aria-busy={group.title === "Paths" && paths?.pending ? true : undefined}
        >
          <h2>{group.title}</h2>
          <dl>
            {group.rows.map((row) => (
              <div
                key={row.key}
                className="stat"
                data-stat={row.key}
                data-reason={row.reason}
                tabIndex={0}
                onMouseEnter={() => setOpen(row.key)}
                onMouseLeave={() => setOpen(null)}
                onFocus={() => setOpen(row.key)}
                onBlur={() => setOpen(null)}
                aria-describedby={
                  open === row.key ? `definition-${row.key}` : undefined
                }
              >
                <dt>{row.label}</dt>
                <dd>{row.value}</dd>
                {row.detail && <dd className="detail">{row.detail}</dd>}
                {row.key === "target" && onTarget && (
                  <ExitEntry kind="target" level={target} onLevel={onTarget} />
                )}
                {row.key === "target" && onLimit && (
                  <ExitEntry kind="limit" level={limit} onLevel={onLimit} />
                )}
                {open === row.key && (
                  <div
                    role="tooltip"
                    id={`definition-${row.key}`}
                    className="tooltip"
                  >
                    <p className="definition">{STAT_DEFINITIONS[row.key]}</p>
                    <p className="assumptions">{assumptionsLine(view)}</p>
                  </div>
                )}
              </div>
            ))}
          </dl>
        </section>
      ))}
      {children}
      <GreeksByExpiry view={view} />
      <Scoreboard view={view} />
    </aside>
  );
}
