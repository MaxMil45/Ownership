import { describe, expect, it } from "vitest";
import type { FilingResponse } from "./api";
import { accessionFromUrl } from "./format";
import { amendmentRows, amendmentText, fingerprintText, kindLabel, publicText, rowSummary, sourceText } from "./filingText";

const filing = (o: Partial<FilingResponse>): FilingResponse => ({
  accession: "0001567619-23-001723",
  form_type: "4",
  kind: "ownership",
  filer_cik: 1,
  accepted_at: "2026-02-02T20:00:00Z",
  accepted_time_et: "15:00:00",
  known_on: "2026-02-02",
  filing_date_only: false,
  source: "xml",
  source_url: "https://www.sec.gov/Archives/edgar/data/1/0001567619-23-001723.txt",
  fetched_at: null,
  raw_sha256: "ab",
  url: "",
  issuer_cik: 2,
  issuer_name: "Example",
  ticker: null,
  owners: [],
  rows: [],
  held_rows: [],
  amends: null,
  amended_by: [],
  sections: [],
  events: [],
  ...o,
});

describe("accession numbers from SEC links", () => {
  it("reads folders, full submissions and bulk references", () => {
    expect(accessionFromUrl("https://www.sec.gov/Archives/edgar/data/1533615/000162828026077486/")).toBe(
      "0001628280-26-077486",
    );
    expect(accessionFromUrl("https://www.sec.gov/Archives/edgar/data/1750/0000001750-26-000104.txt")).toBe(
      "0000001750-26-000104",
    );
    expect(accessionFromUrl("https://www.sec.gov/files/x/2023q1_form345.zip#0001567619-23-001723")).toBe(
      "0001567619-23-001723",
    );
    expect(accessionFromUrl("https://disclosures-clerk.house.gov/public_disc/ptr-pdfs/2026/20035780.pdf")).toBeNull();
  });
});

describe("filing page words", () => {
  it("names the kind", () => {
    expect(kindLabel("schedule13")).toContain("13D");
    expect(kindLabel("nonsense")).toBe("Filing");
  });

  it("says when it became public, and when the time is unknown", () => {
    expect(publicText(filing({}))).toBe("2026-02-02 at 15:00 New York time");
    expect(publicText(filing({ filing_date_only: true, accepted_time_et: null }))).toContain("time of day is not");
  });

  it("explains the source and the fingerprint", () => {
    expect(sourceText(filing({}))).toContain("filing itself");
    const bulk = filing({ source: "bulk", source_url: "https://www.sec.gov/files/a/2023q1_form345.zip#x" });
    expect(sourceText(bulk)).toContain("2023q1_form345.zip");
    expect(fingerprintText(bulk)).toContain("rows in the data set");
    expect(fingerprintText(filing({ raw_sha256: null }))).toBeNull();
  });

  it("writes amendment outcomes plainly", () => {
    const a = {
      amendment: { accession: "a", url: "", known_on: "2026-02-20", filing_date_only: false },
      form_type: "4/A",
      original_accession: "o",
      replaces_accession: null,
      outcome: "held_back",
      reason: "does not restate the report",
    };
    expect(amendmentText(a)).toBe("not applied: does not restate the report");
    expect(amendmentText({ ...a, outcome: "loaded", reason: "restates 1 row(s)" })).toContain("applied: its rows");
  });

  const row = {
    id: 1,
    accession: "a",
    row: 0,
    owner_cik: 1,
    owner_name: null,
    derivative: false,
    transaction_date: "2026-01-30",
    code: "P",
    shares: 1,
    price: 1,
    acquired_disposed: "A",
    shares_after: 1,
    direct_indirect: "D",
    form_type: "4",
    known_at: "",
    receipt: { accession: "a", url: "", known_on: "2026-02-02", filing_date_only: false },
  };

  it("counts and filters changes in either direction once per row and field", () => {
    const rows = [
      { row, replaces: { row, changed: ["shares", "price"] }, replaced_by: { row, changed: ["shares"] } },
      { row: { ...row, id: 2 }, replaces: null, replaced_by: { row, changed: ["price"] } },
      { row: { ...row, id: 3 }, replaces: { row, changed: [] }, replaced_by: null },
    ];
    expect(amendmentRows(rows, "").visible).toEqual(rows);
    expect(amendmentRows(rows, "*").visible).toEqual(rows.slice(0, 2));
    const filtered = amendmentRows(rows, "shares");
    expect(filtered.visible).toEqual([rows[0]]);
    expect(filtered.changed).toBe(2);
    expect([...filtered.counts]).toEqual([["shares", 1], ["price", 2]]);
  });

  it("sums up the rows", () => {
    expect(rowSummary(filing({ rows: [{ row, replaces: null, replaced_by: null }] }))).toBe("1 row; none replaced since.");
    expect(
      rowSummary(
        filing({
          rows: [
            { row, replaces: null, replaced_by: { row, changed: ["shares"] } },
            { row, replaces: null, replaced_by: { row, changed: [] } },
          ],
        }),
      ),
    ).toBe("2 rows; 2 replaced by a later amendment, 1 of them with different values.");
    expect(rowSummary(filing({ held_rows: [row] }))).toContain("not applied");
  });
});
