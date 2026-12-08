-- Inputs of `company.bankruptcy@1` (models/specs/company.bankruptcy.v1.md,
-- ADR 0016 addendum 4). Derived from the SEC's bulk submissions.zip and
-- companyfacts.zip; rebuildable by `oe sec-filing-items` and
-- `oe companyfacts-financials`.

-- Form 8-K items (one row per item) and late-filing notices (item '').
CREATE TABLE IF NOT EXISTS issuer_filing_item (
    issuer_cik  BIGINT NOT NULL,
    known_on    DATE NOT NULL,
    form        TEXT NOT NULL,
    accession   TEXT NOT NULL,
    item        TEXT NOT NULL DEFAULT '',
    PRIMARY KEY (accession, issuer_cik, item)
);
CREATE INDEX IF NOT EXISTS issuer_filing_item_issuer
    ON issuer_filing_item (issuer_cik, known_on);
CREATE INDEX IF NOT EXISTS issuer_filing_item_item
    ON issuer_filing_item (item, known_on);

-- US-GAAP USD facts as first reported (earliest `filed` per concept and period).
-- `period_start` is '' for balance-sheet instants.
CREATE TABLE IF NOT EXISTS financial_fact (
    cik          BIGINT NOT NULL,
    concept      TEXT NOT NULL,
    period_start TEXT NOT NULL DEFAULT '',
    period_end   DATE NOT NULL,
    filed        DATE NOT NULL,
    value        DOUBLE PRECISION NOT NULL,
    accession    TEXT NOT NULL,
    PRIMARY KEY (cik, concept, period_start, period_end)
);
CREATE INDEX IF NOT EXISTS financial_fact_filed ON financial_fact (cik, filed);

-- One line per bulk file read.
CREATE TABLE IF NOT EXISTS sec_bulk_load (
    id         BIGSERIAL PRIMARY KEY,
    name       TEXT NOT NULL,
    loaded_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    companies  BIGINT NOT NULL,
    rows_added BIGINT NOT NULL
);
