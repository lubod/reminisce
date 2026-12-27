-- Legacy migration 005: segmented sharding columns were removed when P2P backup moved to np2p-backup.
-- Guarded with IF EXISTS so fresh databases apply cleanly.
DO $$
BEGIN
    IF EXISTS (SELECT 1 FROM information_schema.columns WHERE table_name = 'images' AND column_name = 'p2p_synced_at') THEN
        ALTER TABLE images
            ADD COLUMN IF NOT EXISTS p2p_segment_count INTEGER NOT NULL DEFAULT 1,
            ADD COLUMN IF NOT EXISTS p2p_segment_enc_sizes BIGINT[] DEFAULT NULL;
        ALTER TABLE videos
            ADD COLUMN IF NOT EXISTS p2p_segment_count INTEGER NOT NULL DEFAULT 1,
            ADD COLUMN IF NOT EXISTS p2p_segment_enc_sizes BIGINT[] DEFAULT NULL;
    END IF;
END $$;
