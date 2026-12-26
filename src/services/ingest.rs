use std::path::{Path};
use std::fs;
use std::io;
use std::io::BufReader;

/// Move a file, falling back to copy+delete if rename fails due to cross-device link (EXDEV).
/// This happens in Docker when /tmp and the storage volume are on different mount points.
fn rename_or_copy(from: &Path, to: &Path) -> io::Result<()> {
    match fs::rename(from, to) {
        Ok(()) => Ok(()),
        Err(e) if e.raw_os_error() == Some(18) => {
            // EXDEV: cross-device link — fall back to copy + delete
            fs::copy(from, to)?;
            fs::remove_file(from)?;
            Ok(())
        }
        Err(e) => Err(e),
    }
}
use chrono::{Utc};
use crate::config::Config;
use crate::db::{MainDbPool, GeotaggingDbPool};
use crate::metrics::{FILE_UPLOADS_TOTAL, BYTES_UPLOADED_TOTAL};
use crate::utils;
use serde::{Serialize, Deserialize};
use serde_json;
use uuid::Uuid;
use actix_web::web::Data;

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct IngestResult {
    pub hash: String,
    pub status: String,
    pub name: String,
    pub filename: String,
    pub path: String,
    pub thumbnail: bool,
    pub thumbnail_generated: bool,
}

/// Extract EXIF metadata from an image file.
/// Returns a JSON object mapping tag names to their display-value strings.
/// ASCII-type fields have their surrounding double-quotes stripped
/// (kamadak_exif wraps ASCII values in quotes in display_value()).
fn extract_exif_from_image(path: &Path) -> Option<serde_json::Value> {
    // Only attempt for JPEG/TIFF-based formats that kamadak_exif supports
    let ext = path.extension()?.to_str()?.to_lowercase();
    if !matches!(ext.as_str(), "jpg" | "jpeg" | "tiff" | "tif" | "heic" | "heif") {
        return None;
    }

    let file = fs::File::open(path).ok()?;
    let mut reader = BufReader::new(file);
    let exif = kamadak_exif::Reader::new()
        .read_from_container(&mut reader)
        .ok()?;

    let mut map = serde_json::Map::new();
    for field in exif.fields() {
        // Skip thumbnail IFD (In(1)) to avoid overwriting primary image fields
        if field.ifd_num == kamadak_exif::In(1) {
            continue;
        }
        let tag_name = field.tag.to_string();
        // Ascii fields: display_value() wraps content in double quotes — strip them
        // so we store "HONOR" not '"HONOR"' in the JSON
        let value_str = match &field.value {
            kamadak_exif::Value::Ascii(_) => {
                field.display_value().to_string().trim_matches('"').to_string()
            }
            _ => field.display_value().to_string(),
        };
        map.insert(tag_name, serde_json::Value::String(value_str));
    }

    if map.is_empty() { None } else { Some(serde_json::Value::Object(map)) }
}

/// Return the subset of `hashes` that already exist for `user_id` in `table` (images or videos).
/// Uses `ANY($2)` for a single round-trip regardless of batch size.
pub async fn filter_existing_hashes(
    hashes: &Vec<String>,
    user_id: &Uuid,
    table: &str,
    pool: &Data<MainDbPool>,
) -> std::collections::HashSet<String> {
    if hashes.is_empty() {
        return std::collections::HashSet::new();
    }
    let client = match pool.0.get().await {
        Ok(c) => c,
        Err(_) => return std::collections::HashSet::new(),
    };
    let query = format!(
        "SELECT hash FROM {} WHERE user_id = $1 AND hash = ANY($2) AND deleted_at IS NULL",
        table
    );
    match client.query(&query, &[user_id, hashes]).await {
        Ok(rows) => rows.iter().map(|row| row.get::<_, String>(0)).collect(),
        Err(_) => std::collections::HashSet::new(),
    }
}

#[allow(clippy::too_many_arguments)]
/// Extension allow-lists for ingested media (normalized lowercase).
pub const IMAGE_EXTS: &[&str] = &["jpg", "jpeg", "png", "gif", "webp", "heic", "heif", "tiff", "tif", "bmp"];
pub const VIDEO_EXTS: &[&str] = &["mp4", "mov", "avi", "mkv", "webm", "m4v", "mpg", "mpeg"];

