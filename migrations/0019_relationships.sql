-- Relationships between investors (Phase 2 P5): facts a filing states about
-- two investors that are NOT the same investor. Kept apart from identity on
-- purpose (principle 5): two investors that report together stay two.
-- Derived: `oe registry-build` empties and fills it after the investors.
--
-- Pairs are stored once, from_investor < to_investor (every kind here is
-- symmetric). Tier B = stated in a filing. Never an address.
CREATE TABLE investor_relationship (
    from_investor       TEXT NOT NULL,
    to_investor         TEXT NOT NULL,
    kind                TEXT NOT NULL,        -- joint_filer | group_member | co_reporter
    rule_id             TEXT NOT NULL,        -- registry.joint_filer@1, ...
    tier                CHAR(1) NOT NULL CHECK (tier IN ('B')),
    evidence_accession  TEXT NOT NULL,        -- the latest filing that states it
    filings             INTEGER NOT NULL,
    first_on            DATE,
    last_on             DATE,
    PRIMARY KEY (from_investor, to_investor, kind, rule_id),
    CHECK (from_investor COLLATE "C" < to_investor COLLATE "C")
);

CREATE INDEX investor_relationship_to ON investor_relationship (to_investor);
