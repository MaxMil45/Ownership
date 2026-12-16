import { useState } from "react";
import {
  downloadStudyCsv,
  getStudies,
  getStudyCases,
  type SpecSection,
  type StudiesResponse,
  type StudyFigure,
  type StudyView,
} from "../api";
import { count } from "../format";
import { hashFor, type Route } from "../router";
import {
  addedCases,
  sensitiveToDelistings,
  blocks,
  groupLabel,
  READING_TEXT,
  reading,
  sharePct,
  signed,
  spans,
  type Block,
  type Span,
} from "../studyText";
import { IntervalChart } from "../ResearchCharts";
import { ExternalLink, Loaded } from "../ui";
import { ResearchTabs } from "./Research";
import { useAsync } from "../useAsync";

const PAGE = 50;
const STATUS_TEXT: Record<string, string> = {
  measured: "Measured",
  no_series: "No price series",
  no_entry: "No entry price",
  too_recent: "Too recent",
  ended: "Series ended",
};

function Inline({ text }: { text: string }) {
  return (
    <>
      {spans(text).map((s: Span, i) =>
        s.kind === "code" ? (
          <code key={i}>{s.text}</code>
        ) : s.kind === "strong" ? (
          <strong key={i}>{s.text}</strong>
        ) : (
          <span key={i}>{s.text}</span>
        ),
      )}
    </>
  );
}

function Blocks({ text }: { text: string }) {
  return (
    <>
      {blocks(text).map((b: Block, i) =>
        b.kind === "p" ? (
          <p key={i}>
            <Inline text={b.text} />
          </p>
        ) : b.kind === "list" ? (
          <ul key={i}>
            {b.items.map((it, j) => (
              <li key={j}>
                <Inline text={it} />
              </li>
            ))}
          </ul>
        ) : (
          <table key={i}>
            <thead>
              <tr>
                {b.head.map((h, j) => (
                  <th key={j}>
                    <Inline text={h} />
                  </th>
                ))}
              </tr>
            </thead>
            <tbody>
              {b.rows.map((r, j) => (
                <tr key={j}>
                  {r.map((c, k) => (
                    <td key={k}>
                      <Inline text={c} />
                    </td>
                  ))}
                </tr>
              ))}
            </tbody>
          </table>
        ),
      )}
    </>
  );
}

function Sections({ sections, only }: { sections: SpecSection[]; only: (t: string) => boolean }) {
  return (
    <>
      {sections
        .filter((s) => only(s.title))
        .map((s) => (
          <div key={s.title} className="card">
            <h2>{s.title}</h2>
            <Blocks text={s.text} />
          </div>
        ))}
    </>
  );
}

const rangeText = (r: [number, number, number, number] | null, f: (v: number) => string) =>
  r ? `${f(r[0])} to ${f(r[1])}` : "too few to read";
const adjText = (r: [number, number, number, number] | null, f: (v: number) => string) =>
  r ? `${f(r[2])} to ${f(r[3])}` : "–";

function FigureTable({ figures, horizon, twoWay }: { figures: StudyFigure[]; horizon: number; twoWay: boolean }) {
  const rows = figures.filter((f) => f.horizon === horizon);
  if (rows.length === 0) return null;
  return (
    <table>
      <thead>
        <tr>
          <th>Group</th>
          <th className="num">Cases measured</th>
          <th className="num">Median vs ordinary companies of its size</th>
          <th>95% range</th>
          <th>Adjusted range</th>
          <th>Reading</th>
          <th className="num">Beat them</th>
          <th className="num">Median vs market</th>
          {twoWay && <th className="num">Clusters (largest share)</th>}
        </tr>
      </thead>
      <tbody>
        {rows.map((f) => {
          const r = reading(f);
          return (
            <tr key={`${f.kind}-${f.grp}`}>
              <td>
                {f.kind === "contrast" ? <em>{groupLabel(f.grp)}</em> : groupLabel(f.grp)}
              </td>
              <td className="num">{count(f.measured)}</td>
              <td className="num">{signed(f.median_m)}</td>
              <td>{rangeText(f.m, signed)}</td>
              <td>{adjText(f.m, signed)}</td>
              <td>
                <span className={`tag${r === "finding" || r === "concentrated" ? " warn" : ""}`}>
                  {READING_TEXT[r]}
                </span>
              </td>
              <td className="num">{f.kind === "group" ? sharePct(f.share_beat) : "–"}</td>
              <td className="num">{f.kind === "group" ? signed(f.median_x) : "–"}</td>
              {twoWay && (
                <td className="num">
                  {f.clusters === null ? "–" : `${count(f.clusters)} (${sharePct(f.top_cluster_share)})`}
                </td>
              )}
            </tr>
          );
        })}
      </tbody>
    </table>
  );
}

