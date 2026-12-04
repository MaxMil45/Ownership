// Pure helpers for rendering an investor's links ("Why these are linked") and
// relationships (fund families, 13D/G groups, joint filers) in plain English.

import type { InvestorRelation, RelationshipSummary } from "./api";
import { count } from "./format";

export function tierLabel(tier: string): string {
  switch (tier) {
    case "A":
      return "SEC / official id";
    case "B":
      return "Filing-stated";
    case "R":
      return "Reviewed";
    case "S":
      return "Stands alone";
    default:
      return tier;
  }
}

export function linkRuleLabel(rule: string): string {
  switch (rule) {
    case "registry.same_cik@1":
      return "Same SEC number (CIK)";
    case "registry.bioguide@1":
      return "Congressional Bioguide id";
    case "registry.holder_name@1":
    case "registry.holder_name@2":
      return "13D/G entity name (exact match)";
    case "registry.f144_filer_cik@1":
    case "registry.f144_filer_cik@2":
      return "Form 144 filer's SEC number";
    case "registry.f144_insider@1":
    case "registry.f144_insider@2":
      return "Form 144 seller name (same company)";
    case "registry.i408_insider@1":
    case "registry.i408_insider@2":
      return "Trading-plan person name (same company)";
    case "registry.correction@1":
      return "Reviewed correction";
    case "registry.identity@1":
      return "Single identity";
    default:
      return rule;
  }
}

export function kindByLabel(kind: string, kindBy: string): string {
  const who = kind === "organisation" ? "Organisation" : "Person";
  const why =
    {
      official: "member of Congress",
      "13f_manager": "13F fund manager",
      "13f_named_manager": "named in a 13F family",
      "13dg_individual": "13D/G individual",
      "13dg_entity": "13D/G entity",
      name_words: "organisation name",
      contest_filer: "contested-proxy filer",
      insider_default: "SEC insider",
    }[kindBy] ?? kindBy;
  return `${who} (${why})`;
}

export interface RelationGroup {
  key: string;
  heading: string;
  blurb: string;
  items: InvestorRelation[];
}

/** Splits an investor's relationships into readable groups in display order. */
export function groupRelations(rels: InvestorRelation[]): RelationGroup[] {
  const reportedBy = rels.filter((r) => r.kind === "reports_for" && r.other_is_parent === true);
  const reportsFor = rels.filter((r) => r.kind === "reports_for" && r.other_is_parent === false);
  const groups = rels.filter((r) => r.kind === "group_member");
  const joint = rels.filter((r) => r.kind === "joint_filer");
  const co = rels.filter((r) => r.kind === "co_reporter");

  const out: RelationGroup[] = [];
  if (reportedBy.length > 0) {
    out.push({
      key: "reported_by",
      heading: "13F fund family — reported by",
      blurb: "Parent managers whose Form 13F filings include this manager's holdings.",
      items: reportedBy,
    });
  }
  if (reportsFor.length > 0) {
    out.push({
      key: "reports_for",
      heading: "13F fund family — reports for",
      blurb: "Other managers whose holdings appear in this manager's Form 13F filings.",
      items: reportsFor,
    });
  }
  if (groups.length > 0) {
    out.push({
      key: "group_member",
      heading: "13D/G activist groups",
      blurb: "Investors that ticked box (a) ('member of a group') on the same Schedule 13D/G.",
      items: groups,
    });
  }
  if (joint.length > 0) {
    out.push({
      key: "joint_filer",
      heading: "Joint Form 3/4/5 filers",
      blurb: "Co-owners who signed the same insider filing.",
      items: joint,
    });
  }
  if (co.length > 0) {
    out.push({
      key: "co_reporter",
      heading: "13D/G co-reporters",
      blurb: "Other reporting persons listed on the same Schedule 13D/G.",
      items: co,
    });
  }
  return out;
}

/** Short one-line summary for search results (never a merge claim). */
export function relationSummaryLine(rel: RelationshipSummary | null | undefined, linkedTotal?: number): string | null {
  const parts: string[] = [];
  if (linkedTotal && linkedTotal > 1) {
    parts.push(`${count(linkedTotal)} linked identities`);
  }
  if (rel && rel.total > 0) {
    if (rel.parent_name) {
      parts.push(`13F reported by ${rel.parent_name}`);
    } else if (rel.reports_for > 0) {
      parts.push(`13F reports for ${count(rel.reports_for)} manager${rel.reports_for === 1 ? "" : "s"}`);
    }
    if (rel.group_member > 0) {
      parts.push(`${count(rel.group_member)} 13D/G group partner${rel.group_member === 1 ? "" : "s"}`);
    }
    if (parts.length === 0) {
      parts.push(`${count(rel.total)} related investor${rel.total === 1 ? "" : "s"}`);
    }
  }
  return parts.length > 0 ? parts.join(" · ") : null;
}
