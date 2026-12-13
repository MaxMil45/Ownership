-- research.sc13d_history@1 (research/specs/sc13d_history.v1.md): pre-XML
-- Schedule 13D originals 2015-2024 read by the frozen rules extractor E1.
-- Append-only: a re-run inserts only new accessions. No addresses, no CUSIPs.
CREATE TABLE IF NOT EXISTS schedule13_text_filing (
    accession            TEXT PRIMARY KEY,
    listed_cik           BIGINT      NOT NULL,
    known_on             DATE        NOT NULL,
    accepted_eastern     TEXT,
    status               TEXT        NOT NULL
        CHECK (status IN ('ok', 'unreadable', 'not_13d', 'missing')),
    subject_cik          BIGINT,
    filer_ciks           TEXT,
    event_date           DATE,
    event_date_suspect   BOOLEAN     NOT NULL DEFAULT false,
    largest_percent      DOUBLE PRECISION,
    largest_shares       DOUBLE PRECISION,
    persons              INTEGER,
    item4_group          TEXT,
    item4_text           TEXT,
    raw_sha256           TEXT,
    raw_bytes            BIGINT,
    extractor            TEXT        NOT NULL,
    loaded_at            TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX IF NOT EXISTS schedule13_text_filing_subject
    ON schedule13_text_filing (subject_cik, known_on);

CREATE TRIGGER schedule13_text_filing_append_only
    BEFORE UPDATE OR DELETE ON schedule13_text_filing
    FOR EACH ROW EXECUTE FUNCTION reject_mutation();

-- One row per load: the spec's checks C1-C4 and whether every one passed.
CREATE TABLE IF NOT EXISTS schedule13_text_load (
    id          BIGSERIAL   PRIMARY KEY,
    loaded_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    extractor   TEXT        NOT NULL,
    population  INTEGER     NOT NULL,
    inserted    INTEGER     NOT NULL,
    checks      TEXT        NOT NULL,
    accepted    BOOLEAN     NOT NULL
);