/** The 12-month figures as dots with their adjusted ranges, so a reader sees at a glance which cross zero. */
function FigureChart({ figures, label }: { figures: StudyFigure[]; label: string }) {
  const rows = figures
    .filter((f) => f.horizon === 252 && f.median_m !== null)
    .map((f) => ({
      key: `${f.kind}-${f.grp}`,
      label: groupLabel(f.grp),
      sub: `${f.kind === "contrast" ? "difference · " : ""}${count(f.measured)} cases`,
      value: f.median_m,
      low: f.m ? f.m[2] : null,
      high: f.m ? f.m[3] : null,
      tone: (f.finding ? "pick" : "plain") as "pick" | "plain",
      note: READING_TEXT[reading(f)],
    }));
  if (rows.length === 0) return null;
  return (
    <>
      <IntervalChart rows={rows} label={label} valueTitle="Median vs ordinary companies" />
      <div className="legend">
        <span>
          <i className="sw" style={{ background: "var(--s1)" }} aria-hidden="true" /> Beyond chance (adjusted range
          leaves out zero)
        </span>
        <span>
          <i className="sw" style={{ background: "var(--text-muted)" }} aria-hidden="true" /> Within chance
        </span>
      </div>
    </>
  );
}

/** Method 4: what the figures would be if the delisted cases that have no price had lost 100%, 30% or nothing. */
function Sensitivity({ base, sensitivity, twoWay }: { base: StudyFigure[]; sensitivity: StudyFigure[]; twoWay: boolean }) {
  const scenarios = Array.from(new Set(sensitivity.map((f) => f.scenario ?? "")));
  return (
    <>
      {scenarios.map((sc) => (
        <div key={sc}>
          <h3>Delisted cases lose {sc === "0%" ? "nothing (0%)" : sc.replace("-", "")}</h3>
          <table>
            <thead>
              <tr>
                <th>Group</th>
                <th className="num">Cases added</th>
                <th className="num">Measured</th>
                <th className="num">Median vs ordinary companies of its size</th>
                <th>Adjusted range</th>
                <th>Reading</th>
              </tr>
            </thead>
            <tbody>
              {sensitivity
                .filter((f) => f.scenario === sc && f.horizon === 252)
                .map((f) => {
                  const r = reading(f);
                  const added = addedCases(base, f);
                  return (
                    <tr key={`${sc}-${f.kind}-${f.grp}`}>
                      <td>{f.kind === "contrast" ? <em>{groupLabel(f.grp)}</em> : groupLabel(f.grp)}</td>
                      <td className="num">{added === null ? "–" : count(added)}</td>
                      <td className="num">{count(f.measured)}</td>
                      <td className="num">{signed(f.median_m)}</td>
                      <td>{adjText(f.m, signed)}</td>
                      <td>
                        <span className={`tag${r === "finding" || r === "concentrated" ? " warn" : ""}`}>
                          {READING_TEXT[r]}
                        </span>
                        {sensitiveToDelistings(base, f) && <span className="tag warn"> Sensitive to delistings</span>}
                      </td>
                    </tr>
                  );
                })}
            </tbody>
          </table>
        </div>
      ))}
      {twoWay && <p className="sub">Same bootstrap, clusters and 20% rule as the main table.</p>}
    </>
  );
}

