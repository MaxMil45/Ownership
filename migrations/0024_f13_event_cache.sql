-- Derived per-quarter cache of Form 13F fund-position events
-- (`fund.new_position@1`, `fund.exit@1`, `fund.big_change@1`).
--
-- Neither table is part of the append-only ledger: each quarter's cached
-- events are keyed by a deterministic fingerprint of the two consecutive
-- quarters' inputs (`f13_period`, `f13_filing`, `f13_data_set`,
-- `f13_other_manager`, `issuer_shares`, plus the rule version and thresholds).
-- Unchanged historical quarters are read straight from this cache during
-- `oe events-build`, while `investor_id` and `ticker` are always enriched
-- freshly from the current registry and latest ticker map before rendering.

CREATE TABLE f13_event_period (
    period          DATE PRIMARY KEY,
    prev_period     DATE NOT NULL,
    cache_version   TEXT NOT NULL,
    fingerprint     TEXT NOT NULL,
    built_at        TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE f13_event_cache (
    period                    DATE NOT NULL REFERENCES f13_event_period (period) ON DELETE CASCADE,
    rule_id                   TEXT NOT NULL,
    action                    TEXT NOT NULL,
    filer_cik                 BIGINT NOT NULL,
    filer_name                TEXT NOT NULL,
    issuer_cik                BIGINT NOT NULL,
    issuer_name               TEXT NOT NULL,
    prev_period               DATE NOT NULL,
    known_on                  DATE NOT NULL,
    loaded_on                 DATE,
    accession                 TEXT NOT NULL,
    extra_receipt_accessions  TEXT[] NOT NULL DEFAULT '{}',
    extra_receipt_labels      TEXT[] NOT NULL DEFAULT '{}',
    shares_before             DOUBLE PRECISION NOT NULL,
    shares_after              DOUBLE PRECISION NOT NULL,
    value_before              DOUBLE PRECISION NOT NULL,
    value_after               DOUBLE PRECISION NOT NULL,
    amount_usd                DOUBLE PRECISION NOT NULL,
    portfolio_pct             DOUBLE PRECISION,
    pct_of_company            DOUBLE PRECISION,
    share_change_pct          DOUBLE PRECISION,
    split_adjusted            BOOLEAN NOT NULL,
    PRIMARY KEY (period, rule_id, filer_cik, issuer_cik)
);
