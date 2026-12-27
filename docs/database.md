# Database

## Engine

PostgreSQL with extensions:
- **pgvector** — 1152-dim SigLIP2 image embeddings + 512-dim InsightFace face embeddings; HNSW index for approximate nearest-neighbour search
- **PostGIS** — `GEOGRAPHY(POINT, 4326)` for GPS coordinates; spatial index for geo radius queries

Connection pooling via `deadpool-postgres`. Three pools: `MainDbPool` (HTTP handlers), `WorkerDbPool` (background workers, capped at 10), and `GeotaggingDbPool` (offline PostGIS geocoding DB).

## Tables

| Table | Purpose |
|-------|---------|
| `users` | Authentication; `role` is `admin` or `user`; `is_active` for soft-disable |
| `images` | One row per unique hash per user; primary key is `(user_id, hash)` |
| `videos` | Same structure as `images`; embedding is a centroid of per-keyframe vectors |
| `video_keyframes` | Per-keyframe 1152-dim SigLIP2 embeddings + `timestamp_secs` for timestamp-accurate video search |
| `media_sources` | History of which device uploaded a given hash; enables cross-device dedup without duplicating media rows |
| `starred_images` / `starred_videos` | Per-user stars; separate table to avoid write contention on media rows |
| `faces` | Bounding boxes + 512-dim embeddings from InsightFace; FK to `images` |
| `persons` | Face clusters; optional `name`; `representative_embedding` is the cluster centroid |
| `labels` | User-defined tags; `image_labels` / `video_labels` are the M2M join tables |
| `image_duplicate_pairs` | Pre-computed near-duplicate pairs (hash_a < hash_b invariant); populated by `duplicate_worker` |
| `ai_settings` | Per-user toggles for AI features (descriptions, embeddings, face detection) |
| `refresh_tokens` | Revocable SHA-256-hashed refresh tokens for cookie/mobile session renewal |
| `metric_samples` | Persistent time-series store backing the in-app `/system` 1D/30D/90D charts |
| `schema_migrations` | Applied migration tracking table populated automatically at startup |

## Key Columns on `images` / `videos`

| Column | Purpose |
|--------|---------|
| `hash` | BLAKE3 content hash — the natural key for deduplication and P2P addressing |
| `deleted_at` | Soft delete timestamp; `NULL` = active. All queries filter `WHERE deleted_at IS NULL` |
| `embedding` | 1152-dim vector; `NULL` until AI worker processes the image. On `videos`, the normalized centroid of its keyframe embeddings |
| `embedding_generated_at` | Set when embedding generation finished (including permanent failures); `NULL` = pending. Present on both `images` and `videos` |
| `orientation` | EXIF or AI-detected (BEiT) rotation angle on `images` |
| `verification_status` | `0` = pending, `1` = OK, `-1` = failed (hash mismatch on disk) |

## Index Strategy

Partial indexes on `deleted_at IS NULL` are used throughout to keep active-record queries fast without scanning soft-deleted rows:

```sql
CREATE INDEX idx_images_deleted_at ON images(deleted_at) WHERE deleted_at IS NULL;
CREATE INDEX idx_images_user_created ON images(user_id, created_at DESC) WHERE deleted_at IS NULL;
```

Worker-specific partial indexes avoid full-table scans in background loops:
```sql
-- AI worker: unprocessed images
CREATE INDEX idx_images_embedding_status ON images(embedding_generated_at)
    WHERE embedding_generated_at IS NULL AND deleted_at IS NULL;

-- Video embedding backfill: unprocessed videos
CREATE INDEX idx_videos_embedding_status ON videos(embedding_generated_at)
    WHERE embedding_generated_at IS NULL AND deleted_at IS NULL;
```

The embedding columns use HNSW indexes (`vector_cosine_ops`) on `images.embedding`, `videos.embedding`, and `video_keyframes.embedding` for approximate nearest-neighbour search.

## Migrations

All migrations are idempotent (`ADD COLUMN IF NOT EXISTS`, `CREATE INDEX IF NOT EXISTS`). They run automatically on every server startup via `db::run_migrations`.

| File | What it adds |
|------|-------------|
| `001_fix_partial_indexes_deleted_at.sql` | Rebuilds partial indexes on `deleted_at` after adding the column post-launch |
| `002_add_duplicate_pairs.sql` | `image_duplicate_pairs` table for near-duplicate detection |
| `003_add_orientation_column.sql` | `orientation` on `images` for EXIF rotation |
| `004_multi_tenancy.sql` | `user_id` FKs across all tables; admin/user roles |
| `005_add_segmented_sharding.sql` | `p2p_segment_count` + `p2p_segment_enc_sizes` for large-file P2P support |
| `006_backfill_orientation.sql` | Backfills `orientation` for pre-existing images from their EXIF JSON |
| `007_add_orientation_detection.sql` | `orientation_detected_at` on `images`; tracks AI-fallback rotation detection for EXIF-less images |
| `008_metric_series.sql` | `metric_samples` time-series store backing the in-app 1D/30D/90D charts |
| `009_replication_attempt.sql` | `p2p_last_attempt_at` on `images`/`videos`; drives replication backoff so transient failures can't retry-storm or head-of-line-block the queue |
| `010_ai_poison.sql` | `description_failed_attempts` + `description_started_at` on `images`/`videos`; parks crash-poison images as `[skipped]` after a retry cap and gates the un-park sweep on when a description actually started |
| `011_scale_indexes_and_bigint.sql` | Promotes `file_size_bytes` to `BIGINT`, adds `idx_faces_user_person`, `idx_videos_description_fts`, and the `refresh_tokens` table |
| `012_drop_p2p_backup.sql` | Drops legacy P2P/backup tables and columns (backup extracted to standalone `np2p-backup`) |
| `013_perf_indexes.sql` | Replaces `idx_metric_samples_name_ts` with `idx_metric_samples_ts`, adds partial indexes for missing thumbnails and orientation detection, drops redundant `idx_dup_pairs_user_sim` |

All thirteen are embedded in the server (`src/db.rs`) and run once on startup, tracked in `schema_migrations`.

To apply manually:
```bash
psql "$DATABASE_URL" -f db/migrations/012_drop_p2p_backup.sql
```

## Fresh Setup

`db/init.sql` creates the full schema from scratch including all idempotent `ALTER TABLE` statements from past migrations, so a new container doesn't need to run migration files separately.
