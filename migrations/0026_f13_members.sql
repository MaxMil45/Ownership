-- Whose accounts a 13F's holding lines came from (ADR 0012 addendum 6,
-- roadmap Phase 3 "fund families").
--
-- A combination report such as BlackRock's names the managers it includes
-- (summary page, f13_other_manager kind 'included', numbered from 1) and
-- every line of its information table says which of them it is for
-- (OTHERMANAGER: "21", or "2,3" when several share the account; empty =
-- the filer itself). One line belongs to exactly one list, so adding the
-- lists up never counts a line twice.
--
-- Derived from the kept zips by `oe f13-members`: the lines are numbered as
-- in f13_holding (reading order per accession), the part of a line given to
-- a manager list is stored here, what is left of the line is the filer's
-- own. Only lines that name a manager are stored.
CREATE TABLE f13_holding_member (
    accession   TEXT NOT NULL,
    line        INTEGER NOT NULL,
    managers    TEXT NOT NULL,
    shares      DOUBLE PRECISION NOT NULL,
    value_usd   DOUBLE PRECISION NOT NULL,
    PRIMARY KEY (accession, line, managers)
);

-- Which data sets were read, so a repeat skips them.
CREATE TABLE f13_member_set (
    data_set    TEXT PRIMARY KEY REFERENCES f13_data_set(name),
    rows        BIGINT NOT NULL,
    loaded_at   TIMESTAMPTZ NOT NULL DEFAULT now()
);
