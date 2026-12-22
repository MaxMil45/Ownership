-- Funds pages (show-more topic 7): what 13F managers opened, added to, trimmed
-- and closed between two quarter ends.
--
-- Everything here is derived from f13_position and rebuilt with it
-- (`rebuild_positions`, `rebuild_positions_for`); `oe f13-moves` fills it from
-- positions already loaded. Shares only: no options, no bonds, and share
-- counts marked as wrong are never counted.

-- One manager's stock holdings in one quarter, for the list of managers and
-- the choice of quarters to compare.
CREATE TABLE f13_manager_quarter (
    filer_cik       BIGINT NOT NULL,
    period          DATE NOT NULL,
    positions       INTEGER NOT NULL,          -- stock lines (securities)
    value_usd       DOUBLE PRECISION NOT NULL, -- their value
    lines           INTEGER NOT NULL,          -- every line: options and bonds too
    PRIMARY KEY (filer_cik, period)
);
CREATE INDEX f13_manager_quarter_period ON f13_manager_quarter (period, value_usd DESC);

-- A share split (or reverse split) read from the holdings of one quarter
-- against the one before: the median manager's share count moved by a simple
-- split ratio and the value per share moved the other way. `security_group`
-- is the security without the spelling of its class (`c320193|`, `c320193|A`).
CREATE TABLE f13_split (
    period          DATE NOT NULL,
    security_group  TEXT NOT NULL,
    factor          DOUBLE PRECISION NOT NULL, -- new shares per old share
    holders         INTEGER NOT NULL,          -- managers it was read from
    PRIMARY KEY (period, security_group)
);

-- The quarters compared against their previous quarter: only when both are
-- complete (at least half as many managers as the best-covered quarter).
CREATE TABLE f13_move_period (
    period              DATE PRIMARY KEY,
    prev_period         DATE NOT NULL,
    managers_both       INTEGER NOT NULL,      -- counted: reported both quarters
    managers_only_now   INTEGER NOT NULL,      -- left out
    managers_only_prev  INTEGER NOT NULL,      -- left out
    companies           INTEGER NOT NULL,
    unlinked_positions  BIGINT NOT NULL,       -- stock lines of no known company, this quarter
    unlinked_value_usd  DOUBLE PRECISION NOT NULL,
    linked_value_usd    DOUBLE PRECISION NOT NULL,
    suspect_left_out    BIGINT NOT NULL,       -- manager-company pairs with a wrong share count
    splits              INTEGER NOT NULL,
    matched_by_name     BIGINT NOT NULL,       -- manager positions linked by name (see the module)
    built_at            TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- Per company: how many of the counted managers did what.
CREATE TABLE f13_company_move (
    period          DATE NOT NULL REFERENCES f13_move_period (period) ON DELETE CASCADE,
    issuer_cik      BIGINT NOT NULL,
    issuer_name     TEXT NOT NULL,             -- as most managers wrote it
    holders_prev    INTEGER NOT NULL,
    holders_now     INTEGER NOT NULL,
    new_n           INTEGER NOT NULL,
    added_n         INTEGER NOT NULL,
    trimmed_n       INTEGER NOT NULL,
    closed_n        INTEGER NOT NULL,
    new_value       DOUBLE PRECISION NOT NULL, -- value of the new positions
    added_value     DOUBLE PRECISION NOT NULL, -- shares added, at this quarter's price
    trimmed_value   DOUBLE PRECISION NOT NULL, -- shares trimmed, at this quarter's price
    closed_value    DOUBLE PRECISION NOT NULL, -- value closed, at last quarter's price
    value_now       DOUBLE PRECISION NOT NULL,
    top_new_filer     BIGINT,                  -- the largest of each kind
    top_added_filer   BIGINT,
    top_trimmed_filer BIGINT,
    top_closed_filer  BIGINT,
    split_adjusted  BOOLEAN NOT NULL,
    PRIMARY KEY (period, issuer_cik)
);

-- The largest single new positions and additions of a quarter, one manager
-- and one company each. Only companies at least five managers reported that
-- quarter: fewer, and a value filed in the wrong unit cannot be noticed.
CREATE TABLE f13_top_move (
    period          DATE NOT NULL REFERENCES f13_move_period (period) ON DELETE CASCADE,
    kind            TEXT NOT NULL CHECK (kind IN ('new', 'added')),
    filer_cik       BIGINT NOT NULL,
    issuer_cik      BIGINT NOT NULL,
    issuer_name     TEXT NOT NULL,
    value_prev      DOUBLE PRECISION NOT NULL,
    value_now       DOUBLE PRECISION NOT NULL,
    amount_usd      DOUBLE PRECISION NOT NULL, -- the new value, or the value added
    split_adjusted  BOOLEAN NOT NULL,
    PRIMARY KEY (period, kind, filer_cik, issuer_cik)
);
CREATE INDEX f13_top_move_amount ON f13_top_move (period, kind, amount_usd DESC);
