-- Pre-registered research models (ADR 0016).
-- Derived, rebuildable tables storing walk-forward / lockbox runs and
-- per-case calibrated probability estimates with feature-attribution receipts.

CREATE TABLE IF NOT EXISTS model_run (
    run_id           BIGSERIAL PRIMARY KEY,
    model_id         TEXT NOT NULL,
    track            SMALLINT NOT NULL CHECK (track IN (1, 2)),
    method           TEXT NOT NULL,
    spec_sha256      TEXT NOT NULL,
    ledger_date      DATE,
    price_end        DATE,
    train_start      DATE,
    train_end        DATE,
    lockbox_start    DATE NOT NULL,
    lockbox_end      DATE NOT NULL,
    lockbox_opened   BOOLEAN NOT NULL DEFAULT FALSE,
    survivors_only   BOOLEAN NOT NULL DEFAULT FALSE,
    no_live_edge     BOOLEAN NOT NULL DEFAULT FALSE,
    verdict          TEXT NOT NULL CHECK (verdict IN ('pass', 'not_shown', 'kill')),
    metrics_json     TEXT NOT NULL,
    reliability_json TEXT NOT NULL,
    weights_json     TEXT NOT NULL,
    ran_at           TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX IF NOT EXISTS model_run_model_ran_idx
    ON model_run (model_id, ran_at DESC, run_id DESC);

CREATE TABLE IF NOT EXISTS model_score (
    run_id        BIGINT NOT NULL REFERENCES model_run(run_id) ON DELETE CASCADE,
    case_ref      TEXT NOT NULL,
    issuer_cik    BIGINT NOT NULL,
    known_on      DATE NOT NULL,
    split         TEXT NOT NULL,
    prob          DOUBLE PRECISION NOT NULL,
    ci_low        DOUBLE PRECISION NOT NULL,
    ci_high       DOUBLE PRECISION NOT NULL,
    base_rate     DOUBLE PRECISION NOT NULL,
    similar_n     INTEGER NOT NULL,
    receipts_json TEXT NOT NULL,
    PRIMARY KEY (run_id, case_ref)
);

CREATE INDEX IF NOT EXISTS model_score_issuer_known_idx
    ON model_score (issuer_cik, known_on DESC);
