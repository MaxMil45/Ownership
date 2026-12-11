import { getInvestorNotices, type Form144Notice, type PlanDisclosure } from "./api";
import { count, money } from "./format";
import { hashFor } from "./router";
import { ExternalLink } from "./ui";
import { useAsync } from "./useAsync";

/** One line per Form 144: what the filer said they planned to sell. */
export function noticeLine(n: Form144Notice): string {
  // Every class the notice names: "1,000 Common and 500 Preferred, worth about $X in all".
  const classes = n.classes.length > 0 ? n.classes : [{ class_title: n.class_title ?? "shares", units: n.units, market_value: n.market_value }];
  const named = classes.map((c) => (c.units !== null ? `${count(c.units)} ${c.class_title}` : c.class_title));
  const known = classes.map((c) => c.market_value).filter((v): v is number => v !== null);
  const total = known.length > 0 ? known.reduce((a, b) => a + b, 0) : null;
  const what = [
    named.length > 1 ? `${named.slice(0, -1).join(", ")} and ${named[named.length - 1]}` : named[0],
    total !== null ? `worth about ${money(total)}${classes.length > 1 ? " in all" : ""}` : null,
  ]
    .filter(Boolean)
    .join(" ");
  const plan = n.plan_adoption_dates.length > 0 ? `; under a plan adopted ${n.plan_adoption_dates.join(", ")}` : "";
  return `Planned to sell ${what}${plan}`;
}

/** One line per plan an Item 408 disclosure names. */
export function planLine(p: PlanDisclosure): string {
  const kind = p.rule_10b5_1 ? "a Rule 10b5-1 trading plan" : "a trading arrangement";
  const parts: string[] = [];
  if (p.adopted) parts.push(`adopted ${kind}${p.adoption_date ? ` on ${p.adoption_date}` : ""}`);
  // A termination date after the report was filed is the plan's planned end, not an ending.
  const planned = p.termination_date !== null && p.filed_on !== null && p.termination_date > p.filed_on;
  if (p.terminated && planned) parts.push(`set the plan to end on ${p.termination_date}`);
  else if (p.terminated) parts.push(`ended ${kind}${p.termination_date ? ` on ${p.termination_date}` : ""}`);
  if (parts.length === 0) parts.push(`named ${kind}`);
  const size =
    p.securities_amount !== null ? `, up to ${count(p.securities_amount)} securities` : "";
  const days = p.duration_days !== null ? `, lasting ${count(p.duration_days)} days` : "";
  return `${parts.join(" and ")}${size}${days}`;
}

function Company({ cik, name, ticker }: { cik: number; name: string; ticker: string | null }) {
  return (
    <a href={hashFor("/company", { cik: String(cik) })}>
      {name}
      {ticker ? ` (${ticker})` : ""}
    </a>
  );
}

/**
 * Form 144 notices and trading-plan disclosures of one investor, tied to them by
 * the registry (the filer's SEC number, exact name at the same company, or a
 * reviewed correction). Facts as filed: what was planned or disclosed, never why.
 */
export function InvestorNotices({ investorKey }: { investorKey: string }) {
  const t = useAsync((s) => getInvestorNotices(investorKey, s), [investorKey]);
  if (t.error) return <div className="error">{t.error}</div>;
  if (!t.data || (t.data.form144_total === 0 && t.data.plans_total === 0)) return null;
  const { form144, plans } = t.data;
  return (
    <>
      {t.data.form144_total > 0 && (
        <>
          <h2>Planned sales (Form 144)</h2>
          <p className="sub">
            A Form 144 is the notice an insider files before selling; {count(t.data.form144_total)} found for this
            person{form144.length < t.data.form144_total ? `, the latest ${form144.length} shown` : ""}.
          </p>
          <ul>
            {form144.map((n) => (
              <li key={n.accession}>
                {n.notice_date ?? n.filed_on ?? "?"}:{" "}
                <Company cik={n.company_cik} name={n.company} ticker={n.ticker} /> · {noticeLine(n)}
                {n.relationships.length > 0 ? ` (${n.relationships.join(", ")})` : ""} ·{" "}
                <ExternalLink url={n.url}>SEC filing</ExternalLink>
              </li>
            ))}
          </ul>
        </>
      )}
      {t.data.plans_total > 0 && (
        <>
          <h2>Trading plans named in reports (Item 408)</h2>
          <p className="sub">
            Companies say in their 10-Q and 10-K when an officer or director adopts or ends a trading plan;{" "}
            {count(t.data.plans_total)} found{plans.length < t.data.plans_total ? `, the latest ${plans.length} shown` : ""}.
          </p>
          <ul>
            {plans.map((p) => (
              <li key={`${p.accession}-${p.adoption_date ?? ""}-${p.termination_date ?? ""}`}>
                {p.filed_on ?? p.period_end ?? "?"}:{" "}
                <Company cik={p.company_cik} name={p.company} ticker={p.ticker} /> {p.report_type ? `${p.report_type} ` : ""}
                reports they {planLine(p)}
                {p.title ? ` (${p.title})` : ""} · <ExternalLink url={p.url}>SEC filing</ExternalLink>
              </li>
            ))}
          </ul>
        </>
      )}
      <div className="muted">
        Matched to this person by the filer's SEC number or an exact name at the same company; what they planned
        or disclosed, not why.
      </div>
    </>
  );
}
