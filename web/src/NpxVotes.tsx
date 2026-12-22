// "How funds and managers voted" (Form N-PX, ADR 0021), on a company page and
// on a fund's or manager's page. Votes as filed; funds and managers are shown
// side by side and never added.

import { useState } from "react";
import {
  getCompanyVotes,
  getFilerVotes,
  getMatterVotes,
  type FilerVote,
  type VoteMatter,
  type VoteMeeting,
  type VoteTally,
} from "./api";
import { count } from "./format";
import {
  againstManagement,
  againstShare,
  choiceText,
  forShare,
  GROUP_LABELS,
  managementLabel,
  proposerText,
  reportsText,
  seasonLabel,
  shareText,
  splitMeetings,
} from "./npxText";
import { hashFor } from "./router";
import { ExternalLink, Loaded, ReceiptLink, Term } from "./ui";
import { useAsync } from "./useAsync";

function SeasonPicker({ seasons, season, onPick }: { seasons: number[]; season: number; onPick: (s: number) => void }) {
  if (seasons.length < 2) return <div className="sub">Meetings from {seasonLabel(season)}.</div>;
  return (
    <label className="sub">
      Meetings from{" "}
      <select value={season} onChange={(e) => onPick(Number(e.target.value))}>
        {seasons.map((s) => (
          <option key={s} value={s}>
            {seasonLabel(s)}
          </option>
        ))}
      </select>
    </label>
  );
}

function TallyCells({ t }: { t: VoteTally | null }) {
  if (!t) {
    return (
      <td className="num muted" colSpan={3}>
        –
      </td>
    );
  }
  return (
    <>
      <td className="num">{shareText(forShare(t))}</td>
      <td className="num">{shareText(againstShare(t))}</td>
      <td className="num">{shareText(againstManagement(t))}</td>
    </>
  );
}

function TallyHead({ first }: { first: string }) {
  return (
    <thead>
      <tr>
        <th rowSpan={2}>{first}</th>
        <th colSpan={3}>Funds: share of shares voted</th>
        <th colSpan={3}>Managers: share of shares voted</th>
      </tr>
      <tr>
        <th className="num">For</th>
        <th className="num">Against or withheld</th>
        <th className="num">Against management</th>
        <th className="num">For</th>
        <th className="num">Against or withheld</th>
        <th className="num">Against management</th>
      </tr>
    </thead>
  );
}

