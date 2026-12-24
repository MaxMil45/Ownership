import { describe, expect, it } from "vitest";
import {
  againstManagement,
  againstShare,
  choiceText,
  forShare,
  managementLabel,
  proposerText,
  reportsText,
  seasonLabel,
  shareText,
  splitMeetings,
} from "./npxText";

const t = { for: 90, against: 5, abstain: 3, withhold: 2, other: 0 };

describe("voting figures", () => {
  it("takes shares of what was voted", () => {
    expect(forShare(t)).toBe(90);
    expect(againstShare(t)).toBeCloseTo(7);
    expect(forShare({ for: 0, against: 0, abstain: 0, withhold: 0, other: 0 })).toBeNull();
  });

  it("leaves out unstated recommendations", () => {
    expect(againstManagement({ with_mgmt: 3, against_mgmt: 1 })).toBe(25);
    expect(againstManagement({ with_mgmt: 0, against_mgmt: 0 })).toBeNull();
  });

  it("never rounds a small part to nothing or a near-total to everything", () => {
    expect(shareText(0.01)).toBe("<0.1%");
    expect(shareText(99.99)).toBe(">99.9%");
    expect(shareText(100)).toBe("100.0%");
    expect(shareText(null)).toBe("–");
  });

  it("calls only a majority a vote against management", () => {
    expect(managementLabel({ with_mgmt: 0, against_mgmt: 5 })).toBe("against management");
    expect(managementLabel({ with_mgmt: 97, against_mgmt: 3 })).toBe("partly against management");
    expect(managementLabel({ with_mgmt: 97, against_mgmt: 0 })).toBeNull();
  });

  it("says how one report voted", () => {
    expect(choiceText({ for: 10, against: 0, abstain: 0, withhold: 0, other: 0 })).toBe("for");
    expect(choiceText({ for: 75, against: 25, abstain: 0, withhold: 0, other: 0 })).toBe(
      "for 75.0%, against 25.0%",
    );
    expect(choiceText({ for: 0, against: 0, abstain: 0, withhold: 0, other: 0 })).toBe("no shares voted");
  });

  it("names the season, proposer and report counts", () => {
    expect(seasonLabel(2026)).toBe("July 2025 to June 2026");
    expect(proposerText(true)).toBe("shareholder");
    expect(proposerText(null)).toBe("not stated");
    expect(reportsText(1, 1200)).toBe("1 fund report, 1,200 manager reports");
  });
});

describe("meeting dates", () => {
  it("sets apart dates that only a few reports give", () => {
    const m = (date: string, fund_reports: number, manager_reports: number) => ({
      date,
      fund_reports,
      manager_reports,
    });
    const { main, few } = splitMeetings([m("2026-06-08", 0, 1), m("2026-02-24", 900, 800), m("2025-10-09", 0, 200)]);
    expect(main.map((x) => x.date)).toEqual(["2026-02-24", "2025-10-09"]);
    expect(few.map((x) => x.date)).toEqual(["2026-06-08"]);
    expect(splitMeetings([])).toEqual({ main: [], few: [] });
  });
});
