-- The primary document of each 8-K that lists Item 5.02 (events/specs/
-- company.leadership_change.v2.md), from the same bulk submissions.zip as
-- `issuer_filing_item`. Derived; `oe sec-filing-items` fills it (a repeat load
-- is harmless).
CREATE TABLE IF NOT EXISTS eight_k_document (
    accession         TEXT NOT NULL,
    issuer_cik        BIGINT NOT NULL,
    known_on          DATE NOT NULL,
    primary_document  TEXT NOT NULL,
    PRIMARY KEY (accession, issuer_cik)
);
CREATE INDEX IF NOT EXISTS eight_k_document_day ON eight_k_document (known_on);
