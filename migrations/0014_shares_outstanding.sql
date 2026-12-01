-- Shares outstanding per company, from the SEC's XBRL frames (one value per
-- company per calendar quarter, as last filed): the denominator for "percent
-- of the company" in 13F holdings (roadmap Phase 3, ADR 0012 addendum 2).
-- All derived and replaced on each load.

CREATE TABLE shares_outstanding_fact (
    concept         TEXT NOT NULL,            -- dei:EntityCommonStockSharesOutstanding or us-gaap:CommonStockSharesOutstanding
    frame           TEXT NOT NULL,            -- CY2026Q2I
    frame_end       DATE NOT NULL,            -- the quarter end the frame stands for
    cik             BIGINT NOT NULL,
    as_of           DATE NOT NULL,            -- the date the count is as of
    shares          DOUBLE PRECISION NOT NULL,
    accession       TEXT NOT NULL,            -- the filing it comes from
    PRIMARY KEY (concept, frame, cik)
);

CREATE INDEX shares_outstanding_fact_cik ON shares_outstanding_fact (cik, frame_end);

CREATE TABLE shares_outstanding_load (
    concept         TEXT NOT NULL,
    frame           TEXT NOT NULL,
    rows            INTEGER NOT NULL,
    file_sha256     TEXT NOT NULL,
    loaded_at       TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (concept, frame)
);

-- The count used for each company at each 13F quarter end: the frame of
-- that quarter if the company is in it, else its latest count from up to 15
-- months earlier (companies that report once a year). The cover-page count
-- (dei) before the balance-sheet count (us-gaap).
CREATE TABLE issuer_shares (
    issuer_cik      BIGINT NOT NULL,
    period          DATE NOT NULL,
    shares          DOUBLE PRECISION NOT NULL,
    as_of           DATE NOT NULL,
    concept         TEXT NOT NULL,
    accession       TEXT NOT NULL,
    PRIMARY KEY (issuer_cik, period)
);

-- A 13F position whose value per share is over five times off the median of
-- what other managers reported for the same security that quarter has a share
-- count that cannot be right as filed: marked by the rebuild and left out of
-- company totals ("percent of the company" would otherwise be wrong).
ALTER TABLE f13_position ADD COLUMN shares_suspect BOOLEAN NOT NULL DEFAULT false;
