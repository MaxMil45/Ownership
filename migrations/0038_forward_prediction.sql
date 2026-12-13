-- model_method@4 (models/method.v4.md §3.2): forward predictions logged once,
-- hash-chained per model, never updated, deleted or truncated.
CREATE TABLE IF NOT EXISTS forward_prediction (
    model_id         TEXT        NOT NULL,
    seq              BIGINT      NOT NULL,
    case_ref         TEXT        NOT NULL,
    known_on         DATE        NOT NULL,
    issuer_cik       BIGINT      NOT NULL,
    month            TEXT        NOT NULL,
    base_features    TEXT        NOT NULL,
    full_features    TEXT        NOT NULL,
    p_base           DOUBLE PRECISION NOT NULL,
    p_full           DOUBLE PRECISION NOT NULL,
    artifact_sha256  TEXT        NOT NULL,
    logged_at        TEXT        NOT NULL,
    prev_hash        TEXT        NOT NULL,
    row_hash         TEXT        NOT NULL,
    PRIMARY KEY (model_id, case_ref),
    UNIQUE (model_id, seq)
);

CREATE TRIGGER forward_prediction_append_only
    BEFORE UPDATE OR DELETE ON forward_prediction
    FOR EACH ROW EXECUTE FUNCTION reject_mutation();

CREATE TRIGGER forward_prediction_no_truncate
    BEFORE TRUNCATE ON forward_prediction
    FOR EACH STATEMENT EXECUTE FUNCTION reject_mutation();
