import { useState } from "react";
import { getFiling, type AsOfRow, type FilingResponse, type LinkedRow } from "../api";
import { changeLines, codeLabel, fieldLabel, fieldValue, ownerText } from "../asOfText";
import { amendmentRows, amendmentText, fingerprintText, kindLabel, publicText, rowSummary, sourceText } from "../filingText";
import { count, daysBefore, ruleLabel } from "../format";
import { hashFor, type Route } from "../router";
import { ExternalLink, Loaded, Term } from "../ui";
import { useAsync } from "../useAsync";

function FilingRef({ accession, knownOn }: { accession: string; knownOn?: string }) {
  return (
    <>
      <a href={hashFor("/filing", { accession })}>{accession}</a>
      {knownOn && <span className="muted"> (public {knownOn})</span>}
    </>
  );
}

/** A row's link to the row it replaced, or to the row that replaced it, with each change. */
function Linked({ self, l, replaces }: { self: AsOfRow; l: LinkedRow; replaces: boolean }) {
  const [before, after] = replaces ? [l.row, self] : [self, l.row];
  return (
    <div className="small">
      {replaces ? "Replaces a row of " : "Replaced by "}
      <FilingRef accession={l.row.accession} knownOn={l.row.receipt.known_on} />
      {l.changed.length === 0 ? (
        <span className="muted">: same values</span>
      ) : (
        <ul className="plain">
          {changeLines(before, after, l.changed).map((line) => (
            <li key={line}>{line}</li>
          ))}
        </ul>
      )}
    </div>
  );
}

function RowsTable({ f }: { f: FilingResponse }) {
  const [filter, setFilter] = useState("");
  const { visible, changed, counts } = amendmentRows(f.rows, filter);
  return (
    <>
      {changed > 0 && (
        <>
          <div className="filters">
            <label>
              Compare linked rows
              <select value={filter} onChange={(e) => setFilter(e.target.value)}>
                <option value="">All rows ({count(f.rows.length)})</option>
                <option value="*">Any changed field ({count(changed)})</option>
                {[...counts].map(([field, n]) => (
                  <option key={field} value={field}>{fieldLabel(field)} ({count(n)})</option>
                ))}
              </select>
            </label>
            <span role="status">Showing {count(visible.length)} of {count(f.rows.length)} rows</span>
          </div>
          <p className="small muted">
            Changes compare each row with its previous or next linked version. A row can have several changes.
            Reordered rows can look like corrections. Check the linked filings.
          </p>
        </>
      )}
      <Rows rows={visible} />
    </>
  );
}

function Rows({ rows }: { rows: FilingResponse["rows"] }) {
  return (
    <table>
      <caption className="sr-only">Transaction rows and changes in linked filings</caption>
      <thead>
        <tr>
          <th scope="col" className="num">
            Row
          </th>
          <th scope="col">Insider</th>
          <th scope="col">Trade</th>
          <th scope="col">Date</th>
          <th scope="col" className="num">
            Shares
          </th>
          <th scope="col" className="num">
            Price
          </th>
          <th scope="col" className="num">
            Holding after
          </th>
          <th scope="col">Linked versions</th>
        </tr>
      </thead>
      <tbody>
        {rows.map(({ row, replaces, replaced_by }) => {
          return (
            <tr key={row.id}>
              <td className="num">{row.row + 1}</td>
              <th scope="row">
                {ownerText(row.owner_name, row.owner_cik)}
                <div className="muted small">
                  {fieldValue(row, "direct_indirect")}
                  {row.derivative ? ", option or derivative" : ""}
                </div>
              </th>
              <td>{codeLabel(row.code)}</td>
              <td>{row.transaction_date}</td>
              <td className="num">{fieldValue(row, "shares")}</td>
              <td className="num">{fieldValue(row, "price")}</td>
              <td className="num">{fieldValue(row, "shares_after")}</td>
              <td>
                {replaces && <Linked self={row} l={replaces} replaces />}
                {replaced_by ? (
                  <Linked self={row} l={replaced_by} replaces={false} />
                ) : (
                  <span className="muted small">Stands as filed{replaces ? " (this version)" : ""}</span>
                )}
              </td>
            </tr>
          );
        })}
      </tbody>
    </table>
  );
}

function HeldRows({ rows }: { rows: AsOfRow[] }) {
  return (
    <table>
      <caption className="sr-only">An amendment's rows as filed, not applied to the ledger</caption>
      <thead>
        <tr>
          <th scope="col" className="num">
            Row
          </th>
          <th scope="col">Insider</th>
          <th scope="col">Trade</th>
          <th scope="col">Date</th>
          <th scope="col" className="num">
            Shares
          </th>
          <th scope="col" className="num">
            Holding after
          </th>
        </tr>
      </thead>
      <tbody>
        {rows.map((r) => (
          <tr key={r.row}>
            <td className="num">{r.row + 1}</td>
            <th scope="row">{ownerText(r.owner_name, r.owner_cik)}</th>
            <td>{codeLabel(r.code)}</td>
            <td>{r.transaction_date}</td>
            <td className="num">{fieldValue(r, "shares")}</td>
            <td className="num">{fieldValue(r, "shares_after")}</td>
          </tr>
        ))}
      </tbody>
    </table>
  );
}

