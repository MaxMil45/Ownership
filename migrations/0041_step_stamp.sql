-- Skip-if-unchanged for the rebuild steps of scripts/update.ps1 (`oe <step>
-- --if-changed`). One row per step: what its inputs looked like after its
-- last successful run. Derived and rebuildable: deleting a row only makes the
-- step run again.
CREATE TABLE step_stamp (
    step        TEXT PRIMARY KEY,
    fingerprint TEXT NOT NULL,
    seconds     DOUBLE PRECISION NOT NULL,
    finished_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
