import { useState } from "react";
import { type AnalysisView, STAT_DEFINITIONS, type StatKey } from "../bindings";
import { formatSigned } from "../format";
import { greeksTable, marketLine, statGroups } from "./stats";

function assumptionsLine(view: AnalysisView): string {
  const a = view.assumptions;
  return [
    a.distribution,
    a.volDynamics,
    a.pricer,
    `σ ${(a.vol * 100).toFixed(0)}%`,
    ...marketLine(view),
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
      <table className="greeks" aria-label="Greeks by expiry" title={STAT_DEFINITIONS.greeksByExpiry}>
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
      <p className="muted tenor-vega">Tenor-weighted vega {formatSigned(view.tenorWeightedVega)}</p>
    </section>
  );
}

/** Statistics beside the chart. Each explains itself on hover or focus. */
export function StatsColumn({ view }: { view: AnalysisView | null }) {
  const [open, setOpen] = useState<StatKey | null>(null);
  if (!view) return <aside className="stats" aria-label="Statistics" />;

  return (
    <aside className="stats" aria-label="Statistics">
      {statGroups(view).map((group) => (
        <section key={group.title}>
          <h2>{group.title}</h2>
          <dl>
            {group.rows.map((row) => (
              <div
                key={row.key}
                className="stat"
                data-stat={row.key}
                tabIndex={0}
                onMouseEnter={() => setOpen(row.key)}
                onMouseLeave={() => setOpen(null)}
                onFocus={() => setOpen(row.key)}
                onBlur={() => setOpen(null)}
                aria-describedby={open === row.key ? `definition-${row.key}` : undefined}
              >
                <dt>{row.label}</dt>
                <dd>{row.value}</dd>
                {row.detail && <dd className="detail">{row.detail}</dd>}
                {open === row.key && (
                  <div role="tooltip" id={`definition-${row.key}`} className="tooltip">
                    <p className="definition">{STAT_DEFINITIONS[row.key]}</p>
                    <p className="assumptions">{assumptionsLine(view)}</p>
                  </div>
                )}
              </div>
            ))}
          </dl>
        </section>
      ))}
      <GreeksByExpiry view={view} />
    </aside>
  );
}
