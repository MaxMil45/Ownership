-- The investor registry (Phase 2, plan docs/plans/phase-2-investor-registry.md):
-- one investor id over the name index's candidates, built only from evidence,
-- with every link explained. All derived: `oe registry-build` empties and
-- fills these tables; the corrections are a file in the repository
-- (registry/corrections.tsv), not a table.
--
-- Tiers of a link: A = stated by the SEC (the same SEC number, an SEC name
-- change); B = stated in a filing (a filing names both in a way that means
-- the same filer); R = a correction reviewed by the maintainer; S = standing
-- alone (no number joins it to anything else). Suggested
-- (tier C) links are never applied: they wait in `review_item`.

CREATE TABLE registry_build (
    build_id        BIGSERIAL PRIMARY KEY,
    version         TEXT NOT NULL,
    built_at        TIMESTAMPTZ NOT NULL DEFAULT now(),
    investors       INTEGER NOT NULL,
    identities      INTEGER NOT NULL,
    links           INTEGER NOT NULL,
    aliases         INTEGER NOT NULL,
    review_items    INTEGER NOT NULL,
    corrections     INTEGER NOT NULL,
    summary         TEXT NOT NULL             -- links per rule and tier, kinds
);

-- The id is 'inv:' and the anchor identity: the oldest identity the SEC
-- itself ties together (a CIK, a Bioguide id), so a rebuild never changes it.
CREATE TABLE investor (
    investor_id     TEXT PRIMARY KEY,
    anchor          TEXT NOT NULL,
    kind            TEXT NOT NULL,            -- person | organisation
    kind_by         TEXT NOT NULL,            -- the rule that decided it
    display_name    TEXT NOT NULL,
    first_on        DATE,
    last_on         DATE,
    filings         BIGINT NOT NULL,
    built_by        TEXT NOT NULL
);

-- When two investors become one (a reviewed correction), the one that is
-- not kept still resolves.
CREATE TABLE investor_redirect (
    old_id          TEXT PRIMARY KEY,
    investor_id     TEXT NOT NULL,
    reason          TEXT NOT NULL,
    evidence        TEXT NOT NULL
);

-- One identity the name index knows (cik:..., bioguide:..., holder:...)
-- and the investor it belongs to.
CREATE TABLE identity (
    identity_key    TEXT PRIMARY KEY,
    investor_id     TEXT NOT NULL,
    kinds           TEXT NOT NULL             -- insider, holder, fund, contest, official
);

CREATE INDEX identity_investor ON identity (investor_id);

CREATE TABLE investor_link (
    investor_id     TEXT NOT NULL,
    identity_key    TEXT NOT NULL,
    rule_id         TEXT NOT NULL,            -- registry.same_cik@1, ...
    tier            CHAR(1) NOT NULL CHECK (tier IN ('A', 'B', 'R', 'S')),
    evidence_url    TEXT,
    evidence_accession TEXT,
    known_on        DATE,
    note            TEXT NOT NULL,
    PRIMARY KEY (identity_key, rule_id)
);

CREATE INDEX investor_link_investor ON investor_link (investor_id);

CREATE TABLE investor_alias (
    investor_id     TEXT NOT NULL,
    name            TEXT NOT NULL,
    source          TEXT NOT NULL,            -- filed | sec_former_name
    from_on         DATE,
    to_on           DATE,
    PRIMARY KEY (investor_id, name, source)
);

-- Suggestions no rule may apply by itself: for the maintainer to review.
CREATE TABLE review_item (
    item_id         BIGSERIAL PRIMARY KEY,
    rule_id         TEXT NOT NULL,
    identity_key    TEXT NOT NULL,
    candidates      TEXT NOT NULL,            -- the investors it might belong to, space-separated
    note            TEXT NOT NULL,
    status          TEXT NOT NULL DEFAULT 'open'
);
