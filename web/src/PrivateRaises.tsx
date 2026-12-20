import { getInvestorFormD, getPrivateRaises, type FormDRelatedPerson, type PrivateOffering } from "./api";
import { count, money } from "./format";
import { exemptionsText, raisesSummary, relationshipText, soldText, yearBars } from "./privateRaisesText";
import { hashFor } from "./router";
import { ReceiptLink, Term } from "./ui";
import { useAsync } from "./useAsync";

function Person({ p }: { p: FormDRelatedPerson }) {
  const label = `${p.name} (${relationshipText(p.relationships)})`;
  return p.investor_id ? (
    <a href={hashFor("/lookup", { id: p.investor_id })} title={p.clarification ?? undefined}>
      {label}
    </a>
  ) : (
    <span title={p.clarification ?? undefined}>{label}</span>
  );
}

function Related({ people }: { people: FormDRelatedPerson[] }) {
  if (people.length === 0) return <span className="muted">none named</span>;
  const shown = people.slice(0, 6);
  return (
    <>
      {shown.map((p, i) => (
        <span key={`${p.name}-${i}`}>
          {i > 0 && "; "}
          <Person p={p} />
        </span>
      ))}
      {people.length > shown.length && ` and ${count(people.length - shown.length)} more`}
    </>
  );
}

function YearBars({ years }: { years: { year: number; offerings: number; amount_sold: number }[] }) {
  const bars = yearBars(years);
  if (bars.length < 2) return null;
  const max = Math.max(...bars.map((b) => b.v), 1);
  const label = (b: { year: number; offerings: number; v: number }) =>
    `${b.year}: ${money(b.v)} reported sold in ${count(b.offerings)} offering${b.offerings === 1 ? "" : "s"}`;
  return (
    <div className="qbars" role="img" aria-label={bars.map(label).join(", ")}>
      {bars.map((b) => (
        <div key={b.year} className="qbar" title={label(b)}>
          <div className="qbar-fill" style={{ height: `${Math.max(2, (b.v / max) * 100)}%` }} />
          <div className="qbar-label">{b.year}</div>
        </div>
      ))}
    </div>
  );
}

function OfferingRow({ o }: { o: PrivateOffering }) {
  return (
    <tr>
      <td>
        {o.first_filed_on}
        {o.statements > 1 && <div className="muted">{count(o.statements)} statements, latest {o.filed_on}</div>}
      </td>
      <td className="num">{soldText(o)}</td>
      <td className="num">{o.investors !== null ? count(o.investors) : "?"}</td>
      <td>{exemptionsText(o.exemptions)}</td>
      <td>
        <Related people={o.related} />
      </td>
      <td>
        <ReceiptLink url={o.url} accession={o.accession}>
          Form {o.submission_type}
        </ReceiptLink>
      </td>
    </tr>
  );
}

/**
 * The private money a company raised, from its Form D notices (ADR 0019): what
 * it offered, what it reported sold, to how many investors, and who it named
 * as officers, directors and promoters. As filed; the SEC does not guarantee
 * the data set.
 */
export function PrivateRaisesCard({ cik }: { cik: number }) {
  const t = useAsync((s) => getPrivateRaises(cik, s), [cik]);
  if (t.error) return <div className="error">Private fundraising: {t.error}</div>;
  if (!t.data || t.data.offerings_total === 0) return null;
  const d = t.data;
  return (
    <div className="card">
      <h2>
        Private fundraising (<Term id="formd">Form D</Term>)
      </h2>
      <div className="sub">
        {raisesSummary(d.offerings_total, d.years)} A Form D is the notice a company files when it raises money
        without a public offering, for example under <Term id="rule506">Rule 506(b) or 506(c)</Term>. Figures are as
        filed and the SEC does not guarantee them; names are linked only when they match an insider of this company
        exactly.
      </div>
      <YearBars years={d.years} />
      <table>
        <thead>
          <tr>
            <th>First filed</th>
            <th className="num">Reported sold</th>
            <th className="num">Investors</th>
            <th>Exemption claimed</th>
            <th>Officers, directors, promoters named</th>
            <th>Filing</th>
          </tr>
        </thead>
        <tbody>
          {d.offerings.map((o) => (
            <OfferingRow key={o.accession} o={o} />
          ))}
        </tbody>
      </table>
      {d.offerings_total > d.offerings.length && (
        <div className="muted">
          The latest {d.offerings.length} of {count(d.offerings_total)} offerings are listed; the year bars count all.
        </div>
      )}
      <div className="muted">
        Each offering shows its latest statement; amendments (Form D/A) replace the numbers, and the earlier filings stay
        in the record.
      </div>
    </div>
  );
}

/** The private offerings that name a person as an officer, director or promoter. */
export function InvestorFormD({ investorKey }: { investorKey: string }) {
  const t = useAsync((s) => getInvestorFormD(investorKey, s), [investorKey]);
  if (t.error) return <div className="error">{t.error}</div>;
  if (!t.data || t.data.total === 0) return null;
  const { roles, total } = t.data;
  return (
    <>
      <h2>Named in private offerings (Form D)</h2>
      <p className="sub">
        A <Term id="formd">Form D</Term> lists the officers, directors and promoters of a company raising private
        money; {count(total)} offering{total === 1 ? "" : "s"} name this person
        {roles.length < total ? `, the latest ${roles.length} shown` : ""}. Matched by an exact name at a company whose
        insiders include them.
      </p>
      <ul>
        {roles.map((r) => (
          <li key={r.accession}>
            {r.filed_on}: <a href={hashFor("/company", { cik: String(r.issuer_cik) })}>{r.issuer_name}</a> ·{" "}
            {relationshipText(r.relationships)}
            {r.clarification ? ` (${r.clarification})` : ""} · {r.amount_sold !== null ? `${money(r.amount_sold)} reported sold` : "amount not stated"} ·{" "}
            <ReceiptLink url={r.url} accession={r.accession}>
              Form D
            </ReceiptLink>
          </li>
        ))}
      </ul>
    </>
  );
}