/// Sniff the coarse media kind ("image" or "video") from leading magic bytes.
/// Returns `None` for anything unrecognized — including active content such as
/// HTML/SVG — so uploads are validated by content, not by client-supplied name.
pub fn sniff_media_kind(data: &[u8]) -> Option<&'static str> {
    if data.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return Some("image"); // JPEG
    }
    if data.starts_with(&[0x89, b'P', b'N', b'G']) {
        return Some("image"); // PNG
    }
    if data.starts_with(b"GIF8") {
        return Some("image"); // GIF
    }
    if data.len() >= 12 && &data[0..4] == b"RIFF" && &data[8..12] == b"WEBP" {
        return Some("image"); // WebP
    }
    if data.starts_with(b"II*\x00") || data.starts_with(b"MM\x00*") {
        return Some("image"); // TIFF
    }
    if data.starts_with(b"BM") && data.len() > 6 {
        return Some("image"); // BMP
    }
    if data.len() >= 12 && &data[4..8] == b"ftyp" {
        match &data[8..12] {
            b"heic" | b"heix" | b"hevc" | b"heim" | b"heis" | b"hevm" | b"hevs"
            | b"mif1" | b"avif" => return Some("image"), // HEIC/AVIF stills
            b"isom" | b"iso2" | b"mp41" | b"mp42" | b"avc1" | b"dash" | b"M4V "
            | b"msf1" | b"avis" => return Some("video"), // msf1 = HEIF sequence (may be video)
            b"qt  " => return Some("video"), // QuickTime MOV
            _ => {}
        }
    }
    if data.len() >= 12 && &data[0..4] == b"RIFF" && &data[8..12] == b"AVI " {
        return Some("video"); // AVI
    }
    if data.starts_with(&[0x1A, 0x45, 0xDF, 0xA3]) {
        return Some("video"); // MKV / WebM (EBML)
    }
    None
}

/// Validate an upload before it enters the store: extension must be in the
/// allow-list for the expected kind AND the leading bytes must sniff as that
/// kind. Prevents serving attacker-chosen active content from our origin and
/// blocks mislabeled payloads.
fn validate_media_file(
    temp_path: &Path,
    expected_kind: &str,
    ext: &str,
    hash: &str,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let allowed = if expected_kind == "image" { IMAGE_EXTS } else { VIDEO_EXTS };
    if !allowed.contains(&ext) {
        return Err(format!(
            "Rejected {}: .{} is not an allowed {} extension",
            hash, ext, expected_kind
        ).into());
    }
    let mut file = std::fs::File::open(temp_path)?;
    use std::io::Read;
    let mut head = [0u8; 16];
    let n = file.read(&mut head)?;
    match sniff_media_kind(&head[..n]) {
        Some(kind) if kind == expected_kind => Ok(()),
        Some(other) => Err(format!(
            "Rejected {}: content sniffs as {} but was uploaded as {}",
            hash, other, expected_kind
        ).into()),
        None => {
            log::warn!(
                "Rejected {} ({}): unrecognized content, first {} bytes: {}",
                hash,
                ext,
                n,
                head[..n].iter().map(|b| format!("{:02x}", b)).collect::<String>()
            );
            Err(format!(
                "Rejected {}: unrecognized or non-media content",
                hash
            ).into())
        }

    }
}

struct StagedMedia {
    target_path: std::path::PathBuf,
    filename: String,
    file_size: u64,
    exif_json: Option<serde_json::Value>,
    exif_orientation: Option<i16>,
}

/// Resolve the initial DB orientation at ingest time.
/// When an image carries EXIF metadata, a missing Orientation tag or reserved value 0
/// (Android ExifInterface.ORIENTATION_UNDEFINED) means normal/upright (1) per the EXIF spec.
/// Only EXIF-less images return None for optional AI orientation fallback.
pub(crate) fn resolve_ingest_orientation(has_exif: bool, raw_exif_orient: Option<u16>) -> Option<i16> {
    match raw_exif_orient {
        Some(o) if (1..=8).contains(&o) => Some(o as i16),
        _ if has_exif => Some(1),
        _ => None,
    }
}

