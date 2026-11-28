-- The SEC's list of companies with a ticker (company_tickers.json) and the
-- links of 13F holdings to companies (ADR 0012, plan Phase 2 P1/P2).
--
-- sec_company is derived: replaced whole on each load of the file. It names
-- companies that file no Forms 3/4/5 (foreign issuers filing 20-F/40-F, ETF
-- trusts), so their 13F holdings can be linked and they get a company page.

CREATE TABLE sec_company (
    cik             BIGINT NOT NULL,
    ticker          TEXT NOT NULL,
    name            TEXT NOT NULL,
    PRIMARY KEY (cik, ticker)
);

CREATE INDEX sec_company_ticker ON sec_company (upper(ticker));

CREATE TABLE sec_company_load (
    loaded_at       TIMESTAMPTZ NOT NULL DEFAULT now(),
    source          TEXT NOT NULL,
    rows            INTEGER NOT NULL,
    file_sha256     TEXT NOT NULL
);

-- Which company each 13F holding is of. Derived, so holdings (append-only,
-- as filed) can be linked again when the name sources improve: `oe bulk-13f
-- --relink` re-reads the kept zips and replaces these rows.
CREATE TABLE f13_holding_link (
    accession       TEXT NOT NULL,
    line            INTEGER NOT NULL,
    issuer_cik      BIGINT,
    security_key    TEXT NOT NULL,
    -- forms345 (an issuer name from Forms 3/4/5) or sec_list (company_tickers.json)
    linked_by       TEXT,
    PRIMARY KEY (accession, line)
);

INSERT INTO f13_holding_link (accession, line, issuer_cik, security_key, linked_by)
SELECT accession, line, issuer_cik, security_key, CASE WHEN issuer_cik IS NULL THEN NULL ELSE 'forms345' END
FROM f13_holding;
