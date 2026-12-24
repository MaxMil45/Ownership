// Words and arithmetic for the voting cards (Form N-PX, ADR 0021). Facts as
// filed: no grade, no score, no judgement of a vote.

import type { VoteGroupId, VoteTally } from "./api";

export const GROUP_LABELS: Record<VoteGroupId, string> = {
  say_on_pay: "Say-on-pay",
  directors: "Directors",
  shareholder: "Shareholder proposals",
  other: "Everything else",
};

type Shares = Pick<VoteTally, "for" | "against" | "abstain" | "withhold" | "other">;

export const votedShares = (t: Shares): number => t.for + t.against + t.abstain + t.withhold + t.other;

/** A part of the shares voted, `null` when nothing was voted. */
export function share(part: number, whole: number): number | null {
  return whole > 0 ? (part / whole) * 100 : null;
}

export function shareText(v: number | null): string {
  if (v === null) return "–";
  if (v > 0 && v < 0.1) return "<0.1%";
  if (v < 100 && v > 99.9) return ">99.9%";
  return `${v.toFixed(1)}%`;
}

export const forShare = (t: Shares): number | null => share(t.for, votedShares(t));
export const againstShare = (t: Shares): number | null => share(t.against + t.withhold, votedShares(t));

/**
 * How one report's vote stood to management's recommendation. A report can
 * split its shares (some fund families let investors choose), so only a
 * majority is called "against management".
 */
export function managementLabel(r: { with_mgmt: number; against_mgmt: number }): string | null {
  if (r.against_mgmt <= 0) return null;
  return r.against_mgmt > r.with_mgmt ? "against management" : "partly against management";
}

/**
 * The part of the shares that went against management's recommendation, over
 * the shares where the filing said which way that was.
 */
export const againstManagement = (t: Pick<VoteTally, "with_mgmt" | "against_mgmt">): number | null =>
  share(t.against_mgmt, t.with_mgmt + t.against_mgmt);

/** `How it voted` in one line, only the choices that have shares. */
export function choiceText(t: Shares): string {
  const all = votedShares(t);
  const parts: [string, number][] = [
    ["for", t.for],
    ["against", t.against],
    ["withheld", t.withhold],
    ["abstained", t.abstain],
    ["other", t.other],
  ];
  const used = parts.filter(([, v]) => v > 0);
  if (all <= 0 || used.length === 0) return "no shares voted";
  if (used.length === 1) return used[0]![0];
  return used.map(([k, v]) => `${k} ${shareText(share(v, all))}`).join(", ");
}

export function proposerText(by: boolean | null): string {
  if (by === true) return "shareholder";
  if (by === false) return "company";
  return "not stated";
}

/** `season 2026` is the twelve months to 30 June 2026. */
export const seasonLabel = (s: number): string => `July ${s - 1} to June ${s}`;

export function reportsText(funds: number, managers: number): string {
  const f = `${funds.toLocaleString("en-US")} fund report${funds === 1 ? "" : "s"}`;
  const m = `${managers.toLocaleString("en-US")} manager report${managers === 1 ? "" : "s"}`;
  return `${f}, ${m}`;
}

/**
 * A company's meetings, the usual ones apart from the dates only a few reports
 * give. Each filer types the meeting date, so a date with far fewer reports
 * than the fullest one (under a tenth) is often a typing mistake.
 */
export function splitMeetings<T extends { fund_reports: number; manager_reports: number }>(
  meetings: T[],
): { main: T[]; few: T[] } {
  const reports = (m: T) => m.fund_reports + m.manager_reports;
  const most = Math.max(0, ...meetings.map(reports));
  return {
    main: meetings.filter((m) => reports(m) * 10 >= most),
    few: meetings.filter((m) => reports(m) * 10 < most),
  };
}
