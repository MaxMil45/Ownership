-- Form N-PX: how funds and 13F managers voted (ADR 0021, show-more topic 8).
-- Loaded by `oe npx` from the reduced filings kept in data/npx/. Only votes on
-- companies linked to a CIK are stored, summed per filing, fund series,
-- company, meeting and matter wording. No addresses, phones, signers, contact
-- names, CUSIPs or ISINs.

CREATE TABLE npx_filing (
    filing_no        SERIAL PRIMARY KEY,
    accession        TEXT NOT NULL UNIQUE,
    form             TEXT NOT NULL,              -- N-PX or N-PX/A
    filer_cik        BIGINT NOT NULL,
    filer_name       TEXT NOT NULL,
    filer_kind       TEXT NOT NULL CHECK (filer_kind IN ('fund', 'manager')),
    report_type      TEXT,
    period           DATE NOT NULL,              -- 30 June of the season
    filed_on         DATE NOT NULL,
    accepted_at      TIMESTAMPTZ NOT NULL,
    known_on         DATE NOT NULL,              -- US Eastern acceptance date
    amendment_type   TEXT,                       -- RESTATEMENT or NEW PROXY
    amendment_no     INTEGER,
    url              TEXT NOT NULL,
    table_rows       BIGINT NOT NULL,            -- vote rows in the filing
    bad_rows         BIGINT NOT NULL,            -- rows that could not be read
    kept_rows        BIGINT NOT NULL,            -- summed rows of linked companies
    unlinked_rows    BIGINT NOT NULL,            -- summed rows left out: no company
    -- Management-recommendation column not usable (it holds the recommendation,
    -- not whether it was followed): left out of the with/against figures.
    mgmt_suspect     BOOLEAN NOT NULL,
    -- Derived (ADR 0021, 7): false when a later restatement replaces the whole
    -- report; superseded_series lists series replaced when not all are.
    counts           BOOLEAN NOT NULL DEFAULT true,
    superseded_series INTEGER[] NOT NULL DEFAULT '{}',
    -- Whether npx_filer_meeting includes this report (and its flags above).
    summed           BOOLEAN NOT NULL DEFAULT false,
    loaded_at        TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX npx_filing_filer ON npx_filing (filer_cik, period);

CREATE TABLE npx_series (
    filing_no   INTEGER NOT NULL REFERENCES npx_filing ON DELETE CASCADE,
    series      INTEGER NOT NULL,                -- S000002839 -> 2839
    series_id   TEXT NOT NULL,
    name        TEXT NOT NULL,
    PRIMARY KEY (filing_no, series)
);
CREATE INDEX npx_series_id ON npx_series (series);

-- One matter: a company, a meeting date and a wording (compared without case,
-- punctuation or item numbers). Two wordings of one proposal stay apart.
CREATE TABLE npx_matter (
    matter_no    SERIAL PRIMARY KEY,
    issuer_cik   BIGINT NOT NULL,
    meeting_date DATE NOT NULL,
    key          TEXT NOT NULL,
    wording      TEXT NOT NULL,
    UNIQUE (issuer_cik, meeting_date, key)
);

-- Shares are NULL when zero (most rows fill two of them).
CREATE TABLE npx_vote (
    voted_for     DOUBLE PRECISION,
    against       DOUBLE PRECISION,
    abstain       DOUBLE PRECISION,
    withhold      DOUBLE PRECISION,
    other         DOUBLE PRECISION,
    with_mgmt     DOUBLE PRECISION,
    against_mgmt  DOUBLE PRECISION,
    no_rec        DOUBLE PRECISION,
    on_loan       DOUBLE PRECISION,
    matter_no     INTEGER NOT NULL,
    filing_no     INTEGER NOT NULL,
    series        INTEGER,                       -- NULL for managers
    categories    SMALLINT NOT NULL,             -- bits of the form's 14 categories
    by_holder     BOOLEAN                        -- proposed by a security holder
);
CREATE INDEX npx_vote_matter ON npx_vote (matter_no);
CREATE INDEX npx_vote_filing ON npx_vote (filing_no, series);
CREATE INDEX npx_vote_against ON npx_vote (filing_no, series) WHERE against_mgmt > 0;

-- Matters touched by a load and not yet summed again.
CREATE TABLE npx_pending (
    matter_no INTEGER PRIMARY KEY
);

-- Derived: what funds (kind 0) and managers (kind 1) did on each matter. The
-- two are never added together.
CREATE TABLE npx_matter_total (
    matter_no             INTEGER NOT NULL,
    kind                  SMALLINT NOT NULL,
    reports               INTEGER NOT NULL,      -- fund series or manager reports
    reports_against       INTEGER NOT NULL,      -- with a share against or withheld
    reports_against_mgmt  INTEGER NOT NULL,      -- with a share against management
    categories            SMALLINT NOT NULL,     -- the most used by filers
    by_holder             BOOLEAN,
    voted_for             DOUBLE PRECISION NOT NULL,
    against               DOUBLE PRECISION NOT NULL,
    abstain               DOUBLE PRECISION NOT NULL,
    withhold              DOUBLE PRECISION NOT NULL,
    other                 DOUBLE PRECISION NOT NULL,
    with_mgmt             DOUBLE PRECISION NOT NULL,  -- usable filings only
    against_mgmt          DOUBLE PRECISION NOT NULL,
    PRIMARY KEY (matter_no, kind)
);

-- Derived: how many reports voted at each meeting.
CREATE TABLE npx_meeting (
    issuer_cik   BIGINT NOT NULL,
    meeting_date DATE NOT NULL,
    kind         SMALLINT NOT NULL,
    reports      INTEGER NOT NULL,
    PRIMARY KEY (issuer_cik, meeting_date, kind)
);

-- Derived: what one filer (series 0: all its reports of a period) or one of its
-- fund series did at each meeting, so a fund's page need not add up a million
-- rows.
CREATE TABLE npx_filer_meeting (
    filer_cik            BIGINT NOT NULL,
    period               DATE NOT NULL,
    series               INTEGER NOT NULL,
    meeting_date         DATE NOT NULL,
    issuer_cik           BIGINT NOT NULL,
    matters              INTEGER NOT NULL,
    against_mgmt_matters INTEGER NOT NULL,   -- usable recommendation column only
    PRIMARY KEY (filer_cik, period, series, meeting_date, issuer_cik)
);
