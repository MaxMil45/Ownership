-- One name per company the ledger or the funds' reports know, so company
-- search and company pages cover every issuer, not only those with events
-- (roadmap Phase 2 P1). Derived, replaced whole by `oe company-directory`.
--
-- source: forms345 = the latest name and ticker as the company's own
-- Forms 3/4/5 filed them; sec_list = the SEC's ticker list; f13 = the name
-- funds filed for a holding linked to the company (a last resort: 13F
-- names are short and upper case).
CREATE TABLE issuer_directory (
    cik     BIGINT PRIMARY KEY,
    name    TEXT NOT NULL,
    ticker  TEXT,
    source  TEXT NOT NULL CHECK (source IN ('forms345', 'sec_list', 'f13')),
    filings BIGINT NOT NULL DEFAULT 0,
    last_on DATE
);

CREATE INDEX issuer_directory_name_trgm ON issuer_directory USING gin (name public.gin_trgm_ops);
CREATE INDEX issuer_directory_ticker ON issuer_directory (upper(ticker));
