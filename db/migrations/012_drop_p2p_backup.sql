-- Migration 012: Remove legacy P2P/backup tables and columns (extracted to standalone np2p-backup).

DROP TABLE IF EXISTS db_backup_shards;
DROP TABLE IF EXISTS db_backups;
DROP TABLE IF EXISTS p2p_shards;
DROP TABLE IF EXISTS p2p_nodes;

ALTER TABLE images
    DROP COLUMN IF EXISTS p2p_synced_at,
    DROP COLUMN IF EXISTS p2p_shard_hash,
    DROP COLUMN IF EXISTS p2p_encryption_key,
    DROP COLUMN IF EXISTS p2p_encrypted_size,
    DROP COLUMN IF EXISTS p2p_segment_count,
    DROP COLUMN IF EXISTS p2p_segment_enc_sizes,
    DROP COLUMN IF EXISTS p2p_data_shards,
    DROP COLUMN IF EXISTS p2p_parity_shards,
    DROP COLUMN IF EXISTS p2p_last_attempt_at;

ALTER TABLE videos
    DROP COLUMN IF EXISTS p2p_synced_at,
    DROP COLUMN IF EXISTS p2p_shard_hash,
    DROP COLUMN IF EXISTS p2p_encryption_key,
    DROP COLUMN IF EXISTS p2p_encrypted_size,
    DROP COLUMN IF EXISTS p2p_segment_count,
    DROP COLUMN IF EXISTS p2p_segment_enc_sizes,
    DROP COLUMN IF EXISTS p2p_data_shards,
    DROP COLUMN IF EXISTS p2p_parity_shards,
    DROP COLUMN IF EXISTS p2p_last_attempt_at;

ALTER TABLE ai_settings
    DROP COLUMN IF EXISTS enable_media_backup;
