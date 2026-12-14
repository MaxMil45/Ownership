import {
  getLab,
  getLabRecommendations,
  getLabStrategy,
  type LabRecommendation,
  type LabRun,
  type LabStrategyDetail,
} from "../api";
import { hashFor, type Route } from "../router";
import { receiptAccession, flagOrder, intervalText, intervalVerdict, resultSentence, signedPercent, TIER_NOTES, tierWords } from "../labText";
import { Loaded } from "../ui";
import { useAsync } from "../useAsync";

function Tier({ tier }: { tier: string }) {
  return (
    <span className={tier === "retired" ? "tag warn" : "tag"} title={TIER_NOTES[tier] ?? ""}>
      {tier} · {tierWords(tier)}
    </span>
  );
}

function Row({ r }: { r: LabRecommendation }) {
  const flags = [...r.against].sort((a, b) => flagOrder(a.severity) - flagOrder(b.severity));
  return (
    <div className="card" style={r.serious ? { borderColor: "var(--bad-text)" } : undefined}>
      <h3 style={{ marginTop: 0 }}>
        <a href={hashFor("/company", { cik: String(r.issuer_cik) })}>{r.name ?? `CIK ${r.issuer_cik}`}</a>
        {r.ticker && <span className="muted"> {r.ticker}</span>} <Tier tier={r.best_tier} />
      </h3>
      {r.evidence.length > 0 && (
        <ul>
          {r.evidence.map((e) => (
            <li key={e}>{e}</li>
          ))}
        </ul>
      )}
      <p className="muted" style={{ marginBottom: 4 }}>
        Picked by:
      </p>
      <ul>
        {r.picks.map((p) => (
          <li key={p.hash + p.receipt}>
            <a href={hashFor("/lab", { hash: p.hash })}>{p.strategy}</a> · filed {p.known_on} ·{" "}
            {receiptAccession(p.receipt) ? (
              <a href={hashFor("/filing", { accession: p.receipt })}>filing</a>
            ) : (
              "no single filing"
            )}
            {p.change_since_entry !== null && <> · {signedPercent(p.change_since_entry)} since the first close after it</>}
            {p.excess_lo !== null && (
              <> · past edge vs random companies, low end {signedPercent(p.excess_lo)} a year</>
            )}
            {p.forward && <> · {p.forward}</>}
          </li>
        ))}
      </ul>
      {flags.length > 0 && (
        <>
          <p className="muted" style={{ marginBottom: 4 }}>
            Against it:
          </p>
          <ul>
            {flags.map((f) => (
              <li key={f.text}>
                {f.severity === "serious" && <strong>Serious: </strong>}
                {f.text}
              </li>
            ))}
          </ul>
        </>
      )}
    </div>
  );
}

function RunBlock({ title, run }: { title: string; run: LabRun | null }) {
  if (!run) return null;
  const r = run.result;
  const verdict = intervalVerdict(r.excess_placebo);
  return (
    <div className="card">
      <h3 style={{ marginTop: 0 }}>{title}</h3>
      <p>{resultSentence(r)}</p>
      <table>
        <tbody>
          <tr>
            <th scope="row">Against random same-size companies</th>
            <td>{intervalText(r.excess_placebo)}</td>
          </tr>
          <tr>
            <th scope="row">Against the S&amp;P 500</th>
            <td>{intervalText(r.excess_spy)}</td>
          </tr>
          <tr>
            <th scope="row">Trades</th>
            <td>{r.headline.trades}</td>
          </tr>
          <tr>
            <th scope="row">Worst drop</th>
            <td>{signedPercent(r.headline.max_drawdown)}</td>
          </tr>
          <tr>
            <th scope="row">Signals with no price</th>
            <td>{signedPercent(r.unpriceable_share, 0).replace("+", "")}</td>
          </tr>
        </tbody>
      </table>
      {r.fragile_to_delistings && (
        <p className="muted">Fragile: if the companies missing from the price file went to zero, this would not hold.</p>
      )}
      {verdict !== "above" && <p className="muted">Not a measurable edge.</p>}
      <details className="table-view">
        <summary>Years</summary>
        <table>
          <thead>
            <tr>
              <th>Year</th>
              <th>Strategy</th>
              <th>S&amp;P 500</th>
              <th>Random companies</th>
            </tr>
          </thead>
          <tbody>
            {r.per_year.map((y) => (
              <tr key={y.year}>
                <td>{y.year}</td>
                <td className="num">{signedPercent(y.strategy)}</td>
                <td className="num">{signedPercent(y.spy)}</td>
                <td className="num">{signedPercent(y.placebo)}</td>
              </tr>
            ))}
          </tbody>
        </table>
      </details>
    </div>
  );
}

function Detail({ d }: { d: LabStrategyDetail }) {
  return (
    <>
      <p>
        <a href="#/lab">← All strategies</a>
      </p>
      <h2>{d.name}</h2>
      <p>
        <Tier tier={d.tier} /> {d.frozen && <span className="tag">frozen: paper trading ({d.paper_rows} picks logged)</span>}
      </p>
      {d.chain_problems.length > 0 && (
        <div className="error">
          The paper book's chain is broken: {d.chain_problems.join("; ")}
        </div>
      )}
      <RunBlock title="Development years" run={d.development} />
      <RunBlock title="Held-back years (one look)" run={d.holdout} />
      <details className="table-view">
        <summary>The rule, as written</summary>
        <pre>{JSON.stringify(d.definition, null, 2)}</pre>
      </details>
    </>
  );
}

export function Lab({ route }: { route: Route }) {
  const hash = route.params.hash;
  const overview = useAsync((s) => getLab(s), []);
  const recs = useAsync((s) => getLabRecommendations(s), []);
  const detail = useAsync((s) => (hash ? getLabStrategy(hash, s) : Promise.resolve(null)), [hash]);
  if (hash) {
    return (
      <Loaded state={detail}>
        {(d) => (d ? <Detail d={d} /> : <div className="muted">No strategy.</div>)}
      </Loaded>
    );
  }
  return (
    <>
      <Loaded state={recs}>
        {(r) => (
          <>
            <div className="notice">{r.sentence}</div>
            <h2>Worth a look</h2>
            <p>{r.heading}</p>
            {r.stale && (
              <p className="error">
                The price file ends {r.price_end}, {r.price_age_days} days ago. Import a fresh one before reading this list.
              </p>
            )}
            {r.rows.map((x) => (
              <Row key={x.issuer_cik} r={x} />
            ))}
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
        )}
      </Loaded>
      <h2>Strategies</h2>
      <Loaded state={overview}>
        {(o) => (
          <>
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
                    <td>{s.frozen ? "yes" : "no"}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </>
        )}
      </Loaded>
    </>
  );
}