function Survivorship({ figures }: { figures: StudyFigure[] }) {
  const rows = figures.filter((f) => f.horizon === 252 && f.kind === "group");
  const hasSplit = rows.some(
    (f) =>
      (f.not_in_file ?? 0) > 0 ||
      (f.series_mismatch ?? 0) > 0 ||
      (f.series_unchecked ?? 0) > 0 ||
      (f.no_ticker ?? 0) > 0 ||
      (f.delisted ?? 0) > 0,
  );
  return (
    <table>
      <thead>
        <tr>
          <th>Group</th>
          <th className="num">All cases</th>
          <th className="num">No price series</th>
          {hasSplit && (
            <>
              <th className="num">Not in file</th>
              <th className="num">Mismatch</th>
              <th className="num">Unchecked</th>
              <th className="num">No ticker</th>
            </>
          )}
          <th className="num">No entry price</th>
          <th className="num">Too recent</th>
          <th className="num">Series ended</th>
          {hasSplit && <th className="num">Delisted (12m)</th>}
          <th className="num">Measured</th>
        </tr>
      </thead>
      <tbody>
        {rows.map((f) => (
          <tr key={f.grp}>
            <td>{groupLabel(f.grp)}</td>
            <td className="num">{count(f.population)}</td>
            <td className="num">{count(f.no_series)}</td>
            {hasSplit && (
              <>
                <td className="num">{count(f.not_in_file ?? 0)}</td>
                <td className="num">{count(f.series_mismatch ?? 0)}</td>
                <td className="num">{count(f.series_unchecked ?? 0)}</td>
                <td className="num">{count(f.no_ticker ?? 0)}</td>
              </>
            )}
            <td className="num">{count(f.no_entry)}</td>
            <td className="num">{count(f.too_recent)}</td>
            <td className="num">{count(f.ended)}</td>
            {hasSplit && <td className="num">{count(f.delisted ?? 0)}</td>}
            <td className="num">{count(f.measured)}</td>
          </tr>
        ))}
      </tbody>
    </table>
  );
}

function Cases({ study }: { study: StudyView }) {
  const [group, setGroup] = useState("");
  const [status, setStatus] = useState("");
  const [page, setPage] = useState(0);
  const state = useAsync(
    (s) => getStudyCases(study.id, { group, status, offset: page * PAGE, limit: PAGE }, s),
    [study.id, group, status, page],
  );
  return (
    <div className="card">
      <h2>The cases behind the figures</h2>
      <p className="sub">
        Every case with the link to the filing it comes from. Prices and returns are not listed, only what was
        counted and how.
      </p>
      <div className="filters">
        <label>
          Group
          <select
            value={group}
            onChange={(e) => {
              setGroup(e.target.value);
              setPage(0);
            }}
          >
            <option value="">All</option>
            {study.groups.map((g) => (
              <option key={g} value={g}>
                {groupLabel(g)}
              </option>
            ))}
          </select>
        </label>
        <label>
          What happened
          <select
            value={status}
            onChange={(e) => {
              setStatus(e.target.value);
              setPage(0);
            }}
          >
            <option value="">All</option>
            {Object.entries(STATUS_TEXT).map(([k, v]) => (
              <option key={k} value={k}>
                {v}
              </option>
            ))}
          </select>
        </label>
      </div>
      <Loaded state={state}>
        {(r) => (
          <>
            <table>
              <thead>
                <tr>
                  <th>Public on</th>
                  <th>Company</th>
                  <th>Group</th>
                  <th>What happened</th>
                  <th>Size</th>
                  <th>Receipt</th>
                </tr>
              </thead>
              <tbody>
                {r.cases.map((c) => (
                  <tr key={c.kind + c.ref}>
                    <td>{c.known_on}</td>
                    <td>
                      {c.issuer_cik !== null ? (
                        <a href={hashFor("/company", { cik: String(c.issuer_cik) })}>
                          {c.issuer_name ?? `CIK ${c.issuer_cik}`}
                        </a>
                      ) : (
                        "–"
                      )}
                    </td>
                    <td>{groupLabel(c.group)}</td>
                    <td>{STATUS_TEXT[c.status] ?? c.status}</td>
                    <td>{c.size_band ?? "–"}</td>
                    <td>{c.url ? <ExternalLink url={c.url}>{c.receipt ?? "filing"}</ExternalLink> : (c.receipt ?? "–")}</td>
                  </tr>
                ))}
              </tbody>
            </table>
            <div className="pager">
              <button type="button" disabled={page === 0} onClick={() => setPage(page - 1)}>
                Earlier
              </button>
              <span className="muted" aria-live="polite">
                {r.total === 0 ? "0" : `${page * PAGE + 1}–${page * PAGE + r.cases.length}`} of {count(r.total)}
              </span>
              <button type="button" disabled={(page + 1) * PAGE >= r.total} onClick={() => setPage(page + 1)}>
                Later
              </button>
            </div>
          </>
        )}
      </Loaded>
    </div>
  );
}

