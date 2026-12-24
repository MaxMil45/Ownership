import { useState } from "react";
import { getInterlocks } from "./api";
import { Name } from "./EventList";
import { count } from "./format";
import { interlocksSummary } from "./networkLayout";
import { hashFor } from "./router";
import { ReceiptLink, Term } from "./ui";
import { useAsync } from "./useAsync";

const INITIAL_INTERLOCKS = 10;

/**
 * Other companies that share a current director or officer with this company,
 * from Forms 3/4/5 filed in the last 18 months (`GET /v1/network/interlocks`).
 */
export function BoardInterlocksCard({
  cik,
  alwaysShow = false,
  showNetworkLink = true,
}: {
  cik: number;
  /** When true (on the Network page), still renders the card when there are 0 interlocks. */
  alwaysShow?: boolean;
  showNetworkLink?: boolean;
}) {
  const req = useAsync((s) => getInterlocks(cik, s), [cik]);
  const [showAll, setShowAll] = useState(false);

  if (req.error) return <div className="error">Board interlocks: {req.error}</div>;
  if (!req.data) {
    return alwaysShow ? (
      <div className="card">
        <h2>
          <Term id="interlock">Board interlocks</Term>
        </h2>
        <div className="muted">Checking shared directors and officers…</div>
      </div>
    ) : null;
  }
  const data = req.data.interlocks;
  if (!data) return null;
  if (!alwaysShow && data.companies.length === 0) return null;

  const shown = showAll ? data.companies : data.companies.slice(0, INITIAL_INTERLOCKS);

  return (
    <div className="card" id="interlocks">
      <div className="card-head">
        <h2>
          <Term id="interlock">Board interlocks</Term>
        </h2>
        {showNetworkLink && (
          <a href={hashFor("/network", { cik: String(cik) })}>Explore full network →</a>
        )}
      </div>
      <div className="sub">{interlocksSummary(data)}</div>
      {data.companies.length > 0 && (
        <>
          <table className="interlock-table">
            <thead>
              <tr>
                <th>Connected company</th>
                <th className="num">Shared</th>
                <th>Directors / officers in common (here → there)</th>
              </tr>
            </thead>
            <tbody>
              {shown.map((co) => (
                <tr key={co.cik}>
                  <td>
                    {co.ticker && <span className="ticker">{co.ticker}</span>}{" "}
                    <a href={hashFor("/company", { cik: String(co.cik) })}><Name name={co.name} /></a>{" "}
                    <a className="muted" href={hashFor("/network", { cik: String(co.cik) })}>
                      (network)
                    </a>
                  </td>
                  <td className="num">{count(co.people.length)}</td>
                  <td>
                    <ul className="interlock-people">
                      {co.people.map((p) => (
                        <li key={p.investor_id}>
                          <a href={hashFor("/lookup", { id: p.investor_id })}><Name name={p.name} /></a>{" "}
                          <a className="muted" href={hashFor("/network", { id: p.investor_id })}>
                            (map)
                          </a>
                          <span className="muted">
                            : {p.role_here} (
                            <ReceiptLink url={p.here_url} accession={p.here_accession}>
                              {p.here_on}
                            </ReceiptLink>
                            ) → {p.role_there} (
                            <ReceiptLink url={p.there_url} accession={p.there_accession}>
                              {p.there_on}
                            </ReceiptLink>
                            )
                          </span>
                        </li>
                      ))}
                    </ul>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
          {data.companies.length > INITIAL_INTERLOCKS && (
            <p>
              <button type="button" className="link-btn" onClick={() => setShowAll(!showAll)}>
                {showAll ? "Show fewer" : `Show all ${count(data.companies.length)} connected companies`}
              </button>
            </p>
          )}
        </>
      )}
      <div className="muted">
        Uses each person's latest Form 3/4/5 filed within 18 months; entities and partnerships are left out. Sitting on
        several boards is common and does not by itself show coordination.
      </div>
    </div>
  );
}
