-- The insider-trades screener checks each large trade against the median price of
-- the same company's other open-market buys and sales over the year before
-- (`oe_store::market_trades`). A covering partial index lets that lookup read the
-- index alone: the heap reads of about 300 rows per large trade took 1.4 s of a
-- one-year screen. Holds only open-market-code rows (code P or S, non-derivative).
-- Derived from the ledger; safe to drop (the query then reads the table).
CREATE INDEX IF NOT EXISTS insider_transaction_open_market
    ON insider_transaction (issuer_cik, transaction_date)
    INCLUDE (code, acquired_disposed, price_per_share, shares, known_at, accession, id)
    WHERE NOT is_derivative AND code IN ('P', 'S');