/// Validate, place on disk, and optionally extract EXIF on a blocking thread.
async fn stage_media_file(
    temp_path: &Path,
    expected_kind: &'static str,
    ext: &str,
    hash: &str,
    base_dir: &str,
    move_file: bool,
    extract_exif: bool,
) -> Result<StagedMedia, Box<dyn std::error::Error + Send + Sync>> {
    if !crate::media_utils::is_valid_content_hash(hash) {
        return Err(format!("Invalid content hash: {}", hash).into());
    }

    let temp_path = temp_path.to_path_buf();
    let ext = ext.to_string();
    let hash = hash.to_string();
    let base_dir = base_dir.to_string();

    tokio::task::spawn_blocking(move || -> Result<StagedMedia, String> {
        validate_media_file(&temp_path, expected_kind, &ext, &hash)
            .map_err(|e| e.to_string())?;
        let filename = format!("{}.{}", hash, ext);
        let sub_dir = &hash[0..2];
        let target_dir = Path::new(&base_dir).join(sub_dir);
        fs::create_dir_all(&target_dir).map_err(|e| e.to_string())?;
        let target_path = target_dir.join(&filename);

        if move_file {
            rename_or_copy(&temp_path, &target_path).map_err(|e| e.to_string())?;
        } else {
            fs::copy(&temp_path, &target_path).map_err(|e| e.to_string())?;
        }

        let file_size = fs::metadata(&target_path).map(|m| m.len()).unwrap_or(0);
        let (exif_json, exif_orientation) = if extract_exif {
            let exif_json = extract_exif_from_image(&target_path);
            let raw_orient = if exif_json.is_some() {
                crate::media_utils::read_exif_orientation_from_path(&target_path)
            } else {
                None
            };
            let exif_orientation = resolve_ingest_orientation(exif_json.is_some(), raw_orient);
            (exif_json, exif_orientation)
        } else {
            (None, None)
        };

        Ok(StagedMedia {
            target_path,
            filename,
            file_size,
            exif_json,
            exif_orientation,
        })
    })
    .await
    .map_err(|e| format!("Blocking ingest task failed: {}", e))?
    .map_err(|e| -> Box<dyn std::error::Error + Send + Sync> { e.into() })
}