function View({ f }: { f: FilingResponse }) {
  const fingerprint = fingerprintText(f);
  const summary = rowSummary(f);
  const prior = f.known_on > "2001-01-01" ? daysBefore(f.known_on, 1) : null;
  return (
    <>
      <div style={{ marginBottom: 12 }}>
        <h2 style={{ fontSize: 20 }}>
          {f.form_type} · {f.accession}
        </h2>
        <div className="sub">
          {kindLabel(f.kind)}
          {f.issuer_cik !== null && (
            <>
              {" "}
              about{" "}
              <a href={hashFor("/company", { cik: String(f.issuer_cik) })}>
                {f.issuer_name ?? `CIK ${f.issuer_cik}`}
                {f.ticker ? ` (${f.ticker})` : ""}
              </a>
            </>
          )}
        </div>
      </div>

      <div className="card">
        <h2>When it became public</h2>
        <p>
          <strong>{publicText(f)}</strong>. <Term id="known_on" /> is this day: anything the app works out from this filing
          counts from then, never from the trade date.
        </p>
        {f.kind === "ownership" && f.issuer_cik !== null && (
          <p className="small">
            Compare the company's loaded insider filings at the end of each New York day.{" "}
            {prior && (
              <>
                <a href={hashFor("/company", { cik: String(f.issuer_cik), as_of: prior })}>
                  Day before ({prior})
                </a>{" · "}
              </>
            )}
            <a href={hashFor("/company", { cik: String(f.issuer_cik), as_of: f.known_on })}>
              Public date ({f.known_on})
            </a>
          </p>
        )}
      </div>

      <div className="card">
        <h2>Where this copy comes from</h2>
        <table>
          <caption className="sr-only">Source, storage time and fingerprint of this filing</caption>
          <tbody>
            <tr>
              <th scope="row">Source</th>
              <td>
                {sourceText(f)}
                <div className="small muted" style={{ wordBreak: "break-all" }}>
                  {f.source_url}
                </div>
              </td>
            </tr>
            <tr>
              <th scope="row">Stored by oe</th>
              <td>{f.fetched_at ? `${f.fetched_at.slice(0, 10)} ${f.fetched_at.slice(11, 16)} UTC` : "–"}</td>
            </tr>
            {fingerprint && (
              <tr>
                <th scope="row">Fingerprint</th>
                <td>
                  <code style={{ wordBreak: "break-all" }}>{f.raw_sha256}</code>
                  <div className="small muted">{fingerprint}</div>
                </td>
              </tr>
            )}
            <tr>
              <th scope="row">On sec.gov</th>
              <td>
                <ExternalLink url={f.url}>The filing's folder</ExternalLink>
              </td>
            </tr>
          </tbody>
        </table>
      </div>

      {f.owners.length > 0 && f.kind === "ownership" && (
        <div className="card">
          <h2>Who filed it</h2>
          <ul className="plain">
            {f.owners.map((o) => (
              <li key={o.cik}>
                <a href={hashFor("/lookup", { key: `cik:${o.cik}`, name: o.name })}>{o.name}</a>
                {o.roles ? ` (${o.roles})` : ""}
              </li>
            ))}
          </ul>
        </div>
      )}

      {(f.amends || f.amended_by.length > 0) && (
        <div className="card">
          <h2>Amendments</h2>
          {f.amends && (
            <p>
              This amends{" "}
              {f.amends.original_accession ? <FilingRef accession={f.amends.original_accession} /> : "an earlier report"}:{" "}
              {amendmentText(f.amends)}.
            </p>
          )}
          {f.amended_by.length > 0 && (
            <ul className="plain">
              {f.amended_by.map((a) => (
                <li key={a.amendment.accession}>
                  Amended by <FilingRef accession={a.amendment.accession} knownOn={a.amendment.known_on} /> ({a.form_type}):{" "}
                  {amendmentText(a)}.
                </li>
              ))}
            </ul>
          )}
          <p className="small muted">
            The ledger never overwrites a row: an amendment that restates a report adds new rows that point at the old
            ones, and one that does not is kept aside with the reason.
          </p>
        </div>
      )}

      {(f.rows.length > 0 || f.held_rows.length > 0) && (
        <div className="card">
          <h2>What it says</h2>
          {summary && <p className="sub">{summary}</p>}
          {f.rows.length > 0 && <RowsTable key={f.accession} f={f} />}
          {f.held_rows.length > 0 && <HeldRows rows={f.held_rows} />}
        </div>
      )}

      {f.sections.map((s) => (
        <div className="card" key={s.title}>
          <h2>{s.title}</h2>
          <table>
            <thead>
              <tr>
                {s.columns.map((c) => (
                  <th scope="col" key={c}>
                    {c}
                  </th>
                ))}
              </tr>
            </thead>
            <tbody>
              {s.rows.map((r, i) => (
                <tr key={i}>
                  {r.map((cell, j) => (j === 0 ? <th scope="row" key={j}>{cell}</th> : <td key={j}>{cell}</td>))}
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      ))}

      <div className="card">
        <h2>Events that cite it ({count(f.events.length)})</h2>
        {f.events.length === 0 ? (
          <p className="muted">No event in the events list uses this filing as a receipt.</p>
        ) : (
          <ul className="plain">
            {f.events.map((e) => (
              <li key={e.key}>
                {e.known_on ?? "–"} · {ruleLabel(e.rule_id)} (<code>{e.rule_id}</code>): {e.headline}
              </li>
            ))}
          </ul>
        )}
      </div>
    </>
  );
}

export function Filing({ route }: { route: Route }) {
  const acc = (route.params.accession ?? "").trim();
  const valid = /^\d{10}-\d{2}-\d{6}$/.test(acc);
  const state = useAsync((s) => (valid ? getFiling(acc, s) : Promise.resolve(null)), [acc]);
  if (!valid) return <div className="notice">Open a filing from any receipt in the app (its accession number).</div>;
  return <Loaded state={state}>{(f) => f && <View f={f} />}</Loaded>;
}
