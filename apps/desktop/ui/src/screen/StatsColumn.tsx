import { useState } from "react";
import { type AnalysisView, STAT_DEFINITIONS, type StatKey } from "../bindings";
import { statGroups } from "./stats";

function assumptionsLine(view: AnalysisView): string {
  const a = view.assumptions;
  return [
    a.distribution,
    a.volDynamics,
    a.pricer,
    `σ ${(a.vol * 100).toFixed(0)}%`,
    `as of ${view.assumptions.asOf.replace("T", " ").replace("Z", " UTC")}`,
  ].join(" · ");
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
    </aside>
  );
}
