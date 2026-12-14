-- Strategy Lab (ADR 0018, lab/method.v1.md). Derived tables are rebuilt by
-- `oe lab signals`; strategies, runs, frozen strategies and the paper book are
-- append-only. Nothing here is ever published or committed.

-- Shares traded per day, for the dollar-volume floor (filled by prices-import).
ALTER TABLE price_daily ADD COLUMN IF NOT EXISTS volume DOUBLE PRECISION;

-- One row per filing-derived event the lab strategies can select. Derived.
CREATE TABLE lab_signal (
    family      TEXT   NOT NULL,
    ref         TEXT   NOT NULL,            -- alert key, or issuer|owner|day|code
    issuer_cik  BIGINT NOT NULL,
    known_on    DATE   NOT NULL,            -- US Eastern day the filing became public
    receipt     TEXT,                       -- accession of the first filing
    attrs       JSONB  NOT NULL,            -- as filed and known on known_on
    PRIMARY KEY (family, ref)
);
CREATE INDEX lab_signal_family_day ON lab_signal (family, known_on);
CREATE INDEX lab_signal_issuer_day ON lab_signal (issuer_cik, known_on);

-- Companies with an accepted price series, by month and size band: the pool the
-- placebo draws from. Derived.
CREATE TABLE lab_pool (
    year        INTEGER NOT NULL,
    month       INTEGER NOT NULL,
    band        TEXT    NOT NULL,
    issuer_cik  BIGINT  NOT NULL,
    PRIMARY KEY (year, month, band, issuer_cik)
);

CREATE TABLE lab_signal_build (
    built_at    TIMESTAMPTZ NOT NULL DEFAULT now(),
    congress    BOOLEAN     NOT NULL,
    rows        BIGINT      NOT NULL,
    by_family   JSONB       NOT NULL
);

-- Strategies by canonical hash. A name can be reused; the hash is the identity.
CREATE TABLE lab_strategy (
    hash        TEXT PRIMARY KEY,
    name        TEXT NOT NULL,
    json        TEXT NOT NULL,              -- as the user wrote it
    canonical   TEXT NOT NULL,
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- Every backtest, including abandoned ones. A trial is a distinct hash with a
-- non-holdout run.
CREATE TABLE lab_run (
    run_id          BIGSERIAL PRIMARY KEY,
    strategy_hash   TEXT NOT NULL REFERENCES lab_strategy (hash),
    method          TEXT NOT NULL,
    run_at          TIMESTAMPTZ NOT NULL DEFAULT now(),
    price_end       DATE NOT NULL,
    window_start    DATE NOT NULL,
    window_end      DATE NOT NULL,
    is_holdout      BOOLEAN NOT NULL,
    trial_number    INTEGER,                -- development runs: 1 + distinct hashes before
    sharpe_monthly  DOUBLE PRECISION,
    result          JSONB NOT NULL          -- the whole result, no per-trade prices
);
CREATE INDEX lab_run_hash ON lab_run (strategy_hash, run_id DESC);

-- A strategy promoted to paper trading. One row per strategy, ever.
CREATE TABLE lab_frozen (
    strategy_hash   TEXT PRIMARY KEY REFERENCES lab_strategy (hash),
    name            TEXT NOT NULL,
    method          TEXT NOT NULL,
    frozen_at       TIMESTAMPTZ NOT NULL DEFAULT now(),
    freeze_sha256   TEXT NOT NULL
);

-- The paper book: each candidate logged once on the day it became known, before
-- its entry price exists, hash-chained per strategy.
CREATE TABLE lab_paper (
    strategy_hash   TEXT   NOT NULL REFERENCES lab_frozen (strategy_hash),
    seq             BIGINT NOT NULL,
    ref             TEXT   NOT NULL,
    issuer_cik      BIGINT NOT NULL,
    known_on        DATE   NOT NULL,
    receipt         TEXT,
    rank_value      DOUBLE PRECISION,
    logged_at       TEXT   NOT NULL,
    prev_hash       TEXT   NOT NULL,
    row_hash        TEXT   NOT NULL,
    PRIMARY KEY (strategy_hash, seq),
    UNIQUE (strategy_hash, ref)
);

-- Marks of the paper book, rebuilt from prices. Derived.
CREATE TABLE lab_paper_mark (
    strategy_hash   TEXT   NOT NULL,
    ref             TEXT   NOT NULL,
    entry_date      DATE,
    entry_close     DOUBLE PRECISION,
    exit_date       DATE,
    exit_close      DOUBLE PRECISION,
    last_date       DATE,
    last_close      DOUBLE PRECISION,
    spy_return      DOUBLE PRECISION,
    -- logged only after its entry close existed: shown, never counted as forward evidence
    late            BOOLEAN NOT NULL DEFAULT false,
    PRIMARY KEY (strategy_hash, ref)
);

DO $$
DECLARE t TEXT;
BEGIN
    FOREACH t IN ARRAY ARRAY['lab_strategy', 'lab_run', 'lab_frozen', 'lab_paper'] LOOP
        EXECUTE format(
            'CREATE TRIGGER %I BEFORE UPDATE OR DELETE ON %I
             FOR EACH ROW EXECUTE FUNCTION reject_mutation()', t || '_append_only', t);
        EXECUTE format(
            'CREATE TRIGGER %I BEFORE TRUNCATE ON %I
             FOR EACH STATEMENT EXECUTE FUNCTION reject_mutation()', t || '_no_truncate', t);
    END LOOP;
END $$;
