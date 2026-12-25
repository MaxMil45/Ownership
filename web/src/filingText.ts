import type { AmendmentComparison, AmendmentRef, FilingResponse, VersionRef } from "./api";

const KINDS: Record<string, string> = {
  ownership: "Insider report (Form 3, 4 or 5)",
  form144: "Notice of a planned sale (Form 144)",
  schedule13: "Large-holder report (Schedule 13D or 13G)",
  contest: "Proxy contest filing",
  item408: "Quarterly or annual report (Item 408 trading plans)",
  "13f": "Fund manager's holdings report (13F)",
  other: "Filing",
};

export function kindLabel(kind: string): string {
  return KINDS[kind] ?? "Filing";
}

/** When it became public, as one phrase. */
export function publicText(f: FilingResponse): string {
  if (f.accepted_time_et && !f.filing_date_only) {
    return `${f.known_on} at ${f.accepted_time_et.slice(0, 5)} New York time`;
  }
  return `${f.known_on} (filing date; the time of day is not in the source)`;
}

/** Where the stored copy came from, in words. */
export function sourceText(f: FilingResponse): string {
  if (f.source === "xml") return "Read from the filing itself, downloaded from sec.gov.";
  if (f.source === "bulk") {
    const set = f.source_url.split("/").pop()?.split("#")[0] ?? "a data set";
    return `Read from the SEC's quarterly insider data set (${set}), which gives the filing date but not the time.`;
  }
  if (f.source === "13f") return "Read from the SEC's Form 13F data set, which gives the filing date but not the time.";
  return "Stored from sec.gov.";
}

/** What the fingerprint is a fingerprint of. */
export function fingerprintText(f: FilingResponse): string | null {
  if (!f.raw_sha256) return null;
  if (f.source === "bulk")
    return "SHA-256 of a fixed text built from this filing's rows in the data set: the same rows always give the same value.";
  return "SHA-256 of the file as downloaded: if the SEC's copy ever changed, a new download would not match.";
}

/** One amendment link as a sentence. */
export function amendmentText(a: AmendmentRef): string {
  switch (a.outcome) {
    case "loaded":
      return `applied: its rows replaced the earlier ones (${a.reason})`;
    case "held_back":
      return `not applied, no comparison shown: ${a.reason}`;
    case "ambiguous":
      return `not applied, no comparison shown: more than one earlier report could be the one it amends (${a.reason})`;
    default:
      return `${a.outcome}: ${a.reason}`;
  }
}

/** When one version in a comparison became public. */
export function versionPublicText(v: VersionRef): string {
  if (v.accepted_time_et && !v.receipt.filing_date_only) {
    return `${v.receipt.known_on} at ${v.accepted_time_et.slice(0, 5)} New York time`;
  }
  return `${v.receipt.known_on} (filing date; the time of day is not in the source)`;
}

/** Plain summary of a linked amendment comparison; never calls omitted rows removed. */
export function comparisonSummary(c: AmendmentComparison): string {
  const n = (k: number, one: string, many: string) => `${k.toLocaleString("en-US")} ${k === 1 ? one : many}`;
  const parts: string[] = [];
  if (c.changed.length > 0) parts.push(`${n(c.changed.length, "row", "rows")} changed`);
  if (c.added.length > 0) parts.push(`${n(c.added.length, "row", "rows")} added`);
  if (c.not_repeated.length > 0)
    parts.push(`${n(c.not_repeated.length, "row", "rows")} not repeated in the amendment`);
  if (c.unchanged > 0)
    parts.push(`${n(c.unchanged, "row", "rows")} repeated unchanged`);
  if (parts.length === 0) return "No transaction rows on either side.";
  return `${parts.join(", ")}.`;
}

/** Whether an amendment replaced this filing directly or a later amendment in the chain. */
export function isDirectReplacement(a: AmendmentRef, accession: string): boolean {
  return a.outcome === "loaded" && a.replaces_accession === accession;
}

/** Each row counts once per field, even between two amendments to the same field. */
export function amendmentRows(rows: FilingResponse["rows"], filter: string) {
  const counts = new Map<string, number>();
  let changed = 0;
  const visible = rows.filter(({ replaces, replaced_by }) => {
    const fields = new Set([...(replaces?.changed ?? []), ...(replaced_by?.changed ?? [])]);
    if (fields.size) changed++;
    for (const field of fields) counts.set(field, (counts.get(field) ?? 0) + 1);
    return !filter || (filter === "*" ? fields.size > 0 : fields.has(filter));
  });
  return { visible, changed, counts };
}

/** How many rows changed later, for the summary line. */
export function rowSummary(f: FilingResponse): string {
  const n = f.rows.length;
  if (n === 0 && f.held_rows.length > 0)
    return `${f.held_rows.length} ${f.held_rows.length === 1 ? "row" : "rows"} as filed; not applied to the ledger.`;
  if (n === 0) return "";
  const replaced = f.rows.filter((r) => r.replaced_by).length;
  const changed = f.rows.filter((r) => r.replaced_by && r.replaced_by.changed.length > 0).length;
  const rows = `${n} ${n === 1 ? "row" : "rows"}`;
  if (replaced === 0) return `${rows}; none replaced since.`;
  return `${rows}; ${replaced} replaced by a later amendment, ${changed} of them with different values.`;
}
