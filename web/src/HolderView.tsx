import { getHolderView, type HolderLine } from "./api";
import { Name } from "./EventList";
import { compact, count, today } from "./format";
import { dateLabel, pct, sourceLabel, yearsBetween } from "./holdingsText";
import { hashFor } from "./router";
import { ReceiptLink, Term, useCapped } from "./ui";
import { useAsync } from "./useAsync";

function Line({ l, now }: { l: HolderLine; now: string }) {
  const cik = l.ciks[0];
  return (
    <tr>
      <td>
        {cik !== undefined ? <a href={hashFor("/lookup", { name: l.name, key: `cik:${cik}` })}><Name name={l.name} /></a> : <Name name={l.name} />}
        {l.roles && <div className="muted">{l.roles}</div>}
        {l.linked_by === "cik+name" && <div className="muted">joined by name: a 13G gives no SEC number</div>}
      </td>
      <td className="num">{compact(l.shares)}</td>
      <td>
        <ul className="srcs">
          {l.sources.map((s, i) => {
            const age = yearsBetween(s.as_of, now);
            return (
              <li key={`${s.kind}-${s.as_of}-${i}`} className={age >= 2 ? "old" : undefined}>
                <strong>{sourceLabel(s.kind)}</strong> {dateLabel(s.kind)} {s.as_of}
                {s.shares !== null && <>: {compact(s.shares)} shares</>}
                {s.percent !== null && <> ({pct(s.percent)}{s.kind === "13f" ? " of the company" : " of the class"})</>}
                {s.kind === "form4" && <span className="muted"> · {s.detail}</span>}
                {s.kind !== "13f" && s.kind !== "form4" && <span className="muted"> · {s.detail}</span>}{" "}
                <ReceiptLink url={s.receipt}>filing</ReceiptLink>
                {i === 0 && l.sources.length > 1 && <span className="chg"> newest</span>}
                {age >= 2 && <span className="muted"> · {age} years old</span>}
              </li>
            );
          })}
        </ul>
      </td>
    </tr>
  );
}

/** Every filing that says who holds a company, one line per investor. */
export function HolderView({ cik }: { cik: number }) {
  const h = useAsync((s) => getHolderView(cik, s), [cik]);
  const { shown, more } = useCapped(h.data?.holders?.rows ?? [], 10, "holders");
  if (h.error) return <div className="card"><div className="error">{h.error}</div></div>;
  if (!h.data) return <div className="card"><h2>Who holds it</h2><div className="muted">Loading…</div></div>;
  const d = h.data.holders;
  if (!d) return null;
  const now = today();
  return (
    <div className="card">
      <h2>Who holds it</h2>
      <div className="sub">
        Every kind of filing that says who holds a company, in one list: <Term id="13f">13F reports</Term> of
        managers, <Term id="13d">13D</Term> and <Term id="13g">13G</Term> stakes over 5%, and every non-derivative
        holding line insiders reported on Forms 3, 4 and 5. One line per investor, largest single line first, with
        each source and its date: the numbers differ because the dates and the rules differ.
      </div>
      <p className="lead">
        {count(d.managers_13f)} managers reported it
        {d.period ? ` (${d.period})` : ""}; {count(d.stakes_listed)} hold a stake over 5% on file
        {d.stakes_exited > 0 ? ` (${count(d.stakes_exited)} more fell below 5%)` : ""}; {count(d.insiders_listed)} insiders
        reported owning shares in the last three years. {count(d.total_lines)} lines in all, the largest first.
      </p>
      {(d.insider_details_missing ?? 0) > 0 && (
        <div className="muted">
          Note: {count(d.insider_details_missing ?? 0)} Form 3/4/5{" "}
          {(d.insider_details_missing ?? 0) === 1 ? "filing has" : "filings have"} not been reloaded with share
          classes, indirect-ownership notes and holding-only rows yet, so the insider list is not complete.
        </div>
      )}
      <table>
        <thead>
          <tr>
            <th>Holder</th>
            <th className="num">Most reported</th>
            <th>What the filings say</th>
          </tr>
        </thead>
        <tbody>
          {shown.map((l, i) => (
            <Line key={`${l.name}-${i}`} l={l} now={now} />
          ))}
        </tbody>
      </table>
      {more}
      <div className="muted">
        Percent of a 13F line is of the company's shares outstanding; percent of a 13D or 13G is of the class the
        filer named. For insiders (Forms 3, 4 and 5), each share class, direct holding, and indirect holding (such as
        a trust or spouse) is shown on its own line with its own date — never added together. A holding row uses the
        filing's period of report as its date. A balance of 0 removes only that line; value-only holdings are not
        shown as 0; derivatives are stored but not listed as shares held. If a later filing by the same owner reports
        the same share class without repeating a line, that line stays visible and is marked &ldquo;not repeated in
        the later filing&rdquo; rather than treated as current. Only filings from the last three years are included.
        A loaded amendment updates trade rows via its link and keeps untouched holding rows from the original so a
        partial amendment does not hide other classes or trusts; a joint filing is listed under the first owner named
        on the filing. Lines are joined only by the same SEC number, or by exactly the same name for a 13G (it gives
        no number); funds of one family (BlackRock&apos;s, Vanguard&apos;s) are separate lines until the investor
        registry links them.
      </div>
    </div>
  );
}
