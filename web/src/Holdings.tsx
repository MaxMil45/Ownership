import { getCompanyHolders, getFamily, getFundHoldings, type FundPosition } from "./api";
import { Name } from "./EventList";
import { compact, count, money } from "./format";
import { biggestMoves, change, changeText, pct, quarterName, usableShareCount, historyCoverage, missingShareCount, topShare, type Change } from "./holdingsText";
import { FamilySplit } from "./FamilySplit";
import { FundProfile } from "./FundProfile";
import { PortfolioMap } from "./OwnershipMap";
import { hashFor } from "./router";
import { ExternalLink, ReceiptLink, Term, useCapped } from "./ui";
import { useAsync } from "./useAsync";
import { useState } from "react";

function ChangeTag({ c }: { c: Change }) {
  const text = changeText(c);
  if (!text) return null;
  const cls = c.kind === "new" || c.kind === "added" ? "buy" : c.kind === "sold" || c.kind === "cut" ? "sell" : "";
  return <span className={`chg ${cls}`}>{text}</span>;
}

/** Bars of one number per quarter, oldest first. */
function QuarterBars({ points, label }: { points: { period: string; v: number }[]; label: (v: number) => string }) {
  const max = Math.max(1, ...points.map((p) => p.v));
  return (
    <div className="qbars" role="img" aria-label={points.map((p) => `${quarterName(p.period)}: ${label(p.v)}`).join(", ")}>
      {points.map((p) => (
        <div key={p.period} className="qbar" title={`${quarterName(p.period)}: ${label(p.v)}`}>
          <div className="qbar-fill" style={{ height: `${Math.max(2, (p.v / max) * 100)}%` }} />
          <div className="qbar-label">{quarterName(p.period).replace(" 20", " '")}</div>
        </div>
      ))}
    </div>
  );
}

/** The company, linked when known; its class when the name appears twice. */
function CompanyName({ r, all }: { r: FundPosition; all: FundPosition[] }) {
  const twice = all.filter((x) => x.issuer_name === r.issuer_name).length > 1;
  const name = r.issuer_cik ? <a href={hashFor("/company", { cik: String(r.issuer_cik) })}>{r.issuer_name}</a> : r.issuer_name;
  return (
    <span>
      {name}
      {twice && <span className="muted"> ({r.class_title})</span>}
    </span>
  );
}

const fundHref = (cik: number, name: string) => hashFor("/lookup", { name, key: `cik:${cik}` });

/** Who owns a company, from the funds' 13F reports. */
export function CompanyHolders({ cik }: { cik: number }) {
  const h = useAsync((s) => getCompanyHolders(cik, s), [cik]);
  const { shown, more } = useCapped(h.data?.holders?.rows ?? [], 10, "managers");
  if (h.error) return <div className="card"><div className="error">{h.error}</div></div>;
  if (!h.data) return <div className="card"><h2>Funds that own it</h2><div className="muted">Loading…</div></div>;
  const d = h.data.holders;
  if (!d) return null;
  const hadPrev = d.prev_period !== null;
  // Only quarters most managers have reported: older ones hold late filers only.
  const { shown: history, sparse, missing } = historyCoverage(d.history, d.period, d.count);
  const out = usableShareCount(d.outstanding?.shares) ? d.outstanding : null;
  const held = out ? (d.shares / out.shares) * 100 : null;
  const top10 = out ? topShare(d.rows, out.shares) : null;
  // Per quarter: the share held when the count is known for every quarter shown, else managers.
  const byShare = history.length > 1 && missing.length === 0;
  return (
    <div className="card">
      <h2>Funds that own it</h2>
      <div className="sub">
        From the <Term id="13f">13F reports</Term> of investment managers with over $100 million: what they held
        on {d.period} ({quarterName(d.period)}). Reports are due 45 days after the quarter ends, so this is
        weeks old by design.
      </div>
      {!out && <p className="muted">{missingShareCount}</p>}
      <p className="lead">
        <strong>{count(d.count)}</strong> managers reported <strong>{compact(d.shares)}</strong> shares worth{" "}
        <strong>{money(d.value_usd)}</strong>
        {out && held !== null ? (
          <>
            : <strong>{pct(held)}</strong> of the {compact(out.shares)} shares outstanding
            {top10 !== null && (
              <>
                {" "}
                (the 10 largest: <strong>{pct(top10)}</strong>)
              </>
            )}
          </>
        ) : null}
        .
        {hadPrev && (
          <>
            {" "}
            Since {quarterName(d.prev_period!)}: <span className="chg buy">{count(d.new_holders)} new</span>,{" "}
            <span className="chg sell">{count(d.sold_out)} sold out</span>.
          </>
        )}
      </p>
      {sparse > 0 && <p className="muted">
        Quarters omitted for low coverage: {sparse}. Each has fewer than a quarter of the current manager count.
      </p>}
      {history.length > 1 && missing.length > 0 && <p className="muted">
        The chart shows manager counts because shares outstanding are unavailable for {missing.map(quarterName).join(", ")}.
      </p>}
      {history.length > 1 && (
        <div>
          <div className="muted">{byShare ? "Share of the company held by funds, per quarter" : "Managers holding it, per quarter"}</div>
          {byShare ? (
            <QuarterBars
              points={history.map((p) => ({ period: p.period, v: (p.shares / (p.outstanding as number)) * 100 }))}
              label={(v) => pct(v)}
            />
          ) : (
            <QuarterBars points={history.map((p) => ({ period: p.period, v: p.holders }))} label={(v) => `${count(v)} managers`} />
          )}
        </div>
      )}
      <table>
        <thead>
          <tr>
            <th>Manager</th>
            <th className="num">Shares</th>
            {out && <th className="num">Of the company</th>}
            <th className="num">Value</th>
            <th className="num">vs {hadPrev ? quarterName(d.prev_period!) : "before"}</th>
            <th>Report</th>
          </tr>
        </thead>
        <tbody>
          {shown.map((r) => (
            <HolderRow key={r.cik} r={r} d={d} out={out} hadPrev={hadPrev} />
          ))}
        </tbody>
      </table>
      {more}
      <TableNote d={d} out={out} />
    </div>
  );
}

