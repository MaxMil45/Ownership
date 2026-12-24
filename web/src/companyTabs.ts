export type CompanyTab = "overview" | "insiders" | "replay" | "holders" | "events" | "all";
export const COMPANY_TABS: { id: CompanyTab; label: string }[] = [
  { id: "overview", label: "Overview" },
  { id: "insiders", label: "Insiders" },
  { id: "replay", label: "Then vs. now" },
  { id: "holders", label: "Holders & Funds" },
  { id: "events", label: "Events & Congress" },
  { id: "all", label: "All sections" },
];

/** Older bookmarks used the insiders tab, while filing receipts omit the tab. */
export function companyTab(params: Record<string, string>, hasFilings: boolean): CompanyTab {
  const { tab, as_of } = params;
  if (hasFilings && (tab === "replay" || ((!tab || tab === "insiders") && replayDate(as_of)))) return "replay";
  return COMPANY_TABS.find((t) => t.id === tab && t.id !== "replay")?.id ?? (hasFilings ? "overview" : "holders");
}

export function replayDate(raw?: string): string | null {
  return raw && /^\d{4}-\d{2}-\d{2}$/.test(raw) ? raw : null;
}

export function sectionParams(params: Record<string, string>, next: CompanyTab, date?: string) {
  return { ...params, tab: next === "overview" ? undefined : next, as_of: next === "replay" ? date : undefined };
}