#[allow(clippy::too_many_arguments)]
pub async fn process_image_file(
    temp_path: &Path,
    name: &str,
    hash: &str,
    device_id: &str,
    user_id: &Uuid,
    pool: &Data<MainDbPool>,
    geotagging_pool: &Data<GeotaggingDbPool>,
    config: &Config,
    move_file: bool,
    client_created_at: Option<chrono::DateTime<Utc>>,
) -> Result<IngestResult, Box<dyn std::error::Error + Send + Sync>> {
    let raw_ext = Path::new(name).extension().and_then(|s| s.to_str()).unwrap_or("");
    let ext = raw_ext.to_lowercase();

    // 1-2 & 4a. Validate, move/copy, stat, and extract EXIF off the Tokio executor.
    let staged = stage_media_file(
        temp_path,
        "image",
        &ext,
        hash,
        config.get_images_dir(),
        move_file,
        true,
    )
    .await?;

    // 3. Database
    let client = pool.0.get().await?;
    let created_at = Utc::now();

    client.execute(
        "INSERT INTO images (user_id, hash, deviceid, name, ext, created_at, added_at)
         VALUES ($1, $2, $3, $4, $5, $6, NOW())
         ON CONFLICT (user_id, hash) DO UPDATE SET deleted_at = NULL",
        &[user_id, &hash, &device_id, &name, &ext, &created_at]
    ).await?;

    // Track device upload history
    let _ = client.execute(
        "INSERT INTO media_sources (user_id, hash, media_type, device_id, uploaded_at)
         VALUES ($1, $2, 'image', $3, NOW())
         ON CONFLICT DO NOTHING",
        &[user_id, &hash, &device_id],
    ).await;

    // Store file size
    if staged.file_size > 0 {
        let file_size = staged.file_size.min(i64::MAX as u64) as i64;
        let _ = client.execute(
            "UPDATE images SET file_size_bytes = $1 WHERE user_id = $2 AND hash = $3",
            &[&file_size, user_id, &hash],
        ).await;
    }

    // 4b. Persist extracted EXIF metadata
    let mut exif_date: Option<chrono::DateTime<Utc>> = None;
    if let Some(ref exif_json) = staged.exif_json {
        let exif_str = exif_json.to_string();

        // Store EXIF only if not already set (client metadata upload takes priority)
        let _ = client.execute(
            "UPDATE images SET exif = $1 WHERE user_id = $2 AND hash = $3 AND exif IS NULL",
            &[&exif_str, user_id, &hash],
        ).await;

        if let Some(orient) = staged.exif_orientation {
            let _ = client.execute(
                "UPDATE images SET orientation = $1 WHERE user_id = $2 AND hash = $3 AND orientation IS NULL",
                &[&orient, user_id, &hash],
            ).await;
        }

        if let Some(dt_str) = exif_json.get("DateTimeOriginal").and_then(|v| v.as_str()) {
            if let Ok(ndt) = chrono::NaiveDateTime::parse_from_str(dt_str, "%Y-%m-%d %H:%M:%S") {
                exif_date = Some(ndt.and_utc());
            }
        }
    }

    // 5. Pick best date: EXIF > filename > client (apply only if created_at is still upload time)
    let best_date = exif_date
        .or_else(|| utils::parse_date_from_image_name(name))
        .or(client_created_at);

    if let Some(dt) = best_date {
        let _ = client.execute(
            "UPDATE images SET created_at = $1 \
             WHERE user_id = $2 AND hash = $3 \
             AND created_at > NOW() - INTERVAL '1 minute'",
            &[&dt, user_id, &hash],
        ).await;
    }

    // 6. Extract GPS and update location + place (only if not already set)
    if let Some(ref exif_json) = staged.exif_json {
        if let Some((lat, lon)) = utils::extract_gps_coordinates(exif_json) {
            let updated = client.execute(
                "UPDATE images SET location = ST_SetSRID(ST_MakePoint($1, $2), 4326) \
                 WHERE user_id = $3 AND hash = $4 AND location IS NULL",
                &[&lon, &lat, user_id, &hash],
            ).await.unwrap_or(0);

            if updated > 0 {
                if let Some(place) = utils::reverse_geocode(
                    lat, lon, geotagging_pool,
                    config.enable_local_geocoding,
                    config.enable_external_geocoding_fallback,
                ).await {
                    let _ = client.execute(
                        "UPDATE images SET place = $1 WHERE user_id = $2 AND hash = $3 AND place IS NULL",
                        &[&place, user_id, &hash],
                    ).await;
                }
            }
        }
    }

    FILE_UPLOADS_TOTAL.inc();
    if staged.file_size > 0 {
        BYTES_UPLOADED_TOTAL.inc_by(staged.file_size);
    }

    Ok(IngestResult {
        hash: hash.to_string(),
        status: "success".to_string(),
        name: name.to_string(),
        filename: staged.filename,
        path: staged.target_path.to_string_lossy().to_string(),
        thumbnail: false,
        thumbnail_generated: false,
    })
}

