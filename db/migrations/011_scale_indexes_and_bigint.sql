-- Migration 011: Scale indexes, BIGINT file size, and refresh tokens.
-- Legacy P2P column/table statements are guarded with IF EXISTS for fresh databases.

ALTER TABLE images
    ALTER COLUMN file_size_bytes TYPE BIGINT;

DO $$
BEGIN
    IF EXISTS (SELECT 1 FROM information_schema.columns WHERE table_name = 'images' AND column_name = 'p2p_encrypted_size') THEN
        ALTER TABLE images ALTER COLUMN p2p_encrypted_size TYPE BIGINT;
    END IF;
    IF EXISTS (SELECT 1 FROM information_schema.columns WHERE table_name = 'videos' AND column_name = 'p2p_encrypted_size') THEN
        ALTER TABLE videos ALTER COLUMN p2p_encrypted_size TYPE BIGINT;
    END IF;
    IF EXISTS (SELECT 1 FROM information_schema.tables WHERE table_name = 'p2p_shards') THEN
        ALTER TABLE p2p_shards ADD COLUMN IF NOT EXISTS last_audit_attempt_at TIMESTAMPTZ;
        CREATE INDEX IF NOT EXISTS idx_p2p_shards_audit_order
            ON p2p_shards ((COALESCE(last_audit_attempt_at, last_checked_at)) ASC NULLS FIRST, id ASC);
    END IF;
END $$;

CREATE INDEX IF NOT EXISTS idx_faces_user_person
    ON faces(user_id, person_id);

CREATE INDEX IF NOT EXISTS idx_videos_description_fts
    ON videos USING GIN (to_tsvector('english', COALESCE(description, '') || ' ' || COALESCE(name, '')));

-- Revocable refresh tokens so mobile/web clients do not persist plaintext passwords.
CREATE TABLE IF NOT EXISTS refresh_tokens (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    token_hash VARCHAR(64) NOT NULL UNIQUE,
    device_id VARCHAR(255),
    expires_at TIMESTAMPTZ NOT NULL,
    revoked_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    last_used_at TIMESTAMPTZ
);

CREATE INDEX IF NOT EXISTS idx_refresh_tokens_user_id ON refresh_tokens(user_id);
CREATE INDEX IF NOT EXISTS idx_refresh_tokens_expires_at ON refresh_tokens(expires_at);
