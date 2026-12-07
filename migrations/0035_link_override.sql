-- f13_holding_link held one row per 13F line (55 M rows, 9.8 GB with its key),
-- but for 94% of them it only repeated what f13_holding already says: the
-- company the line was first linked to and its security key. Only the lines a
-- later relink changed (or that were linked from the SEC's company list) need
-- a row of their own.
--
--   f13_link_override   the lines whose link is not what f13_holding carries
--   f13_holding_link    a view with the old columns: an override row where
--                       there is one, else the holding's own values
--
-- Readers keep their SQL; `oe bulk-13f` and `--relink` write overrides only.
-- The old table is dropped only after the view is shown to give exactly the
-- same 55 M rows (the check below raises, and the whole migration rolls back,
-- if a single row differs).

CREATE TABLE f13_link_override (
    accession       TEXT NOT NULL,
    line            INTEGER NOT NULL,
    issuer_cik      BIGINT,
    security_key    TEXT NOT NULL,
    -- forms345 (an issuer name from Forms 3/4/5), sec_list (company_tickers.json) or NULL
    linked_by       TEXT,
    PRIMARY KEY (accession, line)
);

-- A line with no override is linked as its holding row says; its source is
-- then 'forms345' when it is linked at all.
INSERT INTO f13_link_override (accession, line, issuer_cik, security_key, linked_by)
SELECT l.accession, l.line, l.issuer_cik, l.security_key, l.linked_by
FROM f13_holding_link l
JOIN f13_holding h ON h.accession = l.accession AND h.line = l.line
WHERE l.issuer_cik IS DISTINCT FROM h.issuer_cik
   OR l.security_key <> h.security_key
   OR l.linked_by IS DISTINCT FROM (CASE WHEN h.issuer_cik IS NULL THEN NULL ELSE 'forms345' END);

CREATE VIEW f13_holding_link_new AS
SELECT h.accession, h.line,
       CASE WHEN o.accession IS NULL THEN h.issuer_cik ELSE o.issuer_cik END AS issuer_cik,
       CASE WHEN o.accession IS NULL THEN h.security_key ELSE o.security_key END AS security_key,
       CASE WHEN o.accession IS NULL
            THEN (CASE WHEN h.issuer_cik IS NULL THEN NULL ELSE 'forms345' END)
            ELSE o.linked_by END AS linked_by
FROM f13_holding h
LEFT JOIN f13_link_override o ON o.accession = h.accession AND o.line = h.line;

DO $$
DECLARE
    old_rows BIGINT;
    new_rows BIGINT;
    joined   BIGINT;
    differs  BIGINT;
BEGIN
    SELECT count(*) INTO old_rows FROM f13_holding_link;
    SELECT count(*) INTO new_rows FROM f13_holding;
    SELECT count(*), count(*) FILTER (WHERE n.issuer_cik IS DISTINCT FROM l.issuer_cik
                                         OR n.security_key <> l.security_key
                                         OR n.linked_by IS DISTINCT FROM l.linked_by)
      INTO joined, differs
    FROM f13_holding_link l
    JOIN f13_holding_link_new n ON n.accession = l.accession AND n.line = l.line;
    IF differs <> 0 OR joined <> old_rows OR joined <> new_rows THEN
        RAISE EXCEPTION 'f13_holding_link view differs from the table: % old rows, % holdings, % joined, % different',
            old_rows, new_rows, joined, differs;
    END IF;
END $$;

DROP TABLE f13_holding_link;
ALTER VIEW f13_holding_link_new RENAME TO f13_holding_link;
