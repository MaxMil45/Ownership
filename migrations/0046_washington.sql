-- Lobbying reports and federal contracts per company (ADR 0020).
--
-- Lobbying reports (lda.gov) are append-only and point in time: a report is
-- known from known_on, the US Eastern date it was posted, and an amendment is
-- a complete new report. No address, phone, contact, poster, lobbyist name,
-- conviction or DUNS column anywhere: only the number of lobbyists and how
-- many state a former government position.
--
-- Contract figures (usaspending.gov) are that service's own totals, revised
-- there at any time: derived rows, replaced per recipient, dated by the fetch
-- day. They must never feed a study, model or the Lab as if known earlier.

CREATE TABLE lda_report (
    uuid              TEXT PRIMARY KEY,
    filing_type       TEXT NOT NULL,           -- Q1, 2A, 3T, RR, ...
    year              INTEGER NOT NULL,
    period            TEXT NOT NULL,           -- first_quarter, ...
    posted_at         TIMESTAMPTZ NOT NULL,
    known_on          DATE NOT NULL,           -- US Eastern date of posted_at
    client_id         BIGINT NOT NULL,
    client_name       TEXT NOT NULL,
    registrant_id     BIGINT NOT NULL,
    registrant_name   TEXT NOT NULL,
    income            DOUBLE PRECISION,        -- NULL: under $5,000 or none reported
    expenses          DOUBLE PRECISION,        -- NULL: the same
    lobbyists         INTEGER NOT NULL,
    covered_positions INTEGER NOT NULL,        -- state a former government position
    document_url      TEXT NOT NULL,
    loaded_at         TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX lda_report_period ON lda_report (year, period);
CREATE INDEX lda_report_client ON lda_report (client_name);
CREATE INDEX lda_report_client_id ON lda_report (client_id);

CREATE TABLE lda_activity (
    report_uuid         TEXT NOT NULL REFERENCES lda_report (uuid),
    seq                 INTEGER NOT NULL,
    issue_code          TEXT NOT NULL,
    issue_name          TEXT NOT NULL,
    description         TEXT NOT NULL,
    government_entities TEXT[] NOT NULL DEFAULT '{}',
    PRIMARY KEY (report_uuid, seq)
);

CREATE TRIGGER lda_report_append_only BEFORE UPDATE OR DELETE ON lda_report
    FOR EACH ROW EXECUTE FUNCTION reject_mutation();
CREATE TRIGGER lda_activity_append_only BEFORE UPDATE OR DELETE ON lda_activity
    FOR EACH ROW EXECUTE FUNCTION reject_mutation();

-- What has been read in full. A sweep of one (year, period) or of everything
-- posted after a day (since). Complete: the service's count equals the
-- distinct reports kept.
CREATE TABLE lda_sweep (
    id          BIGSERIAL PRIMARY KEY,
    year        INTEGER,
    period      TEXT,
    since       DATE,
    started_at  TIMESTAMPTZ NOT NULL,
    finished_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    expected    BIGINT NOT NULL,
    kept        BIGINT NOT NULL,
    complete    BOOLEAN NOT NULL,
    advances    BOOLEAN NOT NULL DEFAULT false  -- moves the incremental start
);

-- Derived: client names that equal a company's name (rebuilt when names change).
CREATE TABLE lda_client_link (
    client_name TEXT PRIMARY KEY,
    issuer_cik  BIGINT NOT NULL,
    rule        TEXT NOT NULL
);
CREATE INDEX lda_client_link_issuer ON lda_client_link (issuer_cik);

-- Derived: matched contract recipients (levels P and R) and their figures.
CREATE TABLE contract_recipient (
    recipient_id TEXT PRIMARY KEY,
    uei          TEXT,
    name         TEXT NOT NULL,
    level        TEXT NOT NULL CHECK (level IN ('P', 'R')),
    issuer_cik   BIGINT NOT NULL,
    rule         TEXT NOT NULL,
    last_12m     DOUBLE PRECISION,
    fetched_on   DATE NOT NULL
);
CREATE INDEX contract_recipient_issuer ON contract_recipient (issuer_cik);

CREATE TABLE contract_year (
    recipient_id TEXT NOT NULL REFERENCES contract_recipient (recipient_id) ON DELETE CASCADE,
    fiscal_year  INTEGER NOT NULL,
    amount       DOUBLE PRECISION NOT NULL,
    PRIMARY KEY (recipient_id, fiscal_year)
);

CREATE TABLE contract_agency (
    recipient_id TEXT NOT NULL REFERENCES contract_recipient (recipient_id) ON DELETE CASCADE,
    rank         INTEGER NOT NULL,
    agency       TEXT NOT NULL,
    amount       DOUBLE PRECISION NOT NULL,
    PRIMARY KEY (recipient_id, rank)
);

CREATE TABLE contract_run (
    id          BIGSERIAL PRIMARY KEY,
    started_at  TIMESTAMPTZ NOT NULL,
    finished_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    listed      INTEGER NOT NULL,   -- recipients of levels P and R
    linked      INTEGER NOT NULL,
    fetched     INTEGER NOT NULL,   -- recipients whose figures were written
    failed      INTEGER NOT NULL,
    complete    BOOLEAN NOT NULL    -- every linked recipient handled
);