type HoldersData = NonNullable<import("./api").CompanyHoldersResponse["holders"]>;

/** One manager's line; a combination report can be opened to see whose accounts it is. */
function HolderRow({ r, d, out, hadPrev }: { r: HoldersData["rows"][number]; d: HoldersData; out: HoldersData["outstanding"]; hadPrev: boolean }) {
  const [open, setOpen] = useState(false);
  return (
    <>
      <tr>
              <td>
                <a href={fundHref(r.cik, r.name)}><Name name={r.name} /></a>
                {r.has_members && (
                  <button type="button" className="link-btn" onClick={() => setOpen(!open)} aria-expanded={open}>
                    {open ? " hide accounts" : " by account"}
                  </button>
                )}
              </td>
              <td className="num">{compact(r.shares)}</td>
              {out && <td className="num">{pct((r.shares / out.shares) * 100)}</td>}
              <td className="num">{money(r.value_usd)}</td>
              <td className="num">
                <ChangeTag c={change(r.shares, r.prev_shares, hadPrev)} />
              </td>
              <td>
                <ReceiptLink url={r.receipt}>{r.filed_on}</ReceiptLink>
              </td>
      </tr>
      {open && (
        <tr>
          <td colSpan={out ? 6 : 5}>
            <FamilySplit cik={r.cik} issuer={d.cik} />
          </td>
        </tr>
      )}
    </>
  );
}

function TableNote({ d, out }: { d: HoldersData; out: HoldersData["outstanding"] }) {
  return (
      <div className="muted">
        Shares of every class added together; options left out. Index funds show up large because they hold
        everything: a big holder is not a bet on the company. Filings that reported values in thousands by mistake
        are put right against what other managers reported.
        {out && (
          <>
            {" "}
            Shares outstanding: {compact(out.shares)} as of {out.as_of}, from the company's{" "}
            <ExternalLink url={out.receipt}>
              {out.concept.startsWith("cover:")
                ? "report cover page (all share classes)"
                : out.concept.startsWith("dei:")
                  ? "report cover page"
                  : "balance sheet"}
            </ExternalLink>
            . Funds together can hold more than 100%: shares lent out are reported by the lender and by whoever bought
            them from the borrower.
          </>
        )}
        {d.left_out > 0 && (
          <>
            {" "}
            {count(d.left_out)} report{d.left_out === 1 ? "" : "s"} left out: the share count as filed cannot be right
            (its value per share is far from what other managers reported).
          </>
        )}
        {d.rows.some((r) => r.has_members) && (
          <>
            {" "}
            "By account" splits a combination report by the managers it names: one line of the report is for one
            manager or one shared list, so nothing is counted twice.
          </>
        )}
      </div>
  );
}

function PositionTable({ rows, hadPrev }: { rows: FundPosition[]; hadPrev: boolean }) {
  return (
    <table>
      <thead>
        <tr>
          <th>Company</th>
          <th>Class</th>
          <th className="num">Shares</th>
          <th className="num">Of the company</th>
          <th className="num">Value</th>
          <th className="num">Change</th>
        </tr>
      </thead>
      <tbody>
        {rows.map((r, i) => (
          <tr key={i}>
            <td>
              {r.issuer_cik ? <a href={hashFor("/company", { cik: String(r.issuer_cik) })}>{r.issuer_name}</a> : r.issuer_name}
            </td>
            <td className="muted">
              {r.class_title}
              {r.put_call ? ` (${r.put_call.toLowerCase()} option)` : ""}
              {r.share_type === "PRN" ? " (bond, principal)" : ""}
            </td>
            <td className="num">
              {compact(r.shares)}
              {r.shares_suspect && (
                <span className="muted" title="The share count as filed cannot be right: its value per share is far from what other managers reported.">
                  {" "}
                  (as filed?)
                </span>
              )}
            </td>
            <td className="num">{r.pct_of_company !== null ? pct(r.pct_of_company) : ""}</td>
            <td className="num">{money(r.value_usd)}</td>
            <td className="num">
              <ChangeTag c={change(r.shares, r.prev_shares, hadPrev)} />
            </td>
          </tr>
        ))}
      </tbody>
    </table>
  );
}

