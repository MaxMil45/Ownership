import { useState } from "react";
import { getOwnershipChanges, type QuarterChange, type QuarterMover } from "./api";
import { compact, count } from "./format";
import { pct, quarterName } from "./holdingsText";
import { hashFor } from "./router";
import { useAsync } from "./useAsync";

const SHOWN = 8;

function Movers({ list, sign }: { list: QuarterMover[]; sign: 1 | -1 }) {
  if (list.length === 0) return <div className="muted">None.</div>;
  return (
    <ul className="moves">
      {list.map((m) => (
        <li key={m.cik}>
          <a href={hashFor("/lookup", { name: m.name, key: `cik:${m.cik}` })}>{m.name}</a>
          <span className={sign > 0 ? "chg buy" : "chg sell"}>
            {sign > 0 ? "+" : "-"}
            {compact(Math.abs(m.after - m.before))}
          </span>
          {m.family_size > 1 && <span className="muted">{count(m.family_size)} related managers</span>}
          <span className="muted">
            {m.before === 0 ? "new" : m.after === 0 ? "closed" : `${compact(m.before)} to ${compact(m.after)}`}
          </span>
        </li>
      ))}
    </ul>
  );
}

function Row({ q, open, onToggle }: { q: QuarterChange; open: boolean; onToggle: () => void }) {
  const net = q.bought_shares - q.sold_shares;
  const hasChange = q.prev_period !== null;
  return (
    <>
      <tr>
        <td>
          <button type="button" className="linkish" onClick={onToggle} aria-expanded={open} disabled={!hasChange}>
            {open ? "▾" : "▸"} {quarterName(q.period)}
          </button>
        </td>
        <td className="num">{count(q.holders)}</td>
        <td className="num">{compact(q.shares)}</td>
        <td className="num">{q.outstanding ? pct((q.shares / q.outstanding) * 100) : ""}</td>
        <td className="num">{hasChange ? count(q.new_holders) : ""}</td>
        <td className="num">{hasChange ? count(q.closed_holders) : ""}</td>
        <td className="num">
          {hasChange ? (
            <span className={net >= 0 ? "chg buy" : "chg sell"}>
              {net >= 0 ? "+" : "-"}
              {compact(Math.abs(net))}
            </span>
          ) : (
            ""
          )}
        </td>
      </tr>
      {open && hasChange && (
        <tr>
          <td colSpan={7}>
            <div className="grid2">
              <div>
                <h3>Biggest buyers in {quarterName(q.period)}</h3>
                <Movers list={q.top_buyers} sign={1} />
                <div className="muted">
                  {count(q.increased)} managers added to it, {count(q.new_holders)} opened a position.
                </div>
              </div>
              <div>
                <h3>Biggest sellers in {quarterName(q.period)}</h3>
                <Movers list={q.top_sellers} sign={-1} />
                <div className="muted">
                  {count(q.decreased)} managers cut it, {count(q.closed_holders)} closed it.
                </div>
              </div>
            </div>
          </td>
        </tr>
      )}
    </>
  );
}

/** How the funds' ownership of a company changed, quarter by quarter. */
export function OwnershipOverTime({ cik }: { cik: number }) {
  const [families, setFamilies] = useState(false);
  const r = useAsync((s) => getOwnershipChanges(cik, families, s), [cik, families]);
  const [all, setAll] = useState(false);
  const [openAt, setOpenAt] = useState<string | null>(null);
  if (r.error) return <div className="card"><div className="error">{r.error}</div></div>;
  if (!r.data) return null;
  const d = r.data.changes;
  if (!d || d.quarters.length < 2) return null;
  const newest = [...d.quarters].reverse();
  const shown = all ? newest : newest.slice(0, SHOWN);
  const open = openAt ?? newest[0]?.period ?? null;
  return (
    <div className="card">
      <h2>How fund ownership changed</h2>
      <div className="sub">
        Quarter by quarter, from the 13F reports: how many managers held it, how many shares, how many opened or closed
        a position, and the net shares bought (+) or sold (-). Click a quarter for the biggest buyers and sellers.
      </div>
      <label>
        <input type="checkbox" checked={families} onChange={(e) => setFamilies(e.target.checked)} /> Add fund families
        together (managers whose 13F reports include each other's holdings)
      </label>
      <table>
        <thead>
          <tr>
            <th>Quarter end</th>
            <th className="num">{families ? "Holders" : "Managers"}</th>
            <th className="num">Shares held</th>
            <th className="num">Of the company</th>
            <th className="num">Opened</th>
            <th className="num">Closed</th>
            <th className="num">Net shares</th>
          </tr>
        </thead>
        <tbody>
          {shown.map((q) => (
            <Row key={q.period} q={q} open={open === q.period} onToggle={() => setOpenAt(open === q.period ? "" : q.period)} />
          ))}
        </tbody>
      </table>
      {newest.length > SHOWN && (
        <p>
          <button type="button" onClick={() => setAll(!all)}>
            {all ? "Show fewer quarters" : `Show all ${count(newest.length)} quarters`}
          </button>
        </p>
      )}
      <div className="muted">
        A 13F shows quarter ends only. A manager that skipped a report looks like one that closed a position and later
        opened it again, and the first quarters of the history have fewer managers reporting. Shares only (no options),
        all share classes added together, share counts that cannot be right left out. "Net shares" is what the managers
        that changed their holding added minus what they removed: it says nothing about why.
      </div>
    </div>
  );
}
