-- What `oe outcomes-build` last built from. `outcome` is derived; when none of
-- its inputs changed (prices, price series, events, insider trades, House
-- trades) and the measuring SQL is the same, the next build is skipped.
-- One row: id is always 1. Derived: safe to delete (the next run rebuilds).
CREATE TABLE IF NOT EXISTS outcome_build (
    id          INTEGER PRIMARY KEY CHECK (id = 1),
    fingerprint TEXT NOT NULL,
    built_at    TIMESTAMPTZ NOT NULL DEFAULT now()
);
