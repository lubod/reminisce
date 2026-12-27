-- Migration 013: Production query performance indexes & redundant index cleanup.
-- Drops unused/redundant indexes and adds targeted partial/B-tree indexes
-- verified against production query plans.

-- metric_samples: replace unused 838 MB (name, ts) index with 66 MB (ts) index
-- used by both get_admin_series and daily retention DELETE.
CREATE INDEX IF NOT EXISTS idx_metric_samples_ts
    ON metric_samples (ts);
DROP INDEX IF EXISTS idx_metric_samples_name_ts;

-- images: fast lookup for verification_worker missing-thumbnail poll
CREATE INDEX IF NOT EXISTS idx_images_missing_thumbnail
    ON images (user_id)
    WHERE deleted_at IS NULL AND has_thumbnail = false;

-- images: fast lookup for ai_worker orientation detection poll
CREATE INDEX IF NOT EXISTS idx_images_orientation_pending
    ON images (created_at)
    WHERE verification_status = 1 AND deleted_at IS NULL AND exif IS NULL AND orientation_detected_at IS NULL;

-- image_duplicate_pairs: strict prefix of idx_dup_pairs_user_sim_covering (saves ~31 MB)
DROP INDEX IF EXISTS idx_dup_pairs_user_sim;
