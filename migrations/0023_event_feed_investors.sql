-- Canonical investor ids named in each event (Phase 2 P9), so GET /v1/events
-- can filter by investor id without scanning JSON bodies.
ALTER TABLE event_feed ADD COLUMN IF NOT EXISTS investor_ids TEXT[] NOT NULL DEFAULT '{}';
CREATE INDEX IF NOT EXISTS event_feed_investors ON event_feed USING gin (investor_ids);
