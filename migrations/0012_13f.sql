-- Form 13F holdings of institutional managers (ADR 0012), from the SEC's
-- quarterly Form 13F Data Sets.
--
-- f13_filing and f13_holding are the filings as filed (append-only, like the
-- rest of the ledger). No manager address, no signature block, and no CUSIP
-- (a licensed identifier, ADR 0003): holdings are linked to companies at
-- load time and keep only the company's CIK.
--
-- f13_position and f13_manager are derived and rebuilt after every load: each
-- manager's holdings for each quarter as amended (the latest original or
-- restatement, plus amendments that add new holdings).

CREATE TABLE f13_data_set (
    name            TEXT PRIMARY KEY,         -- 2023q4 or 01mar2026-31may2026
    url             TEXT NOT NULL,
    starts_on       DATE NOT NULL,
    ends_on         DATE NOT NULL,
    filings         INTEGER NOT NULL,
    holdings        INTEGER NOT NULL,
    linked_holdings INTEGER NOT NULL,
    loaded_at       TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE f13_filing (
    accession       TEXT PRIMARY KEY,
    filer_cik       BIGINT NOT NULL,
    filer_name      TEXT NOT NULL,
    period          DATE NOT NULL,            -- the quarter end reported on
    filed_on        DATE NOT NULL,            -- public from this day
    submission_type TEXT NOT NULL,            -- 13F-HR, 13F-HR/A, 13F-NT, 13F-NT/A
    report_type     TEXT NOT NULL,            -- 13F HOLDINGS REPORT, 13F NOTICE, 13F COMBINATION REPORT
    is_amendment    BOOLEAN NOT NULL,
    amendment_no    INTEGER,
    amendment_type  TEXT,                     -- RESTATEMENT or NEW HOLDINGS
    entry_total     BIGINT,
    value_total     DOUBLE PRECISION,         -- dollars
    data_set        TEXT NOT NULL REFERENCES f13_data_set (name)
);

CREATE INDEX f13_filing_filer ON f13_filing (filer_cik, period);

CREATE TABLE f13_holding (
    accession       TEXT NOT NULL REFERENCES f13_filing (accession),
    line            INTEGER NOT NULL,
    issuer_cik      BIGINT,                   -- the company, when linked
    issuer_name     TEXT NOT NULL,            -- as filed
    class_title     TEXT NOT NULL,            -- as filed
    figi            TEXT,
    put_call        TEXT,                     -- PUT, CALL or NULL
    share_type      TEXT NOT NULL,            -- SH or PRN
    shares          DOUBLE PRECISION NOT NULL,
    value_usd       DOUBLE PRECISION NOT NULL,
    -- The same security across a manager's quarters: company (or name),
    -- class, put/call and share type.
    security_key    TEXT NOT NULL,
    PRIMARY KEY (accession, line)
);

CREATE TRIGGER f13_filing_append_only BEFORE UPDATE OR DELETE ON f13_filing
    FOR EACH ROW EXECUTE FUNCTION reject_mutation();
CREATE TRIGGER f13_holding_append_only BEFORE UPDATE OR DELETE ON f13_holding
    FOR EACH ROW EXECUTE FUNCTION reject_mutation();

CREATE TABLE f13_position (
    filer_cik       BIGINT NOT NULL,
    period          DATE NOT NULL,
    security_key    TEXT NOT NULL,
    issuer_cik      BIGINT,
    issuer_name     TEXT NOT NULL,
    class_title     TEXT NOT NULL,
    put_call        TEXT,
    share_type      TEXT NOT NULL,
    shares          DOUBLE PRECISION NOT NULL,
    value_usd       DOUBLE PRECISION NOT NULL,
    filed_on        DATE NOT NULL,            -- the latest filing it comes from
    accession       TEXT NOT NULL,            -- the original or restatement
    -- 3: the value was filed in thousands by mistake and multiplied by
    -- 1,000; -3: filed in dollars when thousands were due, divided; 0: as
    -- filed. Judged against the median price other managers wrote.
    value_scaled    SMALLINT NOT NULL DEFAULT 0,
    PRIMARY KEY (filer_cik, period, security_key)
);

CREATE INDEX f13_position_issuer ON f13_position (issuer_cik, period) WHERE issuer_cik IS NOT NULL;

CREATE TABLE f13_manager (
    filer_cik       BIGINT PRIMARY KEY,
    name            TEXT NOT NULL,            -- as on the latest filing
    first_period    DATE NOT NULL,
    latest_period   DATE NOT NULL,
    latest_filed_on DATE NOT NULL,
    positions       INTEGER NOT NULL,         -- in the latest period
    value_usd       DOUBLE PRECISION NOT NULL -- in the latest period
);

-- Derived: each quarter's coverage, so pages can pick the latest complete one.
CREATE TABLE f13_period (
    period          DATE PRIMARY KEY,
    managers        INTEGER NOT NULL,
    positions       INTEGER NOT NULL,
    value_usd       DOUBLE PRECISION NOT NULL
);