/** What a fund holds, from its latest 13F report. */
export function FundHoldings({ cik }: { cik: number }) {
  const f = useAsync((s) => getFundHoldings(cik, s), [cik]);
  if (f.error) return <div className="error">{f.error}</div>;
  if (!f.data) return <div className="muted">Reading their 13F reports…</div>;
  const d = f.data.fund;
  if (!d) return null;
  const hadPrev = d.prev_period !== null;
  const held = d.rows.filter((r) => r.shares > 0);
  const sold = d.rows.filter((r) => r.shares === 0);
  const moves = biggestMoves(d.rows, hadPrev);
  const top10 = held.slice(0, 10).reduce((a, r) => a + r.value_usd, 0);
  return (
    <>
      <h2>Holdings (Form 13F)</h2>
      <p className="lead">
        On {d.period} ({quarterName(d.period)}) they reported <strong>{count(d.positions)}</strong> holdings worth{" "}
        <strong>{money(d.value_usd)}</strong>
        {d.value_usd > 0 && held.length >= 10 && <>; the ten largest are {Math.round((top10 / d.value_usd) * 100)}% of it</>}
        . Filed {d.filed_on} · <ReceiptLink url={d.receipt}>the filing</ReceiptLink>
        {d.periods.length > 1 && (
          <>
            {" "}
            · <a href={hashFor("/funds/compare", { cik: String(cik) })}>Compare two quarters</a>
          </>
        )}
      </p>
      <PortfolioMap rows={d.rows} total={d.value_usd} hadPrev={hadPrev} prevName={d.prev_period ? quarterName(d.prev_period) : null} />
      {d.periods.length > 1 && (
        <div>
          <div className="muted">Reported value, per quarter</div>
          <QuarterBars
            points={[...d.periods].reverse().map((p) => ({ period: p.period, v: p.value_usd }))}
            label={(v) => money(v)}
          />
        </div>
      )}
      {hadPrev && (moves.buys.length > 0 || moves.sells.length > 0) && (
        <div className="grid2">
          <div>
            <h3>Largest buys since {quarterName(d.prev_period!)}</h3>
            <ul className="moves">
              {moves.buys.map((m, i) => (
                <li key={i}>
                  <CompanyName r={m.row} all={d.rows} />
                  <ChangeTag c={m.change} />
                  <span className="num">about {money(m.dollars)}</span>
                </li>
              ))}
            </ul>
          </div>
          <div>
            <h3>Largest sales since {quarterName(d.prev_period!)}</h3>
            <ul className="moves">
              {moves.sells.map((m, i) => (
                <li key={i}>
                  <CompanyName r={m.row} all={d.rows} />
                  <ChangeTag c={m.change} />
                  <span className="num">about {money(-m.dollars)}</span>
                </li>
              ))}
            </ul>
          </div>
        </div>
      )}
      <FundProfile cik={cik} />
      <FundFamily cik={cik} period={d.period} />

      <h3>Largest holdings</h3>
      <PositionTable rows={held.slice(0, 25)} hadPrev={hadPrev} />
      {held.length > 25 && (
        <details className="table-view">
          <summary>All {count(Math.min(held.length, 200))} shown here{d.positions > 200 ? ` (of ${count(d.positions)})` : ""}</summary>
          <PositionTable rows={held.slice(25)} hadPrev={hadPrev} />
        </details>
      )}
      {sold.length > 0 && (
        <details className="table-view">
          <summary>Sold out since {quarterName(d.prev_period!)}: {count(sold.length)}</summary>
          <PositionTable rows={sold} hadPrev={hadPrev} />
        </details>
      )}
      <div className="muted">
        A 13F lists what a manager held at the quarter end, not when they traded or why. Buys and sales are the
        change in shares between two reports, valued at this quarter's price: an estimate. Short positions are
        not reported.
      </div>
    </>
  );
}

/** A combination report split by whose accounts it is, when the report says. */
function FundFamily({ cik, period }: { cik: number; period: string }) {
  const f = useAsync((s) => getFamily(cik, undefined, s), [cik, period]);
  if (!f.data?.family) return null;
  return (
    <>
      <h3>Whose accounts</h3>
      <FamilySplit cik={cik} />
    </>
  );
}
