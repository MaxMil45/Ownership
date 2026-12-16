-- The split-adjustment lookup (`adj_lateral` in oe-store/src/study.rs) asks for
-- the latest day on or before a date that has an unadjusted close. Without
-- this index PostgreSQL walked backwards through every price row of the
-- symbol (about 1,570 on average) and, with no raw closes loaded, found none:
-- 0.17 ms per row, most of `oe lab signals` (the placebo pool) and of the
-- study baselines. The partial index holds only rows that can answer.
CREATE INDEX price_daily_raw_close
    ON price_daily (symbol, day DESC)
    WHERE raw_close IS NOT NULL AND close > 0;
