-- Decisions read from registry/corrections.tsv on each `oe registry-build`
-- (Phase 2 P6, ADR 0013 addendum 5). Derived: emptied and refilled in the
-- same transaction as the registry so the review page can show past decisions
-- while `oe serve` stays read-only.
CREATE TABLE registry_correction (
    seq         INTEGER PRIMARY KEY,
    action      TEXT NOT NULL CHECK (action IN ('link', 'split')),
    identity_a  TEXT NOT NULL,
    identity_b  TEXT NOT NULL,
    proof       TEXT NOT NULL,
    reviewer    TEXT NOT NULL,
    decided_on  DATE NOT NULL,
    note        TEXT NOT NULL,
    applied     BOOLEAN NOT NULL,
    outcome     TEXT NOT NULL
);