function Download({ id }: { id: string }) {
  const [error, setError] = useState<string | null>(null);
  const go = (what: "figures" | "cases") => downloadStudyCsv(id, what).then(() => setError(null), (e: unknown) => setError(e instanceof Error ? e.message : String(e)));
  return (
    <div className="card">
      <h2>Download</h2>
      <p className="sub">The same CSV files `oe study` writes: the figures, and the cases with their receipts (no prices).</p>
      <button type="button" onClick={() => void go("figures")}>
        Figures (CSV)
      </button>{" "}
      <button type="button" onClick={() => void go("cases")}>
        Cases (CSV)
      </button>
      {error && <div className="error">{error}</div>}
    </div>
  );
}

function Detail({ study, data }: { study: StudyView; data: StudiesResponse }) {
  const run = study.run;
  const twoWay = study.cluster !== null;
  const findings = run ? run.figures.filter((f) => f.horizon === 252 && f.finding) : [];
  const concentrated = run ? run.figures.filter((f) => f.horizon === 252 && f.concentrated) : [];
  const others = data.studies.filter((s) => s.name === study.name && s.id !== study.id);
  const method = data.methods.find((m) => m.id === study.method);
  return (
    <>
      <p>
        <a href={hashFor("/studies")}>← All studies</a>
      </p>
      <div className="card">
        <h2>
          <code>{study.id}</code>
        </h2>
        <p className="sub">
          Method <code>{study.method}</code>
          {study.cluster ? <> · cluster: {study.cluster}</> : null} · {study.comparisons} comparisons
          {others.length > 0 && (
            <>
              {" "}
              · other versions:{" "}
              {others.map((o) => (
                <a key={o.id} href={hashFor("/studies", { id: o.id })} style={{ marginRight: "0.5em" }}>
                  {o.id}
                </a>
              ))}
            </>
          )}
        </p>
        <div className="notice">
          <strong>History, not advice.</strong> What happened after these filings in the past, among companies in the
          user's own price file. Each case is compared with ordinary companies of its size in the same month, 12 months
          after the filing became public. Companies that disappeared are often missing from the price file, which flatters
          every result a little. The question, groups and expectations below were written before the study was run.
          {run?.survivors_only !== false && (
            <>
              {" "}
              <span className="tag warn">survivors only</span>
            </>
          )}
        </div>
        {(study.id === "insider.cluster_buy_by_buyers@1" || study.id === "insider.cluster_buy_by_buyers@2") && (
          <div className="error">
            <strong>Look-ahead audit note:</strong> This version grouped clusters by their final 10-day buyer count,
            which leaked buyers who filed after entry. Use{" "}
            <a href={hashFor("/studies", { id: "insider.cluster_buy_by_buyers@3" })}>
              <code>insider.cluster_buy_by_buyers@3</code>
            </a>{" "}
            (cumulative point-in-time milestones) instead.
          </div>
        )}
        {!run && (
          <div className="empty">
            Not run yet. Run <code>oe study {study.name}</code> and reload.
          </div>
        )}
        {run && (
          <>
            <p>
              Run {run.run_at.slice(0, 10)} · filings to {run.ledger_date ?? "?"} · prices to {run.price_end} ·{" "}
              {count(run.draws)} resamplings
              {twoWay ? " of months and clusters" : " of months"} (seed {run.seed}).
            </p>
            {!run.spec_matches && (
              <div className="error">
                The spec text changed after this run. Run <code>oe study {study.name}</code> again before trusting
                these figures.
              </div>
            )}
            <p>
              <strong>
                {findings.length === 0
                  ? "No group or contrast differs from its yardstick by more than chance allows."
                  : `${findings.length} figure${findings.length === 1 ? "" : "s"} differ${findings.length === 1 ? "s" : ""} by more than chance allows: ${findings.map((f) => groupLabel(f.grp)).join(", ")}.`}
              </strong>
              {concentrated.length > 0 &&
                ` ${concentrated.map((f) => groupLabel(f.grp)).join(", ")} would, but one ${study.cluster} leads ${concentrated.length === 1 ? "it" : "them"}, so ${concentrated.length === 1 ? "it is" : "they are"} not counted.`}{" "}
              With {study.comparisons} comparisons, about {(0.05 * study.comparisons).toFixed(1)} of the plain 95% ranges
              would leave out zero by chance alone, which is why only the adjusted range counts.
            </p>
          </>
        )}
      </div>

      <Sections sections={study.sections} only={(t) => t === "Question"} />

      {run && (
        <>
          <div className="card">
            <h2>12 months later (the main result)</h2>
            <p className="sub">
              Each dot is the middle case's result minus ordinary companies of its size; the line is the adjusted range.
              A line crossing the zero line means the difference could be chance.
            </p>
            <FigureChart figures={run.figures} label={`${study.id}: 12-month median against ordinary companies, with adjusted ranges`} />
            <details className="table-view">
              <summary>All figures</summary>
              <FigureTable figures={run.figures} horizon={252} twoWay={twoWay} />
            </details>
            <p className="sub">
              "Median vs ordinary companies" is the middle case's 12-month result minus that of ordinary companies of
              its size entered the same month. Rows in italics are the study's contrasts: one group minus another.
            </p>
          </div>
          <details className="card table-view">
            <summary>3 months later (secondary)</summary>
            <FigureTable figures={run.figures} horizon={63} twoWay={false} />
          </details>
          <div className="card">
            <h2>What was counted and what was left out</h2>
            <p className="sub">
              Nothing is dropped silently. Cases without a price series, without an entry price, too recent for 12
              months, or whose series ended are counted here.
            </p>
            <Survivorship figures={run.figures} />
          </div>
          {run.sensitivity && run.sensitivity.length > 0 && (
            <div className="card">
              <h2>If the delisted companies had a return</h2>
              <p className="sub">
                The price file has no delisted companies. Here every case that is not measured and whose company was
                delisted within a year is given an assumed 12-month return, and the figures are worked out again. A
                scenario never makes a finding; it shows how far the missing companies could move a figure.
              </p>
              <Sensitivity base={run.figures} sensitivity={run.sensitivity} twoWay={twoWay} />
            </div>
          )}
        </>
      )}

      <Sections
        sections={study.sections}
        only={(t) => t !== "Question"}
      />

      {run && <Cases key={`cases-${study.id}`} study={study} />}
      {run && <Download key={`dl-${study.id}`} id={study.id} />}

      {method && (
        <details className="card table-view">
          <summary>
            Method <code>{method.id}</code>
          </summary>
          {method.sections.map((s) => (
            <div key={s.title}>
              <h3>{s.title}</h3>
              <Blocks text={s.text} />
            </div>
          ))}
        </details>
      )}
    </>
  );
}

