-- method@4 (studies/method.v4.md): the survivorship sensitivity stores its figures next to the
-- base figures of a run. NULL = the base figure; else the scenario (-100%, -30%, 0%).
ALTER TABLE study_figure ADD COLUMN IF NOT EXISTS scenario TEXT;
-- A scenario figure repeats the base figure's kind, group and horizon, so the scenario joins the key.
-- (A primary key cannot hold NULL, so the key becomes a unique index on the scenario or '').
ALTER TABLE study_figure DROP CONSTRAINT IF EXISTS study_figure_pkey;
CREATE UNIQUE INDEX IF NOT EXISTS study_figure_key
    ON study_figure (run_id, kind, grp, horizon, (COALESCE(scenario, '')));
