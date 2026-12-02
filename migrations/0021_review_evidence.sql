-- The filing that shows the name a review item is about, so the maintainer
-- can start a correction line from it (Phase 2 P6). Derived, like the rest of
-- the review queue: `oe registry-build` empties and fills it.
ALTER TABLE review_item ADD COLUMN evidence_accession TEXT;
