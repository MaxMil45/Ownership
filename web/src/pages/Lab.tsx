import {
  getLab,
  getLabRecommendations,
  getLabStrategy,
  type LabOverview,
  type LabRecommendation,
  type LabRun,
  type LabStrategyDetail,
} from "../api";
import { GrowthChart, PickSpark } from "../LabCharts";
import {
  evidenceBadge,
  flagOrder,
  intervalVerdict,
  receiptAccession,
  resultSentence,
  signedPercent,
  TIER_NOTES,
  tierWords,
  whyPicked,
} from "../labText";
import { IntervalChart, type IntervalRow } from "../ResearchCharts";
import { hashFor, type Route } from "../router";
import { Loaded } from "../ui";
import { useAsync } from "../useAsync";

function Tier({ tier }: { tier: string }) {
  return (
    <span className={tier === "retired" ? "tag warn" : "tag"} title={TIER_NOTES[tier] ?? ""}>
      {tier} · {tierWords(tier)}
    </span>
  );
}

function Evidence({ lo, hi }: { lo: number | null; hi: number | null }) {
  const b = evidenceBadge(lo, hi);
  return (
    <span className={`evidence ${b.tone}`}>
      <span aria-hidden="true">{b.tone === "good" ? "✓" : b.tone === "weak" ? "~" : "✗"}</span> {b.text}
    </span>
  );
}

/** One company picked today: who picked it, its price line, and what is against it. */
function PickCard({ r, rank }: { r: LabRecommendation; rank: number }) {
  const flags = [...r.against].sort((a, b) => flagOrder(a.severity) - flagOrder(b.severity));
  const best = r.picks.reduce((a, b) => ((b.excess_lo ?? -Infinity) > (a.excess_lo ?? -Infinity) ? b : a), r.picks[0]!);
  const knownOn = r.picks.map((p) => p.known_on).sort()[0]!;
  const change = best.change_since_entry;
  return (
    <article className={r.serious ? "card pick serious" : "card pick"}>
      <header className="pick-head">
        <span className="pick-rank" aria-label={`Rank ${rank}`}>
          {rank}
        </span>
        <div className="pick-name">
          <a href={hashFor("/company", { cik: String(r.issuer_cik) })}>
            <span className="pick-ticker">{r.ticker ?? "—"}</span>
          </a>
          <span className="pick-company">{r.name ?? `CIK ${r.issuer_cik}`}</span>
        </div>
        {change !== null && (
          <span className={change >= 0 ? "pick-change up" : "pick-change down"} title="Since the first close after the filing">
            {signedPercent(change)}
          </span>
        )}
      </header>
      <PickSpark cik={r.issuer_cik} knownOn={knownOn} />
      {/* Picks carry only the low end of the range: it alone decides "beat random". */}
      <Evidence lo={best.excess_lo} hi={best.excess_lo === null ? null : Math.max(best.excess_lo, 0)} />
      <ul className="pick-why">
        {r.picks.map((p) => (
          <li key={p.hash + p.receipt}>
            <a href={hashFor("/lab", { hash: p.hash })}>{p.strategy}</a>
            {p.frozen && <span className="tag">paper trading</span>} · public {p.known_on} ·{" "}
            {receiptAccession(p.receipt) ? (
              <a href={hashFor("/filing", { accession: p.receipt })}>the filing</a>
            ) : (
              "no single filing"
            )}
          </li>
        ))}
      </ul>
      <details className="pick-explain">
        <summary>Why this company</summary>
        {r.picks.map((p) => (
          <p key={p.hash + p.receipt}>{whyPicked(p.family, p.known_on)}</p>
        ))}
        {r.evidence.length > 0 && (
          <ul>
            {r.evidence.map((e) => (
              <li key={e}>{e}</li>
            ))}
          </ul>
        )}
        <p className="muted">Past results describe other cases; they do not predict this one.</p>
      </details>
      {flags.length > 0 && (
        <details className="pick-flags" open={r.serious}>
          <summary>
            {r.serious ? "⚠ Serious warning" : `${flags.length} thing${flags.length === 1 ? "" : "s"} against it`}
          </summary>
          <ul>
            {flags.map((f) => (
              <li key={f.text} className={f.severity === "serious" ? "serious" : undefined}>
                {f.text}
              </li>
            ))}
          </ul>
        </details>
      )}
    </article>
  );
}

function StrategyComparison({ o }: { o: LabOverview }) {
  const rows: IntervalRow[] = o.strategies
    .filter((s) => s.development && s.development.excess_placebo.mean !== null && (s.development.trades ?? 0) > 0)
    .map((s) => {
      const d = s.development!;
      return {
        key: s.hash,
        label: s.name,
        sub: `${s.family} · ${d.trades} trades · ${signedPercent(d.ann_return)} a year`,
        value: d.excess_placebo.mean,
        low: d.excess_placebo.lo,
        high: d.excess_placebo.hi,
        tone: intervalVerdict(d.excess_placebo) === "above" ? "pick" : "plain",
        note: evidenceBadge(d.excess_placebo.lo, d.excess_placebo.hi).text,
      };
    });
  if (rows.length === 0) return null;
  return (
    <section className="card">
      <h2 style={{ marginTop: 0 }}>How each strategy did against luck</h2>
      <p className="muted">
        Each line is the range of yearly returns above random portfolios of the same-size companies, 2016 to 2024. A line that
        crosses zero means luck explains the result as well as the rule does.
      </p>
      <IntervalChart rows={rows} label="Yearly return above random same-size portfolios, by strategy" valueTitle="Above random, per year" />
    </section>
  );
}

