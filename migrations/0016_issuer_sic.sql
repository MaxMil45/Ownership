-- Each company's SIC code (standard industry classification) and its
-- description, as the SEC's filing list states them. Derived: refreshed by
-- `oe sic-codes`. Used for the industry mix on a 13F manager's page.

CREATE TABLE issuer_sic (
    cik             BIGINT PRIMARY KEY,
    sic             TEXT NOT NULL,            -- '' when the SEC has none
    sic_description TEXT NOT NULL,
    fetched_on      DATE NOT NULL
);
