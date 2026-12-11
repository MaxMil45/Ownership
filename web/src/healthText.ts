import type { BuildHealth, SourceHealth, SourcesResponse } from "./api";

/** `0` -> "today", `1` -> "1 day old", `9` -> "9 days old". */
export function ageText(days: number | null): string {
  if (days === null) return "–";
  if (days <= 0) return "today";
  return days === 1 ? "1 day old" : `${days} days old`;
}

export function stateLabel(s: SourceHealth): string {
  if (s.state === "empty") return "Nothing loaded";
  if (s.state === "behind") return "Behind";
  return "Up to date";
}

/** `2026-12-05T14:34:50Z` -> `2026-12-05 14:34 UTC`; null -> "never". */
export function utcText(t: string | null): string {
  if (!t) return "never";
  return `${t.slice(0, 10)} ${t.slice(11, 16)} UTC`;
}

/** Why a source counts as behind, in one sentence. */
export function behindReason(s: SourceHealth): string | null {
  if (s.state !== "behind" || s.days_behind === null) return null;
  if (s.key === "prices") {
    return `Your price file ends ${s.latest}; import a newer one with oe prices-import.`;
  }
  return `The newest item is ${ageText(s.days_behind)}; this source is usually at most ${s.expect_days} days old. Run the update (scripts/update.ps1) or check its log.`;
}

export interface HealthSummary {
  behind: SourceHealth[];
  outdated: BuildHealth[];
  /** Short words for the top bar, empty when all is well. */
  note: string;
}

/** What needs attention. Prices behind count apart: they are the user's own file. */
export function summarize(h: SourcesResponse): HealthSummary {
  const behind = h.sources.filter((s) => s.state === "behind");
  const outdated = h.builds.filter((b) => b.outdated);
  const filings = behind.filter((s) => s.key !== "prices").length;
  const parts: string[] = [];
  if (filings > 0) parts.push(filings === 1 ? "1 source behind" : `${filings} sources behind`);
  if (outdated.length > 0) parts.push(outdated.length === 1 ? "1 view to rebuild" : `${outdated.length} views to rebuild`);
  return { behind, outdated, note: parts.join(", ") };
}
