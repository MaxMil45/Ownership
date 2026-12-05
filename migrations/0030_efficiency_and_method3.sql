-- Efficiency indexes, method@3 measurement fixes, price adjustments,
-- persisted 13F implied prices, delistings, and point-in-time companyfacts
-- share counts.

-- 1. Efficiency (#16)
CREATE TABLE IF NOT EXISTS f13_other_manager_set (
    data_set    TEXT PRIMARY KEY,
    rows        BIGINT NOT NULL,
    loaded_at   TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX IF NOT EXISTS event_feed_rule_pattern
    ON event_feed (rule_id text_pattern_ops, known_on DESC);

CREATE INDEX IF NOT EXISTS f13_position_period_idx
    ON f13_position (period);

-- 2. Optional unadjusted close column on price_daily (#1.4)
ALTER TABLE price_daily
    ADD COLUMN IF NOT EXISTS raw_close DOUBLE PRECISION;

-- 3. Persisted 13F median implied prices (value_usd / shares across >= 5 managers)
--    for split/dividend adjustment (#1)
CREATE TABLE IF NOT EXISTS f13_implied_price (
    issuer_cik      BIGINT NOT NULL,
    period          DATE NOT NULL,
    median_price    DOUBLE PRECISION NOT NULL,
    managers        INTEGER NOT NULL,
    PRIMARY KEY (issuer_cik, period)
);

-- 4. Derived price_adjustment table: ratio of unadjusted reported price
--    to back-adjusted close across piecewise-constant split segments (#1)
CREATE TABLE IF NOT EXISTS price_adjustment (
    issuer_cik      BIGINT NOT NULL,
    symbol          TEXT NOT NULL,
    from_day        DATE NOT NULL,
    to_day          DATE NOT NULL,
    factor          DOUBLE PRECISION NOT NULL,
    source          TEXT NOT NULL,
    PRIMARY KEY (issuer_cik, symbol, from_day)
);

CREATE INDEX IF NOT EXISTS price_adjustment_issuer_day
    ON price_adjustment (issuer_cik, from_day DESC);

-- 5. Delisting and bankruptcy filings from EDGAR (Form 25 / 25-NSE / 15 and
--    8-K Items 3.01 & 1.03) (#2)
CREATE TABLE IF NOT EXISTS delisting (
    issuer_cik      BIGINT NOT NULL,
    known_on        DATE NOT NULL,
    form            TEXT NOT NULL,
    accession       TEXT NOT NULL,
    item            TEXT NOT NULL DEFAULT '',
    PRIMARY KEY (accession, form, item)
);

CREATE INDEX IF NOT EXISTS delisting_issuer_known
    ON delisting (issuer_cik, known_on);

-- 6. Point-in-time filing date (`known_on`) on shares_outstanding_fact (#6)
ALTER TABLE shares_outstanding_fact
    ADD COLUMN IF NOT EXISTS known_on DATE;

CREATE INDEX IF NOT EXISTS shares_fact_cik_known
    ON shares_outstanding_fact (cik, known_on DESC)
    WHERE known_on IS NOT NULL;

CREATE TABLE IF NOT EXISTS companyfacts_load (
    cik         BIGINT PRIMARY KEY,
    facts       BIGINT NOT NULL,
    loaded_at   TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- 7. Split no_series + delisting diagnostics on study_figure and survivors_only
--    marker on study_run (#2)
ALTER TABLE study_figure
    ADD COLUMN IF NOT EXISTS not_in_file        BIGINT NOT NULL DEFAULT 0,
    ADD COLUMN IF NOT EXISTS series_mismatch    BIGINT NOT NULL DEFAULT 0,
    ADD COLUMN IF NOT EXISTS series_unchecked   BIGINT NOT NULL DEFAULT 0,
    ADD COLUMN IF NOT EXISTS no_ticker          BIGINT NOT NULL DEFAULT 0,
    ADD COLUMN IF NOT EXISTS delisted           BIGINT NOT NULL DEFAULT 0;

ALTER TABLE study_run
    ADD COLUMN IF NOT EXISTS survivors_only     BOOLEAN NOT NULL DEFAULT true;
