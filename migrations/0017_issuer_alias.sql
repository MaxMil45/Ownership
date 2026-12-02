-- Former names of companies, from the SEC's filing list of each company
-- (formerNames): "Facebook Inc" until 2021-10-27 for Meta Platforms. Derived,
-- replaced whole by `oe aliases`. Company search also looks here, so an old
-- name finds the company, and company pages say what it was called.

CREATE TABLE issuer_alias (
    cik             BIGINT NOT NULL,
    name            TEXT NOT NULL,
    from_on         DATE,
    to_on           DATE,
    PRIMARY KEY (cik, name)
);
