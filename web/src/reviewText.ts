// Pure helpers of the review page: the correction line the maintainer pastes
// into registry/corrections.tsv, and the checks the registry applies to it
// (a proof is required: an accession number or an https://www.sec.gov/ address).

export type Action = "link" | "split";

export const CORRECTIONS_FILE = "registry/corrections.tsv";

export function isAccession(s: string): boolean {
  return /^\d{10}-\d{2}-\d{6}$/.test(s);
}

/** Same test as the registry's parser, so a line copied from here is never refused. */
export function validProof(s: string): boolean {
  const t = s.trim();
  return (
    isAccession(t) ||
    t.startsWith("https://www.sec.gov/") ||
    t.startsWith("https://disclosures-clerk.house.gov/") ||
    t.startsWith("https://bioguide.congress.gov/")
  );
}

/** Tabs and line breaks would split the line; collapse them. */
export function cleanField(s: string): string {
  return s.replace(/[\t\r\n]+/g, " ").trim();
}

export interface LineInput {
  action: Action;
  identity: string;
  anchor: string;
  proof: string;
  reviewer: string;
  date: string;
  note: string;
}

/** Why a line cannot be written yet, or null when it is ready. */
export function lineProblem(i: LineInput): string | null {
  if (!validProof(i.proof)) {
    return "A proof is needed: an accession number (0001234567-26-000001) or an SEC, House Clerk, or Bioguide address.";
  }
  if (cleanField(i.reviewer) === "") return "Who reviewed it? Add your name or initials.";
  return null;
}

/** One tab-separated line: action, the two identities, proof, reviewer, date, note. */
export function correctionLine(i: LineInput): string {
  return [i.action, i.identity, i.anchor, i.proof.trim(), i.reviewer, i.date, i.note]
    .map(cleanField)
    .join("\t");
}

/** What to run after saving the line: a split of a 13D/G name acts in the name index first. */
export function afterSaving(rule: string, action: Action): string {
  const nameIndex = action === "split" && rule.startsWith("registry.holder_name@");
  return nameIndex ? "oe people-index, then oe registry-build" : "oe registry-build";
}

/** True for identity keys that open a Lookup profile. */
export function isLookupKey(key: string): boolean {
  return key.startsWith("cik:") || key.startsWith("bioguide:") || key.startsWith("holder:");
}

export function ruleLabel(rule: string): string {
  switch (rule) {
    case "registry.holder_name@1":
    case "registry.holder_name@2":
      return "13D/G names without an SEC number";
    case "registry.f144_insider@1":
    case "registry.f144_insider@2":
      return "Form 144 sellers by name";
    case "registry.f144_filer_cik@1":
    case "registry.f144_filer_cik@2":
      return "Form 144 sellers by filer number";
    case "registry.f144_near_name@1":
      return "Form 144 sellers (similar name)";
    case "registry.i408_insider@1":
    case "registry.i408_insider@2":
      return "Trading-plan people by name";
    case "registry.i408_near_name@1":
      return "Trading-plan people (similar name)";
    case "registry.official_insider@1":
      return "Members of Congress and insiders";
    default:
      return rule;
  }
}
