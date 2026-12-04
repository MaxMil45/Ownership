-- Evidence studies (roadmap Phase 4, studies/method.v1.md). Derived: every
-- table here is rebuilt from the ledger, the price file and the specs.
CREATE TABLE study_run (
    run_id       BIGSERIAL PRIMARY KEY,
    study_id     TEXT NOT NULL,          -- e.g. insider.buy_by_role@1
    method       TEXT NOT NULL,          -- e.g. method@1
    spec_sha256  TEXT NOT NULL,          -- of the spec text compiled into oe
    ledger_date  DATE,                   -- latest filing acceptance date (US Eastern)
    price_end    DATE,                   -- last day of the benchmark series
    draws        INTEGER NOT NULL,
    seed         BIGINT NOT NULL,
    comparisons  INTEGER NOT NULL,       -- k: groups + contrasts
    seconds      DOUBLE PRECISION NOT NULL,
    run_at       TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX study_run_study ON study_run (study_id, run_at);

-- One row per group and horizon, and per contrast (horizon 252).
CREATE TABLE study_figure (
    run_id        BIGINT NOT NULL REFERENCES study_run (run_id) ON DELETE CASCADE,
    kind          TEXT NOT NULL CHECK (kind IN ('group', 'contrast')),
    grp           TEXT NOT NULL,         -- group name, or "a - b" for a contrast
    horizon       INTEGER NOT NULL,
    population    BIGINT NOT NULL,
    no_series     BIGINT NOT NULL,
    no_entry      BIGINT NOT NULL,
    too_recent    BIGINT NOT NULL,
    ended         BIGINT NOT NULL,
    measured      BIGINT NOT NULL,
    no_cell       BIGINT NOT NULL,       -- measured, but no yardstick cell
    median_m      DOUBLE PRECISION,
    m_lo          DOUBLE PRECISION,
    m_hi          DOUBLE PRECISION,
    m_adj_lo      DOUBLE PRECISION,
    m_adj_hi      DOUBLE PRECISION,
    share_beat    DOUBLE PRECISION,
    share_lo      DOUBLE PRECISION,
    share_hi      DOUBLE PRECISION,
    share_adj_lo  DOUBLE PRECISION,
    share_adj_hi  DOUBLE PRECISION,
    median_x      DOUBLE PRECISION,
    median_r      DOUBLE PRECISION,
    median_sector_m DOUBLE PRECISION,
    sector_n      BIGINT,
    ended_median_r63 DOUBLE PRECISION,
    ended_r63_n   BIGINT,
    PRIMARY KEY (run_id, kind, grp, horizon)
);

-- The cases of the latest run of each study: receipts and statuses only.
CREATE TABLE study_case (
    run_id      BIGINT NOT NULL REFERENCES study_run (run_id) ON DELETE CASCADE,
    grp         TEXT NOT NULL,
    kind        TEXT NOT NULL,
    ref         TEXT NOT NULL,
    issuer_cik  BIGINT,
    known_on    DATE NOT NULL,
    entry_day   DATE,
    status      TEXT NOT NULL CHECK (status IN ('no_series', 'no_entry', 'too_recent', 'ended', 'measured')),
    size_band   TEXT,
    receipt     TEXT,
    PRIMARY KEY (run_id, kind, ref)
);
