-- Trusts that run several funds (iShares Trust, Vanguard Index Funds,
-- Schwab Strategic Trust), from the SEC's list of fund share classes
-- (company_tickers_mf.json). Derived, replaced on each load. A CIK with two or
-- more fund series is not one company: 13F holdings are never linked to it,
-- so different funds are not added up on one company page.

CREATE TABLE sec_fund_trust (
    cik             BIGINT PRIMARY KEY,
    series          INTEGER NOT NULL
);
