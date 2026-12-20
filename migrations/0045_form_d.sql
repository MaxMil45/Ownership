-- Form D notices of exempt private offerings (ADR 0019), from the SEC's quarterly
-- Form D Data Sets. The tables hold the filings as filed and are append-only;
-- "the offering as known on a day" is the latest filing with the same SEC file
-- number and filed_on <= that day.
--
-- No street, city, zip or phone column anywhere, for an issuer or a person (the
-- issuer keeps only its state or country code, as `region`). No recipients
-- (placement agents) and no signatures.

CREATE TABLE form_d_data_set (
    name            TEXT PRIMARY KEY,          -- 2026q3
    url             TEXT NOT NULL,
    filings         INTEGER NOT NULL,
    related_persons INTEGER NOT NULL,
    test_filings    INTEGER NOT NULL,          -- left out
    bad_filings     INTEGER NOT NULL,          -- left out: no issuer, offering or date
    loaded_at       TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE form_d_filing (
    accession         TEXT PRIMARY KEY,
    file_number       TEXT,                    -- 021-..., shared by an offering's D and D/As
    filed_on          DATE NOT NULL,           -- known_on: public from this day
    submission_type   TEXT NOT NULL,           -- D or D/A
    issuer_cik        BIGINT,
    issuer_name       TEXT NOT NULL,           -- as filed
    other_issuers     INTEGER NOT NULL DEFAULT 0,
    entity_type       TEXT,
    entity_type_other TEXT,
    jurisdiction      TEXT,                    -- of incorporation
    year_of_inc       INTEGER,
    region            TEXT,                    -- state or country code of the issuer
    data_set          TEXT NOT NULL REFERENCES form_d_data_set (name)
);

CREATE INDEX form_d_filing_issuer ON form_d_filing (issuer_cik, filed_on) WHERE issuer_cik IS NOT NULL;
CREATE INDEX form_d_filing_file_number ON form_d_filing (file_number, filed_on);

CREATE TABLE form_d_offering (
    accession          TEXT PRIMARY KEY REFERENCES form_d_filing (accession),
    industry_group     TEXT,
    fund_type          TEXT,
    exemptions         TEXT[] NOT NULL DEFAULT '{}',  -- 06b, 06c, 04, 3C.7 ...
    is_amendment       BOOLEAN NOT NULL,
    previous_accession TEXT,
    first_sale_on      DATE,                    -- valid_on of the sales
    yet_to_occur       BOOLEAN NOT NULL,
    more_than_one_year BOOLEAN NOT NULL,
    security_types     TEXT[] NOT NULL DEFAULT '{}',
    minimum_investment DOUBLE PRECISION,
    total_offering     DOUBLE PRECISION,
    total_offering_indefinite BOOLEAN NOT NULL,
    amount_sold        DOUBLE PRECISION,
    remaining          DOUBLE PRECISION,
    remaining_indefinite BOOLEAN NOT NULL,
    investors          INTEGER,
    non_accredited     INTEGER,
    sales_commission   DOUBLE PRECISION,
    finders_fee        DOUBLE PRECISION
);

CREATE TABLE form_d_related_person (
    accession      TEXT NOT NULL REFERENCES form_d_filing (accession),
    seq            INTEGER NOT NULL,
    name           TEXT NOT NULL,              -- first, middle, last as filed
    relationships  TEXT[] NOT NULL DEFAULT '{}', -- Executive Officer, Director, Promoter
    clarification  TEXT,                       -- cut at 200 characters
    PRIMARY KEY (accession, seq)
);

CREATE TRIGGER form_d_filing_append_only BEFORE UPDATE OR DELETE ON form_d_filing
    FOR EACH ROW EXECUTE FUNCTION reject_mutation();
CREATE TRIGGER form_d_offering_append_only BEFORE UPDATE OR DELETE ON form_d_offering
    FOR EACH ROW EXECUTE FUNCTION reject_mutation();
CREATE TRIGGER form_d_related_person_append_only BEFORE UPDATE OR DELETE ON form_d_related_person
    FOR EACH ROW EXECUTE FUNCTION reject_mutation();