function firstParagraph(s: StudyView): string {
  const q = s.sections.find((x) => x.title === "Question")?.text ?? "";
  return q.split(/\n\s*\n/)[0] ?? "";
}

function List({ data }: { data: StudiesResponse }) {
  const names = [...new Set(data.studies.map((s) => s.name))];
  return (
    <>
      <div className="notice">
        <strong>History, not advice.</strong> Each study was written down before it was run: the question, the groups
        and what was expected. Results are what happened in the past; they are not signals. Several earlier results
        disappeared when the method got stricter, which is the point of keeping them all.
      </div>
      {names.map((name) => {
        const versions = data.studies.filter((s) => s.name === name).sort((a, b) => b.version - a.version);
        const latest = versions[0]!;
        const found = latest.run?.figures.filter((f) => f.horizon === 252 && f.finding).length ?? 0;
        return (
          <div key={name} className="card">
            <h2>
              <a href={hashFor("/studies", { id: latest.id })}>
                <code>{latest.id}</code>
              </a>
            </h2>
            <p>
              <Inline text={firstParagraph(latest)} />
            </p>
            <p className="sub">
              {latest.run
                ? found === 0
                  ? "No difference beyond chance."
                  : `${found} figure${found === 1 ? "" : "s"} beyond chance.`
                : "Not run yet."}{" "}
              {versions.length > 1 && (
                <>
                  Earlier:{" "}
                  {versions.slice(1).map((v) => (
                    <a key={v.id} href={hashFor("/studies", { id: v.id })} style={{ marginRight: "0.5em" }}>
                      {v.id}
                    </a>
                  ))}
                </>
              )}
            </p>
          </div>
        );
      })}
    </>
  );
}

export function Studies({ route }: { route: Route }) {
  const state = useAsync((s) => getStudies(s), []);
  const id = route.params.id;
  return (
    <>
      <ResearchTabs current="/studies" />
      <Loaded state={state}>
        {(data) => {
          const study = id ? data.studies.find((s) => s.id === id) : undefined;
          if (id && !study) return <div className="notice">No such study.</div>;
          return study ? <Detail study={study} data={data} /> : <List data={data} />;
        }}
      </Loaded>
    </>
  );
}
