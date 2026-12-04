-- Form N-PORT: what each mutual fund and ETF (fund series) held (ADR 0014,
-- roadmap Phase 3). Stock only (common and preferred, in shares), summed per
-- report and security. All derived from the SEC's quarterly data-set zips
-- kept in data/nport/: `oe bulk-nport` replaces a data set's rows whole
-- (the zip is the record; nothing here is edited by hand). No addresses,
-- phones, LEIs, CUSIPs or ISINs are stored.

CREATE TABLE nport_data_set (
    name        TEXT PRIMARY KEY,           -- 2026q3
    url         TEXT NOT NULL,
    filings     INTEGER NOT NULL,
    holdings    INTEGER NOT NULL,
    linked      INTEGER NOT NULL,
    loaded_at   TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE nport_filing (
    accession       TEXT PRIMARY KEY,
    data_set        TEXT NOT NULL REFERENCES nport_data_set(name),
    registrant_cik  BIGINT NOT NULL,
    registrant_name TEXT NOT NULL,
    -- S000004310, or 'r<registrant CIK>:<series name>' when the report has no id.
    series_key      TEXT NOT NULL,
    series_id       TEXT,
    series_name     TEXT NOT NULL,
    report_date     DATE NOT NULL,
    filed_on        DATE NOT NULL,
    sub_type        TEXT NOT NULL,
    net_assets      DOUBLE PRECISION
);
CREATE INDEX nport_filing_series ON nport_filing (series_key, report_date);
CREATE INDEX nport_filing_registrant ON nport_filing (registrant_cik);

CREATE TABLE nport_holding (
    accession     TEXT NOT NULL REFERENCES nport_filing(accession),
    line          INTEGER NOT NULL,
    issuer_cik    BIGINT,
    issuer_name   TEXT NOT NULL,
    title         TEXT NOT NULL,
    asset_cat     TEXT NOT NULL,                 -- EC or EP
    short         BOOLEAN NOT NULL,
    shares        DOUBLE PRECISION NOT NULL,
    value_usd     DOUBLE PRECISION NOT NULL,
    pct_of_fund   DOUBLE PRECISION,
    country       TEXT,
    linked_by     TEXT,                          -- cusip_name, ticker, or NULL
    PRIMARY KEY (accession, line)
);
CREATE INDEX nport_holding_issuer ON nport_holding (issuer_cik) WHERE issuer_cik IS NOT NULL;

-- The report that counts for each fund and date: the latest filed (an
-- amendment restates the whole report). Rebuilt after every load.
CREATE TABLE nport_current (
    series_key    TEXT NOT NULL,
    report_date   DATE NOT NULL,
    accession     TEXT NOT NULL,
    PRIMARY KEY (series_key, report_date)
);
CREATE INDEX nport_current_accession ON nport_current (accession);