function RunBlock({ title, run }: { title: string; run: LabRun | null }) {
  if (!run) return null;
  const r = run.result;
  const verdict = intervalVerdict(r.excess_placebo);
  return (
    <section className="card">
      <h3 style={{ marginTop: 0 }}>{title}</h3>
      <p>{resultSentence(r)}</p>
      <GrowthChart result={r} label={`Growth of $1: strategy, S&P 500 and random portfolios, ${r.window.start} to ${r.window.end}`} />
      <div className="tiles lab-tiles">
        <div className="tile">
          <div className="label">Above random, per year</div>
          <div className="value">{signedPercent(r.excess_placebo.mean)}</div>
          <div className="muted">
            range {signedPercent(r.excess_placebo.lo)} to {signedPercent(r.excess_placebo.hi)}
          </div>
        </div>
        <div className="tile">
          <div className="label">Above the S&amp;P 500, per year</div>
          <div className="value">{signedPercent(r.excess_spy.mean)}</div>
        </div>
        <div className="tile">
          <div className="label">Trades</div>
          <div className="value">{r.headline.trades}</div>
        </div>
        <div className="tile">
          <div className="label">Worst drop</div>
          <div className="value">{signedPercent(r.headline.max_drawdown)}</div>
        </div>
      </div>
      {r.fragile_to_delistings && (
        <p className="muted">Fragile: if the companies missing from the price file went to zero, this would not hold.</p>
      )}
      {verdict !== "above" && <p className="muted">Not a measurable edge.</p>}
    </section>
  );
}

function Detail({ d }: { d: LabStrategyDetail }) {
  return (
    <>
      <p>
        <a href="#/lab">← Today's picks and all strategies</a>
      </p>
      <h2>{d.name}</h2>
      <p>
        <Tier tier={d.tier} />{" "}
        {d.frozen && <span className="tag">paper trading ({d.paper_rows} picks logged)</span>}
      </p>
      {d.chain_problems.length > 0 && (
        <div className="error">The paper book's chain is broken: {d.chain_problems.join("; ")}</div>
      )}
      <RunBlock title="Development years" run={d.development} />
      <RunBlock title="Held-back years (one look)" run={d.holdout} />
      {!d.development && <p className="muted">Not backtested yet: run `oe lab backtest {d.name}`.</p>}
      <details className="table-view">
        <summary>The rule, as written</summary>
        <pre>{JSON.stringify(d.definition, null, 2)}</pre>
      </details>
    </>
  );
}

export function Lab({ route }: { route: Route }) {
  const hash = route.params.hash;
  const overview = useAsync((s) => (hash ? Promise.resolve(null) : getLab(s)), [hash]);
  const recs = useAsync((s) => (hash ? Promise.resolve(null) : getLabRecommendations("tested", s)), [hash]);
  const detail = useAsync((s) => (hash ? getLabStrategy(hash, s) : Promise.resolve(null)), [hash]);
  if (hash) {
    return <Loaded state={detail}>{(d) => (d ? <Detail d={d} /> : <div className="muted">No strategy.</div>)}</Loaded>;
  }
  return (
    <>
      <Loaded state={recs}>
        {(r) =>
          r && (
            <>
              <div className="notice">{r.sentence}</div>
              <h2>Today's picks</h2>
              <p>{r.heading}</p>
              <p className="muted">
                Filings that became public in the 10 days to {r.as_of} (prices to {r.price_end}), ranked by how well each
                picking rule did in testing. Shaded on each line: the days since the filing.
              </p>
              {r.stale && (
                <p className="error">
                  The price file ends {r.price_end}, {r.price_age_days} days ago. Import a fresh one before reading this list.
                </p>
              )}
              {r.rows.length === 0 ? (
                <p className="muted">No picks today. Run `oe lab signals` after the update, then reload.</p>
              ) : (
                <div className={r.stale ? "pick-grid stale" : "pick-grid"}>
                  {r.rows.map((x, i) => (
                    <PickCard key={x.issuer_cik} r={x} rank={i + 1} />
                  ))}
                </div>
              )}
              {r.caveats.length > 0 && (
                <details className="table-view">
                  <summary>What can mislead</summary>
                  <ul>
                    {r.caveats.map((c) => (
                      <li key={c}>{c}</li>
                    ))}
                  </ul>
                </details>
              )}
            </>
          )
        }
      </Loaded>
      <Loaded state={overview}>
        {(o) =>
          o && (
            <>
              <StrategyComparison o={o} />
              <h2>Strategies</h2>
              <p className="muted">
                {o.trials} tried on the development years; the held-back years have been looked at {o.holdout_looks} time(s)
                {o.holdout_looks >= o.worn_after_looks ? " (worn: a pass there means little now)" : ""}.
              </p>
              <table>
                <thead>
                  <tr>
                    <th>Strategy</th>
                    <th>Kind of filing</th>
                    <th>Evidence</th>
                    <th className="num">Per year</th>
                    <th>Paper trading</th>
                  </tr>
                </thead>
                <tbody>
                  {o.strategies.map((s) => (
                    <tr key={s.hash}>
                      <td>
                        <a href={hashFor("/lab", { hash: s.hash })}>{s.name}</a>
                      </td>
                      <td>{s.family}</td>
                      <td>
                        <Tier tier={s.tier} />
                      </td>
                      <td className="num">{s.development && (s.development.trades ?? 0) > 0 ? signedPercent(s.development.ann_return) : "–"}</td>
                      <td>{s.frozen ? "yes" : "no"}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </>
          )
        }
      </Loaded>
    </>
  );
}
