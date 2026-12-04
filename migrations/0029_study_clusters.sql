-- method@2 (studies/method.v2.md): each study names a cluster (company,
-- member of Congress, 13F manager); figures report how many clusters and the
-- largest one's share. Derived like 0028.
ALTER TABLE study_run ADD COLUMN cluster TEXT;
ALTER TABLE study_figure ADD COLUMN clusters BIGINT;
ALTER TABLE study_figure ADD COLUMN top_cluster_share DOUBLE PRECISION;
ALTER TABLE study_case ADD COLUMN cluster TEXT;
