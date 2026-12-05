-- Allow 'ok_adjusted' in issuer_price_series.status for split-recovered series
-- (finding #1 / method@3).

ALTER TABLE issuer_price_series
    DROP CONSTRAINT IF EXISTS issuer_price_series_status_check;

ALTER TABLE issuer_price_series
    ADD CONSTRAINT issuer_price_series_status_check
    CHECK (status IN ('ok', 'ok_adjusted', 'mismatch', 'unchecked'));
