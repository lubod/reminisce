-- Legacy migration 009: p2p_last_attempt_at was removed when P2P backup moved to np2p-backup.
-- Guarded with IF EXISTS so fresh databases apply cleanly.
DO $$
BEGIN
    IF EXISTS (SELECT 1 FROM information_schema.columns WHERE table_name = 'images' AND column_name = 'p2p_synced_at') THEN
        ALTER TABLE images ADD COLUMN IF NOT EXISTS p2p_last_attempt_at TIMESTAMPTZ;
        ALTER TABLE videos ADD COLUMN IF NOT EXISTS p2p_last_attempt_at TIMESTAMPTZ;
    END IF;
END $$;
