-- Holding-only rows and per-row security titles / nature of ownership for
-- Forms 3/4/5. New tables only; existing ledger tables and rows are unchanged.
-- All three tables are append-only, like the rest of the ledger (ADR 0002).

-- Marks that a filing's holdings and trade-row details have been loaded, so
-- "this filing states no holdings" differs from "details not loaded yet".
CREATE TABLE ownership_filing_detail (
    accession        TEXT PRIMARY KEY REFERENCES filing (accession),
    period_of_report DATE,
    loaded_at        TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- Security title and indirect-ownership explanation for each trade row in
-- insider_transaction or amendment_transaction (keyed by the same row_in_filing).
CREATE TABLE insider_transaction_detail (
    accession           TEXT NOT NULL REFERENCES filing (accession),
    row_in_filing       INTEGER NOT NULL CHECK (row_in_filing >= 0),
    security_title      TEXT NOT NULL,
    nature_of_ownership TEXT,
    PRIMARY KEY (accession, row_in_filing)
);

-- Holding-only rows (nonDerivativeHolding and derivativeHolding) as filed.
-- A holding has no transaction date; its date is period_of_report.
CREATE TABLE ownership_holding (
    accession           TEXT NOT NULL REFERENCES filing (accession),
    row_in_filing       INTEGER NOT NULL CHECK (row_in_filing >= 0),
    issuer_cik          BIGINT NOT NULL,
    owner_cik           BIGINT NOT NULL,
    is_derivative       BOOLEAN NOT NULL,
    period_of_report    DATE,
    security_title      TEXT NOT NULL,
    shares              NUMERIC,
    direct_indirect     CHAR(1) CHECK (direct_indirect IN ('D', 'I')),
    nature_of_ownership TEXT,
    PRIMARY KEY (accession, row_in_filing)
);

CREATE INDEX ownership_holding_issuer ON ownership_holding (issuer_cik);

CREATE TRIGGER ownership_filing_detail_append_only
    BEFORE UPDATE OR DELETE ON ownership_filing_detail
    FOR EACH ROW EXECUTE FUNCTION reject_mutation();

CREATE TRIGGER insider_transaction_detail_append_only
    BEFORE UPDATE OR DELETE ON insider_transaction_detail
    FOR EACH ROW EXECUTE FUNCTION reject_mutation();

CREATE TRIGGER ownership_holding_append_only
    BEFORE UPDATE OR DELETE ON ownership_holding
    FOR EACH ROW EXECUTE FUNCTION reject_mutation();