#[allow(clippy::too_many_arguments)]
pub async fn process_video_file(
    temp_path: &Path,
    name: &str,
    hash: &str,
    device_id: &str,
    user_id: &Uuid,
    pool: &Data<MainDbPool>,
    config: &Config,
    move_file: bool,
    client_created_at: Option<chrono::DateTime<Utc>>,
) -> Result<IngestResult, Box<dyn std::error::Error + Send + Sync>> {
    let raw_ext = Path::new(name).extension().and_then(|s| s.to_str()).unwrap_or("");
    let ext = raw_ext.to_lowercase();

    let staged = stage_media_file(
        temp_path,
        "video",
        &ext,
        hash,
        config.get_videos_dir(),
        move_file,
        false,
    )
    .await?;

    let client = pool.0.get().await?;
    client.execute(
        "INSERT INTO videos (user_id, hash, deviceid, name, ext, created_at, added_at)
         VALUES ($1, $2, $3, $4, $5, NOW(), NOW())
         ON CONFLICT (user_id, hash) DO UPDATE SET deleted_at = NULL",
        &[user_id, &hash, &device_id, &name, &ext]
    ).await?;

    // Track device upload history
    let _ = client.execute(
        "INSERT INTO media_sources (user_id, hash, media_type, device_id, uploaded_at)
         VALUES ($1, $2, 'video', $3, NOW())
         ON CONFLICT DO NOTHING",
        &[user_id, &hash, &device_id],
    ).await;

    // Store file size
    if staged.file_size > 0 {
        let file_size = staged.file_size.min(i64::MAX as u64) as i64;
        let _ = client.execute(
            "UPDATE videos SET file_size_bytes = $1 WHERE user_id = $2 AND hash = $3",
            &[&file_size, user_id, &hash],
        ).await;
    }

    // Best date: filename > client (apply only if created_at is still upload time)
    let best_date = utils::parse_date_from_video_name(name)
        .or(client_created_at);

    if let Some(dt) = best_date {
        let _ = client.execute(
            "UPDATE videos SET created_at = $1 \
             WHERE user_id = $2 AND hash = $3 \
             AND created_at > NOW() - INTERVAL '1 minute'",
            &[&dt, user_id, &hash],
        ).await;
    }

    FILE_UPLOADS_TOTAL.inc();
    if staged.file_size > 0 {
        BYTES_UPLOADED_TOTAL.inc_by(staged.file_size);
    }

    Ok(IngestResult {
        hash: hash.to_string(),
        status: "success".to_string(),
        name: name.to_string(),
        filename: staged.filename,
        path: staged.target_path.to_string_lossy().to_string(),
        thumbnail: false,
        thumbnail_generated: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sniff_detects_common_media_kinds() {
        assert_eq!(sniff_media_kind(&[0xFF, 0xD8, 0xFF, 0xE0]), Some("image"));
        assert_eq!(sniff_media_kind(&[0x89, 0x50, 0x4E, 0x47]), Some("image"));
        let mut heic = vec![0u8; 12];
        heic[4..8].copy_from_slice(b"ftyp");
        heic[8..12].copy_from_slice(b"heic");
        assert_eq!(sniff_media_kind(&heic), Some("image"));
        let mut mp4 = vec![0u8; 12];
        mp4[4..8].copy_from_slice(b"ftyp");
        mp4[8..12].copy_from_slice(b"isom");
        assert_eq!(sniff_media_kind(&mp4), Some("video"));
        let mut mov = vec![0u8; 12];
        mov[4..8].copy_from_slice(b"ftyp");
        mov[8..12].copy_from_slice(b"qt  ");
        assert_eq!(sniff_media_kind(&mov), Some("video"));
    }

    #[test]
    fn sniff_rejects_active_content() {
        // HTML/SVG/text must never pass as media
        assert_eq!(sniff_media_kind(b"<html><body>hi</body></html>"), None);
        assert_eq!(sniff_media_kind(b"<?xml version=\"1.0\"?><svg"), None);
        assert_eq!(sniff_media_kind(b""), None);
        assert_eq!(sniff_media_kind(b"Just some text"), None);
    }

    #[test]
    fn ext_allowlists_reject_active_extensions() {
        assert!(IMAGE_EXTS.contains(&"jpg".to_string().as_str()));
        assert!(!IMAGE_EXTS.contains(&"html".to_string().as_str()));
        assert!(!IMAGE_EXTS.contains(&"svg".to_string().as_str()));
        assert!(VIDEO_EXTS.contains(&"mp4".to_string().as_str()));
        assert!(!VIDEO_EXTS.contains(&"php".to_string().as_str()));
    }

    #[test]
    fn resolve_ingest_orientation_defaults_missing_and_zero_exif_to_normal() {
        assert_eq!(resolve_ingest_orientation(true, Some(6)), Some(6));
        assert_eq!(resolve_ingest_orientation(true, Some(0)), Some(1));
        assert_eq!(resolve_ingest_orientation(true, Some(9)), Some(1));
        assert_eq!(resolve_ingest_orientation(true, None), Some(1));
        assert_eq!(resolve_ingest_orientation(false, None), None);
    }
}
