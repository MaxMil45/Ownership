import { useState } from "react";
import type { InvestorRelation, InvestorView, RelationshipSummary } from "./api";
import { count } from "./format";
import { groupRelations, kindByLabel, linkRuleLabel, tierLabel } from "./investorText";
import { hashFor } from "./router";
import { ExternalLink } from "./ui";

const INITIAL_RELATIONS = 8;

function groupTotal(key: string, items: InvestorRelation[], summary?: RelationshipSummary | null): number {
  if (!summary) return items.length;
  const fromSummary =
    {
      reported_by: summary.reported_by,
      reports_for: summary.reports_for,
      group_member: summary.group_member,
      joint_filer: summary.joint_filer,
      co_reporter: summary.co_reporter,
    }[key] ?? items.length;
  return Math.max(fromSummary, items.length);
}

function RelationSection({
  heading,
  blurb,
  items,
  total,
}: {
  heading: string;
  blurb: string;
  items: InvestorRelation[];
  total: number;
}) {
  const [all, setAll] = useState(false);
  const shown = all ? items : items.slice(0, INITIAL_RELATIONS);
  return (
    <div className="rel-group">
      <h3>
        {heading} ({count(total)})
      </h3>
      <p className="muted rel-blurb">{blurb}</p>
      <ul className="rel-list">
        {shown.map((r) => (
          <li key={`${r.kind}-${r.rule}-${r.id}`}>
            <a href={hashFor("/lookup", { id: r.id })}>{r.name}</a>{" "}
            <span className="muted">
              · {count(r.filings)} filing{r.filings === 1 ? "" : "s"}
              {r.first_on && r.last_on ? ` (${r.first_on.slice(0, 4)}–${r.last_on.slice(0, 4)})` : ""}
              {r.evidence_url ? (
                <>
                  {" · "}
                  <ExternalLink url={r.evidence_url}>SEC filing</ExternalLink>
                </>
              ) : null}
            </span>
          </li>
        ))}
      </ul>
      {items.length > INITIAL_RELATIONS && (
        <button type="button" className="link-btn" onClick={() => setAll(!all)}>
          {all
            ? "Show fewer"
            : total > items.length
              ? `Show top ${count(items.length)} of ${count(total)}`
              : `Show all ${count(items.length)}`}
        </button>
      )}
    </div>
  );
}

/**
 * Investor registry details on a profile page: former names, relationships
 * (fund families, 13D/G groups, joint filers — never merges) and "Why these
 * are linked" (tier, rule and filing evidence for every identity).
 */
export function InvestorPanel({
  investor,
  summary,
}: {
  investor: InvestorView;
  summary?: RelationshipSummary | null;
}) {
  const former = investor.aliases.filter((a) => a.source === "sec_former_name");
  const groups = groupRelations(investor.relationships);
  const multiOrInferred =
    investor.identities.length > 1 || investor.links.some((l) => l.tier === "B" || l.tier === "R");

  return (
    <div className="investor-panel">
      <div className="muted investor-meta">
        Registry id <code>{investor.id}</code> · {kindByLabel(investor.kind, investor.kind_by)}
        {investor.identities.length > 1 ? ` · ${count(investor.identities.length)} linked identities` : ""}
        {" · "}
        <a href={hashFor("/events", { investor: investor.id })}>Events</a>
        {" · "}
        <a href={hashFor("/network", { id: investor.id })}>Network</a>
      </div>
      {former.length > 0 && (
        <div className="muted">
          Former SEC names:{" "}
          {former
            .slice(0, 5)
            .map((f) => (f.to ? `${f.name} (until ${f.to.slice(0, 4)})` : f.name))
            .join("; ")}
        </div>
      )}

      {groups.length > 0 && (
        <section className="investor-section">
          <h2>Relationships</h2>
          {groups.map((g) => (
            <RelationSection
              key={g.key}
              heading={g.heading}
              blurb={g.blurb}
              items={g.items}
              total={groupTotal(g.key, g.items, summary)}
            />
          ))}
          <div className="muted">
            Relationships are never merges: each party remains its own investor.
          </div>
        </section>
      )}

      <details className="why-linked" open={multiOrInferred}>
        <summary>
          Why these are linked ({count(investor.links.length)} evidence record
          {investor.links.length === 1 ? "" : "s"})
        </summary>
        <ul className="link-evidence">
          {investor.links.map((l, idx) => (
            <li key={`${l.identity}-${l.rule}-${idx}`}>
              <span className={`tag tier-${l.tier}`}>{tierLabel(l.tier)}</span>{" "}
              <strong>{linkRuleLabel(l.rule)}</strong>{" "}
              <code className="muted">{l.identity}</code>
              <div className="muted">
                {l.note}
                {l.known_on ? ` · first seen ${l.known_on}` : ""}
                {l.evidence_url ? (
                  <>
                    {" · "}
                    <ExternalLink url={l.evidence_url}>
                      {l.evidence_accession ?? "Source"}
                    </ExternalLink>
                  </>
                ) : l.evidence_accession ? (
                  <> · {l.evidence_accession}</>
                ) : null}
              </div>
            </li>
          ))}
        </ul>
        <p className="muted">
          Every link is derived from SEC or House filings, or a reviewed line in{" "}
          <code>registry/corrections.tsv</code> (<a href={hashFor("/review")}>Review</a>).
        </p>
      </details>
    </div>
  );
}
