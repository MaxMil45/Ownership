-- Fund families (Phase 2 P5): the other managers a 13F names (ADR 0013).
-- Append-only facts of a filing; name and SEC number only.
--   reported_by: the cover page's list of managers that report this
--                manager's holdings (a 13F notice or combination report);
--   included:    the summary page's managers whose holdings are included in
--                this filing.
CREATE TABLE f13_other_manager (
    accession   TEXT NOT NULL REFERENCES f13_filing (accession),
    kind        TEXT NOT NULL CHECK (kind IN ('reported_by', 'included')),
    sequence    INTEGER NOT NULL,
    other_cik   BIGINT,
    other_name  TEXT NOT NULL,
    PRIMARY KEY (accession, kind, sequence)
);

CREATE INDEX f13_other_manager_cik ON f13_other_manager (other_cik) WHERE other_cik IS NOT NULL;

-- Which investor reports for which: the parent's 13F reports contain the
-- child's holdings. NULL for relationships that have no direction.
ALTER TABLE investor_relationship ADD COLUMN parent TEXT;