function Voters({ matter }: { matter: VoteMatter }) {
  const [against, setAgainst] = useState(false);
  const state = useAsync((s) => getMatterVotes(matter.matter_id, against, s), [matter.matter_id, against]);
  return (
    <div className="npx-voters">
      <label>
        <input type="checkbox" checked={against} onChange={(e) => setAgainst(e.target.checked)} /> Only reports voting mostly
        against management
      </label>
      <Loaded state={state}>
        {(v) => (
          <>
            <div className="sub">
              {count(v.voters_total)} report{v.voters_total === 1 ? "" : "s"}
              {v.voters_total > v.voters.length ? `; the ${v.voters.length} with the most shares` : ""}.
            </div>
            {v.voters.length > 0 && (
              <div className="scroll-x">
                <table>
                  <thead>
                    <tr>
                      <th>Fund or manager</th>
                      <th>Voted</th>
                      <th className="num">Shares</th>
                      <th>Filed</th>
                    </tr>
                  </thead>
                  <tbody>
                    {v.voters.map((r, i) => (
                      <tr key={i}>
                        <td>
                          {r.series_id ? (
                            <a href={hashFor("/fund", { id: r.series_id })}>{r.series_name ?? r.series_id}</a>
                          ) : (
                            <a href={hashFor("/lookup", { name: r.filer_name, key: `cik:${r.filer_cik}` })}>
                              {r.filer_name}
                            </a>
                          )}
                          {r.series_id && <span className="muted"> {r.filer_name}</span>}
                          <span className="muted"> ({r.kind})</span>
                        </td>
                        <td>
                          {choiceText(r)}
                          {managementLabel(r) && <span className="muted"> · {managementLabel(r)}</span>}
                          {r.mgmt_unknown && <span className="muted"> · recommendation column not usable</span>}
                        </td>
                        <td className="num">{count(Math.round(r.for + r.against + r.abstain + r.withhold + r.other))}</td>
                        <td>
                          <ReceiptLink url={r.url}>{r.known_on}</ReceiptLink>
                        </td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            )}
          </>
        )}
      </Loaded>
    </div>
  );
}

function Matters({ cik, meeting }: { cik: number; meeting: VoteMeeting }) {
  const [all, setAll] = useState(false);
  const [open, setOpen] = useState<number | null>(null);
  const full = useAsync(
    (s) => (all ? getCompanyVotes(cik, { meeting: meeting.date }, s) : Promise.resolve(null)),
    [all, cik, meeting.date],
  );
  const matters = full.data?.meetings[0]?.matters ?? meeting.matters;
  return (
    <details>
      <summary>Each matter ({count(meeting.matters_total)})</summary>
      <div className="scroll-x">
        <table>
          <TallyHead first="Matter, as one filer worded it" />
          <tbody>
            {matters.map((m) => (
              <FragmentRow key={m.matter_id} m={m} open={open === m.matter_id} onToggle={() => setOpen(open === m.matter_id ? null : m.matter_id)} />
            ))}
          </tbody>
        </table>
      </div>
      {meeting.matters_total > matters.length && (
        <button type="button" onClick={() => setAll(true)} disabled={all}>
          {all ? "Loading…" : `Show all ${count(meeting.matters_total)}`}
        </button>
      )}
      {full.error && <div className="error">{full.error}</div>}
    </details>
  );
}

function FragmentRow({ m, open, onToggle }: { m: VoteMatter; open: boolean; onToggle: () => void }) {
  const reports = (m.funds?.reports ?? 0) + (m.managers?.reports ?? 0);
  return (
    <>
      <tr>
        <td>
          {m.wording}
          <div className="muted">
            {m.categories.join(", ").toLowerCase() || "no category"} · proposed by: {proposerText(m.by_holder)} ·{" "}
            <button type="button" className="linkish" aria-expanded={open} onClick={onToggle}>
              {open ? "hide" : `who voted (${count(reports)})`}
            </button>
          </div>
        </td>
        <TallyCells t={m.funds} />
        <TallyCells t={m.managers} />
      </tr>
      {open && (
        <tr>
          <td colSpan={7}>
            <Voters matter={m} />
          </td>
        </tr>
      )}
    </>
  );
}

function MeetingBlock({ cik, meeting }: { cik: number; meeting: VoteMeeting }) {
  return (
    <section>
      <h3>Meeting of {meeting.date}</h3>
      <div className="sub">{reportsText(meeting.fund_reports, meeting.manager_reports)}.</div>
      <div className="scroll-x">
        <table>
          <TallyHead first="Kind of matter" />
          <tbody>
            {meeting.groups.map((g) => (
              <tr key={g.group}>
                <td>
                  {GROUP_LABELS[g.group]} <span className="muted">({count(g.matters)})</span>
                </td>
                <TallyCells t={g.funds} />
                <TallyCells t={g.managers} />
              </tr>
            ))}
          </tbody>
        </table>
      </div>
      <Matters cik={cik} meeting={meeting} />
    </section>
  );
}

function MeetingList({ cik, meetings }: { cik: number; meetings: VoteMeeting[] }) {
  const { main, few } = splitMeetings(meetings);
  return (
    <>
      {main.map((m) => (
        <MeetingBlock key={m.date} cik={cik} meeting={m} />
      ))}
      {few.length > 0 && (
        <details>
          <summary>Dates given by only a few reports ({count(few.length)})</summary>
          <div className="muted">
            Each filer types the meeting date. A date with far fewer reports than the others is often a typing mistake
            for another meeting.
          </div>
          {few.map((m) => (
            <MeetingBlock key={m.date} cik={cik} meeting={m} />
          ))}
        </details>
      )}
    </>
  );
}

export function CompanyVotesCard({ cik }: { cik: number }) {
  const [season, setSeason] = useState<number | undefined>(undefined);
  const state = useAsync((s) => getCompanyVotes(cik, { season }, s), [cik, season]);
  return (
    <div className="card">
      <h2>
        How funds and managers voted <span className="sub">(<Term id="npx">Form N-PX</Term>)</span>
      </h2>
      <Loaded state={state}>
        {(v) =>
          v.season === null || v.meetings.length === 0 ? (
            <div className="empty">
              {v.coverage.length === 0
                ? "Voting records are not loaded yet (oe npx)."
                : "No vote at this company's meetings was found in the records loaded. A company filers name in a way that could not be matched is missed."}
            </div>
          ) : (
            <>
              <div className="sub">{v.note}</div>
              <SeasonPicker seasons={v.seasons} season={v.season} onPick={setSeason} />
              <MeetingList key={v.season} cik={cik} meetings={v.meetings} />
              <div className="muted">
                Percentages are of shares voted, so large holders weigh most. A blank "against management" means no
                filer said which way management recommended. A filer that words several items the same way (every
                director as "Election of Directors") has those shares added up.
              </div>
            </>
          )
        }
      </Loaded>
    </div>
  );
}

function VoteRows({ rows, company }: { rows: FilerVote[]; company: boolean }) {
  return (
    <div className="scroll-x">
      <table>
        <thead>
          <tr>
            {company && <th>Company</th>}
            <th>Meeting</th>
            <th>Matter</th>
            <th>Voted</th>
          </tr>
        </thead>
        <tbody>
          {rows.map((r) => (
            <tr key={r.matter_id}>
              {company && (
                <td>
                  <a href={hashFor("/company", { cik: String(r.cik), tab: "holders" })}>{r.name ?? `CIK ${r.cik}`}</a>
                </td>
              )}
              <td>{r.date}</td>
              <td>{r.wording}</td>
              <td>
                {choiceText(r)}
                {managementLabel(r) && <span className="muted"> · {managementLabel(r)}</span>}
              </td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

/** The voting record of one fund series or one manager. */
export function FilerVotesCard({ of }: { of: { series: string } | { cik: number } }) {
  const key = "series" in of ? of.series : String(of.cik);
  const [season, setSeason] = useState<number | undefined>(undefined);
  const [offset, setOffset] = useState(0);
  const [company, setCompany] = useState<{ cik: number; name: string } | null>(null);
  const state = useAsync((s) => getFilerVotes(of, { season, offset }, s), [key, season, offset]);
  const detail = useAsync(
    (s) => (company ? getFilerVotes(of, { season, company: company.cik }, s) : Promise.resolve(null)),
    [key, season, company?.cik],
  );
  return (
    <div className="card">
      <h2>
        How it voted <span className="sub">(<Term id="npx">Form N-PX</Term>)</span>
      </h2>
      <Loaded state={state}>
        {({ votes: v }) =>
          v === null ? (
            <div className="empty">
              No voting record loaded for this {"series" in of ? "fund" : "manager"}. Funds and managers file Form N-PX
              once a year.
            </div>
          ) : (
            <>
              <div className="sub">{v.note}</div>
              <SeasonPicker
                seasons={v.seasons}
                season={v.season}
                onPick={(s) => {
                  setSeason(s);
                  setOffset(0);
                  setCompany(null);
                }}
              />
              <p className="lead">
                Voted on <strong>{count(v.matters_total)}</strong> matters at <strong>{count(v.meetings_total)}</strong>{" "}
                meetings of companies matched here. On <strong>{count(v.against_mgmt_total)}</strong> of the matters most
                shares in {"series" in of ? "the fund's report" : "one of its reports"} went against management's
                recommendation.
              </p>
              <div className="sub">
                Filed:{" "}
                {v.filings.map((f, i) => (
                  <span key={f.url}>
                    {i > 0 && ", "}
                    <ExternalLink url={f.url}>
                      {f.filed_on}
                      {f.amendment ? " (amendment)" : ""}
                    </ExternalLink>
                    {f.mgmt_unknown && " (its recommendation column is not usable)"}
                  </span>
                ))}
              </div>
              {v.against_mgmt.length > 0 && (
                <details>
                  <summary>
                    Votes against management ({count(v.against_mgmt_total)}
                    {v.against_mgmt_total > v.against_mgmt.length ? `, the ${v.against_mgmt.length} latest shown` : ""})
                  </summary>
                  <VoteRows rows={v.against_mgmt} company />
                </details>
              )}
              <h3>Meetings</h3>
              <div className="scroll-x">
                <table>
                  <thead>
                    <tr>
                      <th>Company</th>
                      <th>Meeting</th>
                      <th className="num">Matters</th>
                      <th className="num">Against management</th>
                      <th></th>
                    </tr>
                  </thead>
                  <tbody>
                    {v.meetings.map((m) => (
                      <tr key={`${m.cik}-${m.date}`}>
                        <td>
                          <a href={hashFor("/company", { cik: String(m.cik), tab: "holders" })}>
                            {m.name ?? `CIK ${m.cik}`}
                          </a>
                          {m.ticker && <span className="muted"> {m.ticker}</span>}
                        </td>
                        <td>{m.date}</td>
                        <td className="num">{count(m.matters)}</td>
                        <td className="num">{count(m.against_mgmt_matters)}</td>
                        <td>
                          <button
                            type="button"
                            className="linkish"
                            onClick={() => setCompany({ cik: m.cik, name: m.name ?? `CIK ${m.cik}` })}
                          >
                            show votes
                          </button>
                        </td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
              {(offset > 0 || offset + v.meetings.length < v.meetings_total) && (
                <div>
                  <button type="button" disabled={offset === 0} onClick={() => setOffset(Math.max(0, offset - 25))}>
                    Newer
                  </button>{" "}
                  <span className="muted">
                    {count(offset + 1)}–{count(offset + v.meetings.length)} of {count(v.meetings_total)}
                  </span>{" "}
                  <button type="button" disabled={offset + 25 >= v.meetings_total} onClick={() => setOffset(offset + 25)}>
                    Older
                  </button>
                </div>
              )}
              {company && (
                <section>
                  <h3>{company.name}</h3>
                  <Loaded state={detail}>
                    {(d) => (d?.votes ? <VoteRows rows={d.votes.company} company={false} /> : null)}
                  </Loaded>
                </section>
              )}
            </>
          )
        }
      </Loaded>
    </div>
  );
}
