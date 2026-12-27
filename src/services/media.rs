use actix_files;
use actix_web::{ get, post, web, HttpRequest, HttpResponse };
use base64::{Engine as _, engine::general_purpose};
use futures_util::StreamExt;
use log::{ error, info, warn };
use serde::{Serialize, Deserialize};
use serde_json;
use utoipa::{ToSchema, IntoParams};
use std::collections::HashSet;
use std::path::Path;

use crate::config::Config;
use crate::utils;
use crate::db::{MainDbPool, GeotaggingDbPool};
use crate::services::ingest;

#[derive(Deserialize, Default, ToSchema, IntoParams)]
pub struct GetImageQuery {
    /// Optional maximum width or height in pixels (clamped to 256..=3840).
    /// When provided, returns an orientation-baked JPEG fit within `max_dim`
    /// (avoiding GPU texture size limits and multi-megabyte transfers on slideshows).
    #[serde(default)]
    pub max_dim: Option<u32>,
}

/// Render a display-sized, orientation-baked JPEG fit within `max_dim`.
/// Uses a zero-reencode fast path for already-upright JPEGs that fit within `max_dim`.
fn render_display_jpeg(
    data: &[u8],
    orientation: Option<i16>,
    max_dim: u32,
) -> Result<Vec<u8>, String> {
    use image::ImageFormat;
    let max_dim = max_dim.clamp(256, 3840);
    let file_orient = crate::media_utils::read_exif_orientation_from_bytes(data);
    let effective_orient = orientation
        .filter(|o| (1..=8).contains(o))
        .map(|o| o as u16)
        .or_else(|| file_orient.filter(|o| (1..=8).contains(o)))
        .unwrap_or(1);

    if let Ok(reader) = image::io::Reader::new(std::io::Cursor::new(data)).with_guessed_format() {
        let fmt = reader.format();
        if let Ok((w, h)) = reader.into_dimensions() {
            if fmt == Some(ImageFormat::Jpeg)
                && w <= max_dim
                && h <= max_dim
                && effective_orient == 1
                && file_orient.is_none_or(|o| o == 1)
            {
                return Ok(data.to_vec());
            }
        }
    }

    let img = image::load_from_memory(data)
        .map_err(|e| format!("Failed to decode image for display resize: {}", e))?;
    let oriented = crate::media_utils::apply_orientation_to_image(img, effective_orient);
    let resized = if oriented.width() > max_dim || oriented.height() > max_dim {
        oriented.resize(max_dim, max_dim, image::imageops::FilterType::Triangle)
    } else {
        oriented
    };
    let rgb = resized.to_rgb8();
    let mut buf = Vec::new();
    let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut buf, 88);
    enc.encode_image(&rgb)
        .map_err(|e| format!("Failed to encode display JPEG: {}", e))?;
    Ok(buf)
}

#[utoipa::path(
    get,
    path = "/image/{image_hash}",
    params(
        ("image_hash" = String, Path, description = "Image hash"),
        GetImageQuery
    ),
    responses(
        (status = 200, description = "Image found"),
        (status = 401, description = "Unauthorized"),
        (status = 404, description = "Image not found"),
        (status = 500, description = "Internal server error")
    )
)]
#[get("/image/{image_hash}")]
pub async fn get_image(
    req: HttpRequest,
    path: web::Path<String>,
    query: web::Query<GetImageQuery>,
    pool: web::Data<MainDbPool>,
    config: web::Data<Config>,
) -> Result<HttpResponse, actix_web::Error> {
    let claims = match utils::authenticate_request(&req, "get_image", config.get_api_key()).await {
        Ok(claims) => claims,
        Err(response) => return Ok(response),
    };

    let hash_to_find = path.into_inner();
    let client = utils::get_db_client(&pool.0).await?;
    let user_uuid = utils::parse_user_uuid(&claims.user_id)?;

    let row = client
        .query_opt(
            "SELECT name, place, ext, orientation FROM images WHERE user_id = $1 AND hash = $2 AND deleted_at IS NULL LIMIT 1",
            &[&user_uuid, &hash_to_find]
        ).await
        .map_err(|e| {
            error!("Failed to query image from database: {}", e);
            actix_web::error::ErrorInternalServerError("Failed to retrieve image info")
        })?;

    if let Some(row) = row {
        let original_name: String = row.get(0);
        let place: Option<String> = row.get(1);
        let extension: String = row.get(2);
        let orientation: Option<i16> = row.get(3);

        let image_path = match crate::media_utils::safe_resolve_content_path(
            config.get_images_dir(),
            &hash_to_find,
            &extension,
        ) {
            Ok(p) => p,
            Err(e) => {
                error!(
                    "Unsafe or missing image path for hash '{}': {}",
                    hash_to_find, e
                );
                return Ok(HttpResponse::NotFound().body("Image not found"));
            }
        };

        // Guess the MIME type from the file extension for the Content-Type header.
        let mime_type = mime_guess::from_path(&image_path).first_or_octet_stream();
        let ext_lc = extension.to_lowercase();
        let inline_safe = crate::services::ingest::IMAGE_EXTS.contains(&ext_lc.as_str());

        if let Some(max_dim) = query.max_dim.filter(|_| inline_safe && ext_lc != "svg") {
            let path_for_block = image_path.clone();
            let hash_for_log = hash_to_find.clone();
            let render_res = tokio::task::spawn_blocking(move || -> std::io::Result<(Vec<u8>, bool)> {
                let data = std::fs::read(&path_for_block)?;
                match render_display_jpeg(&data, orientation, max_dim) {
                    Ok(jpeg_bytes) => Ok((jpeg_bytes, true)),
                    Err(e) => {
                        warn!(
                            "Falling back to original bytes for display resize of '{}': {}",
                            hash_for_log, e
                        );
                        Ok((data, false))
                    }
                }
            })
            .await
            .map_err(|e| {
                error!("Blocking display image render failed for '{}': {}", hash_to_find, e);
                actix_web::error::ErrorInternalServerError("Could not read image file.")
            })?;

            return match render_res {
                Ok((data, rendered_jpeg)) => {
                    info!("Serving display image (max_dim={}): {:?}", max_dim, image_path);
                    let mut response = HttpResponse::Ok();
                    if rendered_jpeg {
                        response.content_type("image/jpeg");
                    } else {
                        response.content_type(mime_type.as_ref());
                    }
                    response.insert_header(("Cache-Control", "private, max-age=86400"));
                    response.insert_header(("Content-Disposition", format!("inline; filename=\"{}\"", original_name)));
                    if let Some(place_value) = place {
                        response.insert_header(("X-Image-Place", place_value));
                    }
                    Ok(response.body(data))
                }
                Err(e) => {
                    error!(
                        "Local image file not found. Hash: '{}', Path: {:?}, Error: {}",
                        hash_to_find, image_path, e
                    );
                    Err(actix_web::error::ErrorInternalServerError("Could not read image file."))
                }
            };
        }

        // Orientation correction on serve:
        // - JPEG: guarantee the file carries the DB-verified orientation
        //   tag (inject minimal EXIF, splice into existing EXIF, or
        //   rewrite a stale tag). Browsers then render it upright.
        // - PNG (no EXIF container): rotate pixels losslessly instead.
        // Only these cases rewrite bytes in memory; everything else streams from disk.
        let rewrite_orient = orientation.filter(|o| (1..=8).contains(o)).and_then(|o| {
            if ext_lc == "jpg" || ext_lc == "jpeg" || (ext_lc == "png" && o > 1) {
                Some(o as u16)
            } else {
                None
            }
        });

        if let Some(o) = rewrite_orient {
            let path_for_block = image_path.clone();
            let ext_for_block = ext_lc.clone();
            let read_res = tokio::task::spawn_blocking(move || -> std::io::Result<Vec<u8>> {
                let data = std::fs::read(&path_for_block)?;
                if ext_for_block == "jpg" || ext_for_block == "jpeg" {
                    Ok(crate::media_utils::ensure_exif_orientation(&data, o))
                } else {
                    Ok(crate::media_utils::rotate_png_bytes(&data, o).unwrap_or(data))
                }
            })
            .await
            .map_err(|e| {
                error!("Blocking image read failed for '{}': {}", hash_to_find, e);
                actix_web::error::ErrorInternalServerError("Could not read image file.")
            })?;

            match read_res {
                Ok(data) => {
                    info!("Serving image: {:?}", image_path);
                    let disposition = if inline_safe {
                        format!("inline; filename=\"{}\"", original_name)
                    } else {
                        "attachment".to_string()
                    };
                    let mut response = HttpResponse::Ok();
                    if inline_safe {
                        response.content_type(mime_type.as_ref());
                    } else {
                        response.content_type("application/octet-stream");
                    }
                    response.insert_header(("Content-Disposition", disposition));
                    if let Some(place_value) = place {
                        response.insert_header(("X-Image-Place", place_value));
                    }
                    Ok(response.body(data))
                }
                Err(e) => {
                    error!(
                        "Local image file not found. Hash: '{}', Path: {:?}, Error: {}",
                        hash_to_find,
                        image_path,
                        e
                    );
                    Err(actix_web::error::ErrorInternalServerError("Could not read image file."))
                }
            }
        } else {
            match actix_files::NamedFile::open_async(&image_path).await {
                Ok(file) => {
                    info!("Serving image: {:?}", image_path);
                    let file = if inline_safe {
                        file.set_content_type(mime_type).set_content_disposition(
                            actix_web::http::header::ContentDisposition {
                                disposition: actix_web::http::header::DispositionType::Inline,
                                parameters: vec![actix_web::http::header::DispositionParam::Filename(
                                    original_name,
                                )],
                            },
                        )
                    } else {
                        file.set_content_type(mime_guess::mime::APPLICATION_OCTET_STREAM)
                            .set_content_disposition(
                                actix_web::http::header::ContentDisposition {
                                    disposition:
                                        actix_web::http::header::DispositionType::Attachment,
                                    parameters: vec![],
                                },
                            )
                    };
                    let mut response = file.into_response(&req);
                    if let Some(place_value) = place {
                        if let Ok(val) = actix_web::http::header::HeaderValue::try_from(place_value) {
                            response.headers_mut().insert(
                                actix_web::http::header::HeaderName::from_static("x-image-place"),
                                val,
                            );
                        }
                    }
                    Ok(response)
                }
                Err(e) => {
                    error!(
                        "Local image file not found. Hash: '{}', Path: {:?}, Error: {}",
                        hash_to_find,
                        image_path,
                        e
                    );
                    Err(actix_web::error::ErrorInternalServerError("Could not read image file."))
                }
            }
        }
    } else {
        warn!("Image not found for hash: '{}'", hash_to_find);
        Ok(
            HttpResponse::NotFound().json(
                serde_json::json!({"status": "error", "message": "Image not found."})
            )
        )
    }
}

#[utoipa::path(
    get,
    path = "/video/{video_hash}",
    responses(
        (status = 200, description = "Video found"),
        (status = 401, description = "Unauthorized"),
        (status = 404, description = "Video not found"),
        (status = 500, description = "Internal server error")
    )
)]
#[get("/video/{video_hash}")]
pub async fn get_video(
    req: HttpRequest,
    path: web::Path<String>,
    pool: web::Data<MainDbPool>,
    config: web::Data<Config>,
) -> Result<HttpResponse, actix_web::Error> {
    let claims = match utils::authenticate_request(&req, "get_video", config.get_api_key()).await {
        Ok(claims) => claims,
        Err(response) => return Ok(response),
    };

    let hash_to_find = path.into_inner();
    let client = utils::get_db_client(&pool.0).await?;
    let user_uuid = utils::parse_user_uuid(&claims.user_id)?;

    let row = client
        .query_opt(
            "SELECT name, ext FROM videos WHERE user_id = $1 AND hash = $2 AND deleted_at IS NULL LIMIT 1",
            &[&user_uuid, &hash_to_find]
        ).await
        .map_err(|e| {
            error!("Failed to query video from database: {}", e);
            actix_web::error::ErrorInternalServerError("Failed to retrieve video info")
        })?;

    if let Some(row) = row {
        let original_name: String = row.get(0);
        let extension: String = row.get(1);

        let video_path = match crate::media_utils::safe_resolve_content_path(
            config.get_videos_dir(),
            &hash_to_find,
            &extension,
        ) {
            Ok(p) => p,
            Err(e) => {
                error!(
                    "Unsafe or missing video path for hash '{}': {}",
                    hash_to_find, e
                );
                return Ok(HttpResponse::NotFound().body("Video not found"));
            }
        };

        // Guess the MIME type from the file extension for the Content-Type header.
        let mime_type = mime_guess::from_path(&video_path).first_or_octet_stream();

        match actix_files::NamedFile::open(&video_path) {
            Ok(file) => {
                info!("Serving video: {:?}", video_path);
                // Same inline-safe defense as images: only allow-listed video
                // extensions may render inline from our origin; anything else is
                // forced to download as inert octet-stream.
                const INLINE_SAFE_VIDEO_EXTS: &[&str] = &["mp4", "mov", "webm", "m4v"];
                let ext_lc = extension.to_lowercase();
                if INLINE_SAFE_VIDEO_EXTS.contains(&ext_lc.as_str()) {
                    Ok(file
                        .set_content_type(mime_type)
                        .set_content_disposition(actix_web::http::header::ContentDisposition {
                            disposition: actix_web::http::header::DispositionType::Inline,
                            parameters: vec![actix_web::http::header::DispositionParam::Filename(original_name.clone())],
                        })
                        .into_response(&req))
                } else {
                    Ok(file
                        .set_content_type(mime_guess::mime::APPLICATION_OCTET_STREAM)
                        .set_content_disposition(actix_web::http::header::ContentDisposition {
                            disposition: actix_web::http::header::DispositionType::Attachment,
                            parameters: vec![actix_web::http::header::DispositionParam::Filename(original_name.clone())],
                        })
                        .into_response(&req))
                }
            }
            Err(e) => {
                error!(
                    "Local video file not found. Hash: '{}', Path: {:?}, Error: {}",
                    hash_to_find,
                    video_path,
                    e
                );
                Err(actix_web::error::ErrorInternalServerError("Could not open video file for streaming."))
            }
        }
    } else {
        warn!("Video not found for hash: '{}'", hash_to_find);
        Ok(
            HttpResponse::NotFound().json(
                serde_json::json!({"status": "error", "message": "Video not found."})
            )
        )
    }
}

/// Derive a display orientation label from stored dimensions + EXIF-style
/// orientation. Orientations 5-8 swap the sensor width/height, so the
/// *effective* dimensions decide Landscape vs Portrait vs Square.
/// Effective display dimensions after applying the EXIF-style rotation.
/// Orientations 5-8 swap the sensor's width/height.
fn effective_dimensions(
    width: Option<i32>,
    height: Option<i32>,
    orientation: Option<i16>,
) -> Option<(i64, i64)> {
    let (w, h) = match (width, height) {
        (Some(w), Some(h)) if w > 0 && h > 0 => (w as i64, h as i64),
        _ => return None,
    };
    let swaps = matches!(orientation, Some(5..=8));
    Some(if swaps { (h, w) } else { (w, h) })
}

/// "W × H" of the DISPLAYED image (post-rotation), e.g. `"3000 × 4000"`.
pub fn resolution_label(
    width: Option<i32>,
    height: Option<i32>,
    orientation: Option<i16>,
) -> Option<String> {
    effective_dimensions(width, height, orientation)
        .map(|(ew, eh)| format!("{ew} × {eh}"))
}

pub fn orientation_label(
    width: Option<i32>,
    height: Option<i32>,
    orientation: Option<i16>,
) -> Option<String> {
    let (ew, eh) = effective_dimensions(width, height, orientation)?;
    const TOL: i64 = 5; // percent tolerance around square
    if (ew - eh).abs() * 100 <= eh * TOL {
        Some("Square".to_string())
    } else if ew > eh {
        Some("Landscape".to_string())
    } else {
        Some("Portrait".to_string())
    }
}

#[derive(Serialize, ToSchema)]
#[schema(example = json!({
    "hash": "somehash",
    "name": "IMG_20231222_101010.jpg",
    "description": "A beautiful sunset over the mountains",
    "place": "Paris, France",
    "created_at": "2025-01-01T12:00:00Z",
    "exif": "{...}",
    "starred": false,
    "device_id": "pixel-7",
    "file_size_bytes": 4567890,
    "width": 4032,
    "height": 3024,
    "orientation": 6,
    "orientation_label": "Portrait",
    "resolution_label": "3024 × 4032",
    "media_type": "image"
}))]
pub struct ImageMetadata {
    pub hash: String,
    pub name: String,
    pub description: Option<String>,
    pub place: Option<String>,
    pub created_at: String,
    pub exif: Option<String>,
    pub starred: bool,
    pub device_id: Option<String>,
    pub file_size_bytes: Option<i64>,
    pub width: Option<i32>,
    pub height: Option<i32>,
    /// Raw EXIF-style orientation value (1-8). NULL when unknown.
    pub orientation: Option<i16>,
    /// Display orientation derived from effective dimensions after the
    /// stored orientation is applied ("Landscape" / "Portrait" / "Square").
    #[serde(skip_serializing_if = "Option::is_none")]
    pub orientation_label: Option<String>,
    /// Displayed resolution "W × H" after rotation is applied.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resolution_label: Option<String>,
    pub media_type: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub latitude: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub longitude: Option<f64>,
}

#[utoipa::path(
    get,
    path = "/image/{image_hash}/metadata",
    responses(
        (status = 200, description = "Image metadata found", body = ImageMetadata),
        (status = 401, description = "Unauthorized"),
        (status = 404, description = "Image not found"),
        (status = 500, description = "Internal server error")
    )
)]
#[get("/image/{image_hash}/metadata")]
pub async fn get_image_metadata(
    req: HttpRequest,
    path: web::Path<String>,
    pool: web::Data<MainDbPool>,
    config: web::Data<Config>
) -> Result<HttpResponse, actix_web::Error> {
    let claims = match utils::authenticate_request(&req, "get_image_metadata", config.get_api_key()).await {
        Ok(claims) => claims,
        Err(response) => return Ok(response),
    };

    let hash_to_find = path.into_inner();
    let user_uuid = utils::parse_user_uuid(&claims.user_id)?;
    let client = utils::get_db_client(&pool.0).await?;

    let img_row = client
        .query_opt(
            "SELECT i.hash, i.name, i.description, i.place, i.created_at, i.exif, 
             CASE WHEN s.hash IS NOT NULL THEN true ELSE false END as starred, 
             i.deviceid, i.file_size_bytes, i.width, i.height, i.orientation, ST_Y(i.location::geometry) as latitude, ST_X(i.location::geometry) as longitude FROM images i 
             LEFT JOIN starred_images s ON i.hash = s.hash AND s.user_id = $1 
             WHERE i.user_id = $1 AND i.hash = $2 AND i.deleted_at IS NULL LIMIT 1",
            &[&user_uuid, &hash_to_find]
        ).await
        .map_err(|e| {
            error!("Failed to query image metadata from database: {:?}", e);
            actix_web::error::ErrorInternalServerError("Failed to retrieve image metadata")
        })?;

    if let Some(row) = img_row {
        let file_size: Option<i64> = row.get(8);
        let metadata = ImageMetadata {
            hash: row.get(0),
            name: row.get(1),
            description: row.get(2),
            place: row.get(3),
            created_at: row.get::<_, chrono::DateTime<chrono::Utc>>(4).to_rfc3339(),
            exif: row.get(5),
            starred: row.get(6),
            device_id: row.get(7),
            file_size_bytes: file_size,
            width: row.get(9),
            height: row.get(10),
            orientation: row.get(11),
            orientation_label: orientation_label(row.get(9), row.get(10), row.get(11)),
            resolution_label: resolution_label(row.get(9), row.get(10), row.get(11)),
            media_type: Some("image".to_string()),
            latitude: row.get(12),
            longitude: row.get(13),
        };

        info!("Serving metadata for image: {}", hash_to_find);
        return Ok(HttpResponse::Ok().json(metadata));
    }

    let vid_row = client
        .query_opt(
            "SELECT v.hash, v.name, v.description, NULL::text as place, v.created_at, NULL::text as exif, 
             CASE WHEN s.hash IS NOT NULL THEN true ELSE false END as starred, 
             v.deviceid, v.file_size_bytes, NULL::integer as width, NULL::integer as height, NULL::smallint as orientation 
             FROM videos v 
             LEFT JOIN starred_videos s ON v.hash = s.hash AND s.user_id = $1 
             WHERE v.user_id = $1 AND v.hash = $2 AND v.deleted_at IS NULL LIMIT 1",
            &[&user_uuid, &hash_to_find]
        ).await
        .map_err(|e| {
            error!("Failed to query video metadata from database: {:?}", e);
            actix_web::error::ErrorInternalServerError("Failed to retrieve video metadata")
        })?;

    if let Some(row) = vid_row {
        let file_size: Option<i64> = row.get(8);
        let metadata = ImageMetadata {
            hash: row.get(0),
            name: row.get(1),
            description: row.get(2),
            place: row.get(3),
            created_at: row.get::<_, chrono::DateTime<chrono::Utc>>(4).to_rfc3339(),
            exif: row.get(5),
            starred: row.get(6),
            device_id: row.get(7),
            file_size_bytes: file_size,
            width: row.get(9),
            height: row.get(10),
            orientation: None,
            orientation_label: None,
            resolution_label: None,
            media_type: Some("video".to_string()),
            latitude: None,
            longitude: None,
        };

        info!("Serving metadata for video: {}", hash_to_find);
        return Ok(HttpResponse::Ok().json(metadata));
    }

    warn!("Media not found for hash: '{}'", hash_to_find);
    Ok(
        HttpResponse::NotFound().json(
            serde_json::json!({"status": "error", "message": "Media not found."})
        )
    )
}

#[derive(Serialize, ToSchema)]
#[schema(example = json!({
    "hash": "somehash",
    "starred": true
}))]
pub struct StarResponse {
    pub hash: String,
    pub starred: bool,
}

/// Shared implementation for toggling star status on images or videos.
async fn toggle_media_star_inner(
    pool: &deadpool_postgres::Pool,
    media_table: &str,
    starred_table: &str,
    hash: &str,
    user_uuid: &uuid::Uuid,
) -> Result<HttpResponse, actix_web::Error> {
    crate::utils::validate_table_name(media_table).map_err(actix_web::error::ErrorBadRequest)?;
    crate::utils::validate_table_name(starred_table).map_err(actix_web::error::ErrorBadRequest)?;
    let mut client = utils::get_db_client(pool).await?;

    let transaction = client.transaction().await.map_err(|e| {
        error!("Failed to start transaction: {}", e);
        actix_web::error::ErrorInternalServerError("Database error")
    })?;

    // Verify the media exists and user has access
    let exists = transaction
        .query_opt(
            &format!("SELECT 1 FROM {} WHERE user_id = $1 AND hash = $2 AND deleted_at IS NULL LIMIT 1", media_table),
            &[user_uuid, &hash]
        )
        .await
        .map_err(|e| {
            error!("Failed to check {} existence: {}", media_table, e);
            actix_web::error::ErrorInternalServerError("Database error")
        })?
        .is_some();

    if !exists {
        warn!("{} not found or access denied for hash: '{}'", media_table, hash);
        return Ok(HttpResponse::NotFound().json(
            serde_json::json!({"status": "error", "message": format!("{} not found.", media_table.trim_end_matches('s'))})
        ));
    }

    // Check current starred status
    let is_starred = transaction
        .query_opt(
            &format!("SELECT 1 FROM {} WHERE user_id = $1 AND hash = $2", starred_table),
            &[user_uuid, &hash]
        )
        .await
        .map_err(|e| {
            error!("Failed to check starred status: {}", e);
            actix_web::error::ErrorInternalServerError("Database error")
        })?
        .is_some();

    // Toggle
    let new_starred_status = if is_starred {
        transaction
            .execute(
                &format!("DELETE FROM {} WHERE user_id = $1 AND hash = $2", starred_table),
                &[user_uuid, &hash]
            )
            .await
            .map_err(|e| {
                error!("Failed to unstar: {}", e);
                actix_web::error::ErrorInternalServerError("Failed to update star status")
            })?;
        false
    } else {
        transaction
            .execute(
                &format!("INSERT INTO {} (user_id, hash) VALUES ($1, $2)", starred_table),
                &[user_uuid, &hash]
            )
            .await
            .map_err(|e| {
                error!("Failed to star: {}", e);
                actix_web::error::ErrorInternalServerError("Failed to update star status")
            })?;
        true
    };

    transaction.commit().await.map_err(|e| {
        error!("Failed to commit transaction: {}", e);
        actix_web::error::ErrorInternalServerError("Failed to save star status")
    })?;

    info!("{} {} starred status set to: {}", media_table, hash, new_starred_status);

    Ok(HttpResponse::Ok().json(StarResponse {
        hash: hash.to_string(),
        starred: new_starred_status,
    }))
}

#[utoipa::path(
    post,
    path = "/image/{image_hash}/star",
    responses(
        (status = 200, description = "Star status toggled successfully", body = StarResponse),
        (status = 401, description = "Unauthorized"),
        (status = 404, description = "Image not found"),
        (status = 500, description = "Internal server error")
    )
)]
#[actix_web::post("/image/{image_hash}/star")]
pub async fn toggle_image_star(
    req: HttpRequest,
    path: web::Path<String>,
    pool: web::Data<MainDbPool>,
    config: web::Data<Config>
) -> Result<HttpResponse, actix_web::Error> {
    let claims = match utils::authenticate_request(&req, "toggle_image_star", config.get_api_key()).await {
        Ok(claims) => claims,
        Err(response) => return Ok(response),
    };
    let user_uuid = utils::parse_user_uuid(&claims.user_id)?;
    let hash = path.into_inner();
    toggle_media_star_inner(&pool.0, "images", "starred_images", &hash, &user_uuid).await
}

#[utoipa::path(
    post,
    path = "/video/{video_hash}/star",
    params(
        ("video_hash" = String, Path, description = "Video hash to toggle star status")
    ),
    responses(
        (status = 200, description = "Star status toggled successfully", body = StarResponse),
        (status = 404, description = "Video not found"),
        (status = 500, description = "Internal server error")
    )
)]
#[actix_web::post("/video/{video_hash}/star")]
pub async fn toggle_video_star(
    req: HttpRequest,
    path: web::Path<String>,
    pool: web::Data<MainDbPool>,
    config: web::Data<Config>
) -> Result<HttpResponse, actix_web::Error> {
    let claims = match utils::authenticate_request(&req, "toggle_video_star", config.get_api_key()).await {
        Ok(claims) => claims,
        Err(response) => return Ok(response),
    };
    let user_uuid = utils::parse_user_uuid(&claims.user_id)?;
    let hash = path.into_inner();
    toggle_media_star_inner(&pool.0, "videos", "starred_videos", &hash, &user_uuid).await
}

#[derive(Deserialize, ToSchema)]
pub struct UpdateOrientationRequest {
    /// Desired EXIF orientation (1-8), or None
    #[serde(default)]
    pub orientation: Option<i16>,
    /// Relative rotation: "cw" (90° clockwise), "ccw" (90° counter-clockwise), or "180"
    #[serde(default)]
    pub rotate: Option<String>,
}

#[derive(Serialize, ToSchema)]
pub struct UpdateOrientationResponse {
    pub status: String,
    pub orientation: i16,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub orientation_label: Option<String>,
}

#[utoipa::path(
    post,
    path = "/image/{image_hash}/orientation",
    request_body = UpdateOrientationRequest,
    responses(
        (status = 200, description = "Image orientation updated successfully", body = UpdateOrientationResponse),
        (status = 400, description = "Invalid orientation request"),
        (status = 401, description = "Unauthorized"),
        (status = 404, description = "Image not found"),
        (status = 500, description = "Internal server error")
    )
)]
#[actix_web::post("/image/{image_hash}/orientation")]
pub async fn update_image_orientation(
    req: HttpRequest,
    path: web::Path<String>,
    body: web::Json<UpdateOrientationRequest>,
    pool: web::Data<MainDbPool>,
    config: web::Data<Config>,
) -> Result<HttpResponse, actix_web::Error> {
    let claims = match utils::authenticate_request(&req, "update_image_orientation", config.get_api_key()).await {
        Ok(claims) => claims,
        Err(response) => return Ok(response),
    };
    let user_uuid = utils::parse_user_uuid(&claims.user_id)?;
    let hash = path.into_inner();
    if !crate::media_utils::is_valid_content_hash(&hash) {
        return Ok(HttpResponse::NotFound().json(serde_json::json!({
            "status": "error",
            "message": "Image not found"
        })));
    }
    let client = utils::get_db_client(&pool.0).await?;

    let row = client
        .query_opt(
            "SELECT ext, orientation, width, height FROM images WHERE user_id = $1 AND hash = $2 AND deleted_at IS NULL LIMIT 1",
            &[&user_uuid, &hash]
        )
        .await
        .map_err(|e| {
            error!("Failed to query image for orientation update: {}", e);
            actix_web::error::ErrorInternalServerError("Database error")
        })?;

    let (ext, cur_orient, width, height) = match row {
        Some(r) => (
            r.get::<_, String>(0),
            r.get::<_, Option<i16>>(1),
            r.get::<_, Option<i32>>(2),
            r.get::<_, Option<i32>>(3),
        ),
        None => {
            return Ok(HttpResponse::NotFound().json(serde_json::json!({
                "status": "error",
                "message": "Image not found"
            })));
        }
    };

    let new_orient = if let Some(ref dir) = body.rotate {
        match dir.to_lowercase().as_str() {
            "cw" | "90" | "right" => crate::media_utils::rotate_orientation_cw(cur_orient),
            "ccw" | "-90" | "270" | "left" => crate::media_utils::rotate_orientation_ccw(cur_orient),
            "180" => crate::media_utils::rotate_orientation_180(cur_orient),
            _ => {
                return Ok(HttpResponse::BadRequest().json(serde_json::json!({
                    "status": "error",
                    "message": "Invalid rotate direction. Use 'cw', 'ccw', or '180'."
                })));
            }
        }
    } else if let Some(o) = body.orientation {
        if !(1..=8).contains(&o) {
            return Ok(HttpResponse::BadRequest().json(serde_json::json!({
                "status": "error",
                "message": "Orientation must be between 1 and 8"
            })));
        }
        o
    } else {
        return Ok(HttpResponse::BadRequest().json(serde_json::json!({
            "status": "error",
            "message": "Either 'rotate' or 'orientation' must be specified"
        })));
    };

    // Regenerate per-user thumbnail overlay on disk with the new orientation BEFORE committing the DB update
    let thumb_filename = format!("{}.{}.thumb.jpg", hash, user_uuid);
    let image_sub_dir_path = utils::get_subdirectory_path(config.get_images_dir(), &hash);
    let image_thumb_path = image_sub_dir_path.join(&thumb_filename);
    let has_thumbnail = if let Ok(image_path) = crate::media_utils::safe_resolve_content_path(
        config.get_images_dir(),
        &hash,
        &ext,
    ) {
        crate::services::thumbnail::generate_thumbnail_for_image(
            &image_path,
            &image_thumb_path,
            500,
            Some(new_orient),
        )
        .await
        .map_err(|e| {
            error!("Failed to regenerate thumbnail for image {}: {}", hash, e);
            actix_web::error::ErrorInternalServerError("Failed to regenerate thumbnail")
        })?;
        true
    } else {
        false
    };

    client
        .execute(
            "UPDATE images SET orientation = $1, has_thumbnail = $2 WHERE user_id = $3 AND hash = $4 AND deleted_at IS NULL",
            &[&new_orient, &has_thumbnail, &user_uuid, &hash]
        )
        .await
        .map_err(|e| {
            error!("Failed to update image orientation in database: {}", e);
            actix_web::error::ErrorInternalServerError("Database error")
        })?;

    let new_label = orientation_label(width, height, Some(new_orient));

    info!("Updated orientation for image {} to {} ({:?})", hash, new_orient, new_label);
    Ok(HttpResponse::Ok().json(UpdateOrientationResponse {
        status: "success".to_string(),
        orientation: new_orient,
        orientation_label: new_label,
    }))
}

#[derive(Deserialize, ToSchema)]
pub struct UpdatePlaceRequest {
    /// Name of place / location (e.g. "Paris, France"). Passing None or empty string clears the place.
    #[serde(default)]
    pub place: Option<String>,
    /// Latitude in decimal degrees (optional)
    #[serde(default)]
    pub latitude: Option<f64>,
    /// Longitude in decimal degrees (optional)
    #[serde(default)]
    pub longitude: Option<f64>,
}

#[derive(Serialize, ToSchema)]
pub struct UpdatePlaceResponse {
    pub status: String,
    pub place: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub latitude: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub longitude: Option<f64>,
}

#[utoipa::path(
    post,
    path = "/image/{image_hash}/place",
    request_body = UpdatePlaceRequest,
    responses(
        (status = 200, description = "Image place updated successfully", body = UpdatePlaceResponse),
        (status = 401, description = "Unauthorized"),
        (status = 404, description = "Image not found"),
        (status = 500, description = "Internal server error")
    )
)]
#[actix_web::post("/image/{image_hash}/place")]
pub async fn update_image_place(
    req: HttpRequest,
    path: web::Path<String>,
    body: web::Json<UpdatePlaceRequest>,
    pool: web::Data<MainDbPool>,
    config: web::Data<Config>,
) -> Result<HttpResponse, actix_web::Error> {
    let claims = match utils::authenticate_request(&req, "update_image_place", config.get_api_key()).await {
        Ok(claims) => claims,
        Err(response) => return Ok(response),
    };
    let user_uuid = utils::parse_user_uuid(&claims.user_id)?;
    let hash = path.into_inner();
    if !crate::media_utils::is_valid_content_hash(&hash) {
        return Ok(HttpResponse::NotFound().json(serde_json::json!({
            "status": "error",
            "message": "Image not found"
        })));
    }
    let client = utils::get_db_client(&pool.0).await?;

    let exists = client
        .query_one(
            "SELECT EXISTS (SELECT 1 FROM images WHERE user_id = $1 AND hash = $2 AND deleted_at IS NULL)",
            &[&user_uuid, &hash]
        )
        .await
        .map_err(|e| {
            error!("Failed to verify image existence: {}", e);
            actix_web::error::ErrorInternalServerError("Database error")
        })?
        .get::<_, bool>(0);

    if !exists {
        return Ok(HttpResponse::NotFound().json(serde_json::json!({
            "status": "error",
            "message": "Image not found"
        })));
    }

    // Validate coordinate pair: both latitude and longitude must be provided together
    if body.latitude.is_some() != body.longitude.is_some() {
        return Ok(HttpResponse::BadRequest().json(serde_json::json!({
            "status": "error",
            "message": "Both latitude and longitude must be provided together"
        })));
    }

    // Validate coordinate ranges and finiteness
    if let (Some(lat), Some(lon)) = (body.latitude, body.longitude) {
        if !lat.is_finite() || !(-90.0..=90.0).contains(&lat) || !lon.is_finite() || !(-180.0..=180.0).contains(&lon) {
            return Ok(HttpResponse::BadRequest().json(serde_json::json!({
                "status": "error",
                "message": "Latitude must be between -90 and 90, and longitude between -180 and 180"
            })));
        }
    }

    let cleaned_place = body
        .place
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from);

    let updated_row = match (cleaned_place.as_ref(), body.latitude, body.longitude) {
        (Some(p), Some(lat), Some(lon)) => {
            client
                .query_opt(
                    "UPDATE images SET place = $1, location = ST_SetSRID(ST_MakePoint($2, $3), 4326) WHERE user_id = $4 AND hash = $5 AND deleted_at IS NULL RETURNING place, ST_Y(location::geometry), ST_X(location::geometry)",
                    &[&p, &lon, &lat, &user_uuid, &hash]
                )
                .await
        }
        (None, Some(lat), Some(lon)) => {
            client
                .query_opt(
                    "UPDATE images SET place = NULL, location = ST_SetSRID(ST_MakePoint($1, $2), 4326) WHERE user_id = $3 AND hash = $4 AND deleted_at IS NULL RETURNING place, ST_Y(location::geometry), ST_X(location::geometry)",
                    &[&lon, &lat, &user_uuid, &hash]
                )
                .await
        }
        (Some(p), None, None) => {
            client
                .query_opt(
                    "UPDATE images SET place = $1 WHERE user_id = $2 AND hash = $3 AND deleted_at IS NULL RETURNING place, ST_Y(location::geometry), ST_X(location::geometry)",
                    &[&p, &user_uuid, &hash]
                )
                .await
        }
        (None, None, None) => {
            client
                .query_opt(
                    "UPDATE images SET place = NULL, location = NULL WHERE user_id = $1 AND hash = $2 AND deleted_at IS NULL RETURNING place, ST_Y(location::geometry), ST_X(location::geometry)",
                    &[&user_uuid, &hash]
                )
                .await
        }
        _ => unreachable!(),
    }
    .map_err(|e| {
        error!("Failed to update image place/location in database: {}", e);
        actix_web::error::ErrorInternalServerError("Database error")
    })?;

    let (persisted_place, persisted_lat, persisted_lon) = match updated_row {
        Some(r) => (
            r.get::<_, Option<String>>(0),
            r.get::<_, Option<f64>>(1),
            r.get::<_, Option<f64>>(2),
        ),
        None => {
            return Ok(HttpResponse::NotFound().json(serde_json::json!({
                "status": "error",
                "message": "Image not found"
            })));
        }
    };

    info!(
        "Updated place for image {} to {:?} (coords: {:?}, {:?})",
        hash, persisted_place, persisted_lat, persisted_lon
    );
    Ok(HttpResponse::Ok().json(UpdatePlaceResponse {
        status: "success".to_string(),
        place: persisted_place,
        latitude: persisted_lat,
        longitude: persisted_lon,
    }))
}

#[derive(Serialize, ToSchema)]
#[schema(example = json!({
    "device_ids": ["device-123", "device-456"]
}))]
pub struct DeviceIdsResponse {
    pub device_ids: Vec<String>,
}

#[utoipa::path(
    get,
    path = "/api/device_ids",
    responses(
        (status = 200, description = "List of device IDs", body = DeviceIdsResponse),
        (status = 401, description = "Unauthorized"),
        (status = 500, description = "Internal server error")
    )
)]
#[get("/device_ids")]
pub async fn get_device_ids(
    req: HttpRequest,
    pool: web::Data<MainDbPool>,
    config: web::Data<Config>
) -> Result<HttpResponse, actix_web::Error> {
    let claims = match utils::authenticate_request(&req, "get_device_ids", config.get_api_key()).await {
        Ok(claims) => claims,
        Err(response) => return Ok(response),
    };

    let client = utils::get_db_client(&pool.0).await?;
    let user_uuid = utils::parse_user_uuid(&claims.user_id)?;
    // Build queries: always filter by user_id
    let mut device_set = HashSet::new();

    for table in &["images", "videos"] {
        crate::utils::validate_table_name(table).map_err(actix_web::error::ErrorBadRequest)?;
        let query = format!("SELECT DISTINCT deviceid FROM {} WHERE user_id = $1 AND deviceid IS NOT NULL AND deleted_at IS NULL", table);
        let params = vec![&user_uuid as &(dyn tokio_postgres::types::ToSql + Sync)];

        let rows = client.query(&query, &params).await.map_err(|e| {
            error!("Failed to query {} device IDs: {}", table, e);
            actix_web::error::ErrorInternalServerError("Failed to retrieve device IDs")
        })?;

        for row in rows {
            let device_id: String = row.get(0);
            device_set.insert(device_id);
        }
    }

    let mut sorted_ids: Vec<String> = device_set.into_iter().collect();
    sorted_ids.sort();

    info!("Returning {} device IDs for user role: {}", sorted_ids.len(), claims.role);
    Ok(HttpResponse::Ok().json(DeviceIdsResponse { device_ids: sorted_ids }))
}

#[derive(Serialize, ToSchema)]
#[schema(example = json!({
    "hash": "somehash",
    "name": "IMG_20231222_101010.jpg",
    "created_at": "2025-01-01T12:00:00Z",
    "place": "Paris, France"
}))]
pub struct RandomImageResponse {
    pub hash: String,
    pub name: String,
    pub created_at: String,
    pub place: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub orientation: Option<i16>,
}

#[derive(Deserialize, ToSchema, IntoParams)]
pub struct RandomImageQuery {
    #[serde(default)]
    pub starred_only: bool,
    /// Comma-separated label IDs to filter by (OR semantics)
    #[serde(default)]
    pub label_ids: Option<String>,
}

#[utoipa::path(
    get,
    path = "/image/random",
    params(RandomImageQuery),
    responses(
        (status = 200, description = "Random image found", body = RandomImageResponse),
        (status = 401, description = "Unauthorized"),
        (status = 404, description = "No images found"),
        (status = 500, description = "Internal server error")
    )
)]
#[get("/image/random")]
pub async fn get_random_image(
    req: HttpRequest,
    query: web::Query<RandomImageQuery>,
    pool: web::Data<MainDbPool>,
    config: web::Data<Config>
) -> Result<HttpResponse, actix_web::Error> {
    let claims = match utils::authenticate_request(&req, "get_random_image", config.get_api_key()).await {
        Ok(claims) => claims,
        Err(response) => return Ok(response),
    };

    let user_uuid = utils::parse_user_uuid(&claims.user_id)?;
    let client = utils::get_db_client(&pool.0).await?;

    let label_ids_vec: Vec<i32> = query.label_ids.as_deref()
        .unwrap_or("")
        .split(',')
        .filter_map(|s| s.trim().parse::<i32>().ok())
        .collect();

    let mut from_clause = String::from("FROM images i");
    let mut conditions = vec![
        "i.deleted_at IS NULL".to_string(),
        "(i.sharpness_score IS NULL OR i.sharpness_score > 0)".to_string(),
        "lower(i.ext) != 'svg'".to_string(),
    ];
    let mut params: Vec<&(dyn tokio_postgres::types::ToSql + Sync)> = Vec::new();

    if query.starred_only {
        from_clause.push_str(" INNER JOIN starred_images s ON i.hash = s.hash AND s.user_id = $1");
        params.push(&user_uuid as &(dyn tokio_postgres::types::ToSql + Sync));
    }

    if !label_ids_vec.is_empty() {
        conditions.push(format!(
            "EXISTS (SELECT 1 FROM image_labels il WHERE il.image_hash = i.hash AND il.image_user_id = i.user_id AND il.label_id = ANY(${}))",
            params.len() + 1
        ));
        params.push(&label_ids_vec as &(dyn tokio_postgres::types::ToSql + Sync));
    }

    conditions.push(format!("i.user_id = ${}", params.len() + 1));
    params.push(&user_uuid as &(dyn tokio_postgres::types::ToSql + Sync));

    let row = if !query.starred_only && label_ids_vec.is_empty() {
        // Fast O(log N) path via images_pkey (user_id, hash) B-tree seek:
        // image hashes are uniformly distributed 64-char hex digests, so seeking
        // from a random 256-bit hex pivot avoids full-table COUNT(*) + OFFSET scans.
        // Randomizing seek direction (ASC/DESC) avoids directional gap bias and also
        // distributes across non-hex hashes (e.g. test fixtures).
        let (a, b, c, d, forward): (u64, u64, u64, u64, bool) = {
            let mut rng = rand::rng();
            (
                rand::Rng::random(&mut rng),
                rand::Rng::random(&mut rng),
                rand::Rng::random(&mut rng),
                rand::Rng::random(&mut rng),
                rand::Rng::random_bool(&mut rng, 0.5),
            )
        };
        let pivot = format!("{:016x}{:016x}{:016x}{:016x}", a, b, c, d);
        let (cmp, dir) = if forward { (">=", "ASC") } else { ("<=", "DESC") };
        let base_where = conditions.join(" AND ");
        let seek_sql = format!(
            "SELECT i.hash, i.name, i.created_at, i.place, i.orientation {} WHERE {} AND i.hash {} $2 ORDER BY i.hash {} LIMIT 1",
            from_clause, base_where, cmp, dir
        );
        let first = client
            .query_opt(&seek_sql, &[&user_uuid, &pivot])
            .await
            .map_err(|e| {
                error!("Failed to fetch random image: {}", e);
                actix_web::error::ErrorInternalServerError("Database error")
            })?;
        match first {
            Some(r) => Some(r),
            None => {
                // Wrap around past the min/max hash
                let wrap_sql = format!(
                    "SELECT i.hash, i.name, i.created_at, i.place, i.orientation {} WHERE {} ORDER BY i.hash {} LIMIT 1",
                    from_clause, base_where, dir
                );
                client
                    .query_opt(&wrap_sql, &[&user_uuid])
                    .await
                    .map_err(|e| {
                        error!("Failed to fetch random image (wrap): {}", e);
                        actix_web::error::ErrorInternalServerError("Database error")
                    })?
            }
        }
    } else {
        let where_clause = format!("WHERE {}", conditions.join(" AND "));
        let count_sql = format!("SELECT COUNT(*) {} {}", from_clause, where_clause);
        let total: i64 = client
            .query_one(&count_sql, &params)
            .await
            .map_err(|e| {
                error!("Failed to count random images: {}", e);
                actix_web::error::ErrorInternalServerError("Database error")
            })?
            .get(0);

        if total <= 0 {
            return Ok(HttpResponse::NotFound().json(serde_json::json!({"error": "No images found"})));
        }

        let offset = rand::Rng::random_range(&mut rand::rng(), 0..total);
        let offset_idx = params.len() + 1;
        let select_sql = format!(
            "SELECT i.hash, i.name, i.created_at, i.place, i.orientation {} {} OFFSET ${} LIMIT 1",
            from_clause, where_clause, offset_idx
        );
        params.push(&offset as &(dyn tokio_postgres::types::ToSql + Sync));

        client.query_opt(&select_sql, &params).await.map_err(|e| {
            error!("Failed to fetch random image: {}", e);
            actix_web::error::ErrorInternalServerError("Database error")
        })?
    };

    match row {
        Some(row) => {
            let hash: String = row.get(0);
            let name: String = row.get(1);
            let created_at: chrono::DateTime<chrono::Utc> = row.get(2);
            let place: Option<String> = row.get(3);
            let orientation: Option<i16> = row.get(4);

            Ok(HttpResponse::Ok().json(RandomImageResponse {
                hash,
                name,
                created_at: created_at.to_rfc3339(),
                place,
                orientation,
            }))
        }
        None => Ok(HttpResponse::NotFound().json(serde_json::json!({"error": "No images found"}))),
    }
}

#[derive(Serialize, ToSchema)]
pub struct TrashItem {
    pub hash: String,
    pub name: String,
    pub created_at: String,
    pub ext: String,
    #[serde(rename = "type")]
    pub media_kind: String,
    pub deviceid: Option<String>,
    pub deleted_at: String,
    pub media_type: String,
}

#[utoipa::path(
    get,
    path = "/trash",
    responses(
        (status = 200, description = "List of deleted media"),
        (status = 401, description = "Unauthorized"),
        (status = 500, description = "Internal server error")
    )
)]
#[get("/trash")]
pub async fn get_trash(
    req: HttpRequest,
    pool: web::Data<MainDbPool>,
    config: web::Data<Config>,
) -> Result<HttpResponse, actix_web::Error> {
    let claims = match utils::authenticate_request(&req, "get_trash", config.get_api_key()).await {
        Ok(claims) => claims,
        Err(response) => return Ok(response),
    };

    let user_uuid = utils::parse_user_uuid(&claims.user_id)?;
    let client = utils::get_db_client(&pool.0).await?;

    let rows = client
        .query(
            "SELECT hash, name, created_at, ext, COALESCE(type, ''), deviceid, deleted_at, 'image' as media_type \
             FROM images WHERE user_id = $1 AND deleted_at IS NOT NULL \
             UNION ALL \
             SELECT hash, name, created_at, ext, COALESCE(type, ''), deviceid, deleted_at, 'video' as media_type \
             FROM videos WHERE user_id = $1 AND deleted_at IS NOT NULL \
             ORDER BY deleted_at DESC \
             LIMIT 200",
            &[&user_uuid]
        ).await
        .map_err(|e| {
            error!("Failed to query trash: {}", e);
            actix_web::error::ErrorInternalServerError("Database error")
        })?;

    let items: Vec<TrashItem> = rows.iter().map(|row| TrashItem {
        hash: row.get(0),
        name: row.get(1),
        created_at: row.get::<_, chrono::DateTime<chrono::Utc>>(2).to_rfc3339(),
        ext: row.get(3),
        media_kind: row.get(4),
        deviceid: row.get(5),
        deleted_at: row.get::<_, chrono::DateTime<chrono::Utc>>(6).to_rfc3339(),
        media_type: row.get(7),
    }).collect();

    info!("Returning {} trash items", items.len());
    Ok(HttpResponse::Ok().json(items))
}

/// Recalculate `face_count` and keep `representative_face_id` pointing at a live image
/// for any persons appearing in `(user_id, hash)` after soft-delete or restore.
async fn refresh_person_face_counts_for_image(
    client: &(impl deadpool_postgres::GenericClient + Sync),
    hash: &str,
    user_id: &uuid::Uuid,
) {
    let sql = "
        WITH affected_persons AS (
            SELECT DISTINCT person_id
            FROM faces
            WHERE image_user_id = $1 AND image_hash = $2 AND person_id IS NOT NULL
        )
        UPDATE persons p
        SET
            face_count = COALESCE((
                SELECT COUNT(*)::int
                FROM faces f
                JOIN images i ON i.user_id = f.image_user_id AND i.hash = f.image_hash
                WHERE f.person_id = p.id
                  AND f.user_id = p.user_id
                  AND i.deleted_at IS NULL
            ), 0),
            representative_face_id = (
                SELECT f2.id
                FROM faces f2
                JOIN images i2 ON i2.user_id = f2.image_user_id AND i2.hash = f2.image_hash
                WHERE f2.person_id = p.id
                  AND f2.user_id = p.user_id
                  AND i2.deleted_at IS NULL
                ORDER BY COALESCE(f2.id = p.representative_face_id, FALSE) DESC, f2.confidence DESC
                LIMIT 1
            ),
            updated_at = NOW()
        FROM affected_persons ap
        WHERE p.id = ap.person_id AND p.user_id = $1
    ";
    if let Err(e) = client.execute(sql, &[user_id, &hash]).await {
        warn!("Failed to refresh person face counts for image {}: {}", hash, e);
    }
}

/// Shared implementation for soft-restoring images or videos.
async fn soft_restore_media(
    pool: &deadpool_postgres::Pool,
    table: &str,
    hash: &str,
    user_id: &uuid::Uuid,
) -> Result<HttpResponse, actix_web::Error> {
    crate::utils::validate_table_name(table).map_err(actix_web::error::ErrorBadRequest)?;
    let client = utils::get_db_client(pool).await?;

    let query = if table == "images" {
        "UPDATE images SET deleted_at = NULL, duplicates_checked_at = NULL WHERE hash = $1 AND user_id = $2 AND deleted_at IS NOT NULL"
    } else {
        "UPDATE videos SET deleted_at = NULL WHERE hash = $1 AND user_id = $2 AND deleted_at IS NOT NULL"
    };

    let result = client
        .execute(query, &[&hash, user_id])
        .await
        .map_err(|e| {
            error!("Failed to restore {}: {}", table, e);
            actix_web::error::ErrorInternalServerError("Database error")
        })?;

    if result == 0 {
        let media_type = table.trim_end_matches('s');
        return Ok(HttpResponse::NotFound().json(serde_json::json!({
            "status": "error",
            "message": format!("{} not found or not deleted.", media_type.chars().next().unwrap().to_uppercase().to_string() + &media_type[1..])
        })));
    }

    if table == "images" {
        refresh_person_face_counts_for_image(&client, hash, user_id).await;
    }

    info!("{} restored: {}", table, hash);
    Ok(HttpResponse::Ok().json(serde_json::json!({"status": "success", "hash": hash})))
}

#[utoipa::path(
    post,
    path = "/image/{image_hash}/restore",
    responses(
        (status = 200, description = "Image restored"),
        (status = 401, description = "Unauthorized"),
        (status = 404, description = "Image not found or not deleted"),
        (status = 500, description = "Internal server error")
    )
)]
#[post("/image/{image_hash}/restore")]
pub async fn restore_image(
    req: HttpRequest,
    path: web::Path<String>,
    pool: web::Data<MainDbPool>,
    config: web::Data<Config>,
) -> Result<HttpResponse, actix_web::Error> {
    let claims = match utils::authenticate_request(&req, "restore_image", config.get_api_key()).await {
        Ok(claims) => claims,
        Err(response) => return Ok(response),
    };

    let user_uuid = utils::parse_user_uuid(&claims.user_id)?;
    let hash = path.into_inner();
    soft_restore_media(&pool.0, "images", &hash, &user_uuid).await
}

#[utoipa::path(
    post,
    path = "/video/{video_hash}/restore",
    responses(
        (status = 200, description = "Video restored"),
        (status = 401, description = "Unauthorized"),
        (status = 404, description = "Video not found or not deleted"),
        (status = 500, description = "Internal server error")
    )
)]
#[post("/video/{video_hash}/restore")]
pub async fn restore_video(
    req: HttpRequest,
    path: web::Path<String>,
    pool: web::Data<MainDbPool>,
    config: web::Data<Config>,
) -> Result<HttpResponse, actix_web::Error> {
    let claims = match utils::authenticate_request(&req, "restore_video", config.get_api_key()).await {
        Ok(claims) => claims,
        Err(response) => return Ok(response),
    };

    let user_uuid = utils::parse_user_uuid(&claims.user_id)?;
    let hash = path.into_inner();
    soft_restore_media(&pool.0, "videos", &hash, &user_uuid).await
}

/// Shared implementation for soft-deleting images or videos.
async fn soft_delete_media(
    pool: &deadpool_postgres::Pool,
    table: &str,
    hash: &str,
    user_id: &uuid::Uuid,
) -> Result<HttpResponse, actix_web::Error> {
    crate::utils::validate_table_name(table).map_err(actix_web::error::ErrorBadRequest)?;
    let client = utils::get_db_client(pool).await?;

    let result = client
        .execute(
            &format!("UPDATE {} SET deleted_at = NOW() WHERE hash = $1 AND user_id = $2 AND deleted_at IS NULL", table),
            &[&hash, user_id]
        ).await
        .map_err(|e| {
            error!("Failed to soft delete {}: {}", table, e);
            actix_web::error::ErrorInternalServerError("Database error")
        })?;

    if result == 0 {
        let media_type = table.trim_end_matches('s');
        return Ok(HttpResponse::NotFound().json(serde_json::json!({
            "status": "error",
            "message": format!("{} not found or already deleted.", media_type.chars().next().unwrap().to_uppercase().to_string() + &media_type[1..])
        })));
    }

    if table == "images" {
        let _ = client
            .execute(
                "DELETE FROM image_duplicate_pairs WHERE user_id = $1 AND (hash_a = $2 OR hash_b = $2)",
                &[user_id, &hash],
            )
            .await;
        refresh_person_face_counts_for_image(&client, hash, user_id).await;
    }

    info!("{} marked as deleted: {}", table, hash);
    Ok(HttpResponse::Ok().json(serde_json::json!({"status": "success", "hash": hash})))
}

#[utoipa::path(
    post,
    path = "/image/{image_hash}/delete",
    responses(
        (status = 200, description = "Image marked as deleted"),
        (status = 401, description = "Unauthorized"),
        (status = 404, description = "Image not found"),
        (status = 500, description = "Internal server error")
    )
)]
#[post("/image/{image_hash}/delete")]
pub async fn delete_image(
    req: HttpRequest,
    path: web::Path<String>,
    pool: web::Data<MainDbPool>,
    config: web::Data<Config>
) -> Result<HttpResponse, actix_web::Error> {
    let claims = match utils::authenticate_request(&req, "delete_image", config.get_api_key()).await {
        Ok(claims) => claims,
        Err(response) => return Ok(response),
    };

    let user_uuid = utils::parse_user_uuid(&claims.user_id)?;
    let hash = path.into_inner();
    soft_delete_media(&pool.0, "images", &hash, &user_uuid).await
}

#[utoipa::path(
    post,
    path = "/video/{video_hash}/delete",
    responses(
        (status = 200, description = "Video marked as deleted"),
        (status = 401, description = "Unauthorized"),
        (status = 404, description = "Video not found"),
        (status = 500, description = "Internal server error")
    )
)]
#[post("/video/{video_hash}/delete")]
pub async fn delete_video(
    req: HttpRequest,
    path: web::Path<String>,
    pool: web::Data<MainDbPool>,
    config: web::Data<Config>
) -> Result<HttpResponse, actix_web::Error> {
    let claims = match utils::authenticate_request(&req, "delete_video", config.get_api_key()).await {
        Ok(claims) => claims,
        Err(response) => return Ok(response),
    };

    let user_uuid = utils::parse_user_uuid(&claims.user_id)?;
    let hash = path.into_inner();
    soft_delete_media(&pool.0, "videos", &hash, &user_uuid).await
}

// ── Image enhancement ─────────────────────────────────────────────────────────

#[derive(Deserialize, IntoParams)]
pub struct EnhanceQuery {
    /// Enhancement mode: auto (default), exposure, restore, all
    mode: Option<String>,
}

const ENHANCE_MAX_DIM: u32 = 2048;
const ENHANCE_MAX_PIXELS: u64 = 4_000_000;

/// Downscales oversized images to at most 2048px on the longest edge and 4 MP,
/// returning JPEG bytes suitable for AI enhancement (or the original bytes if already
/// a small JPEG).
fn prepare_image_for_enhance(raw_bytes: Vec<u8>) -> Result<Vec<u8>, String> {
    use image::ImageFormat;
    let cursor = std::io::Cursor::new(&raw_bytes);
    if let Ok(reader) = image::io::Reader::new(cursor).with_guessed_format() {
        let fmt = reader.format();
        if let Ok((w, h)) = reader.into_dimensions() {
            let pixels = (w as u64).saturating_mul(h as u64);
            if fmt == Some(ImageFormat::Jpeg)
                && w <= ENHANCE_MAX_DIM
                && h <= ENHANCE_MAX_DIM
                && pixels <= ENHANCE_MAX_PIXELS
            {
                return Ok(raw_bytes);
            }
        }
    }

    let img = image::load_from_memory(&raw_bytes)
        .map_err(|e| format!("Unsupported or corrupt image data: {}", e))?;
    let (w, h) = (img.width(), img.height());
    let pixels = (w as u64).saturating_mul(h as u64);
    let max_dim = w.max(h) as f64;
    let dim_scale = if max_dim > ENHANCE_MAX_DIM as f64 {
        ENHANCE_MAX_DIM as f64 / max_dim
    } else {
        1.0
    };
    let pixel_scale = if pixels > ENHANCE_MAX_PIXELS {
        (ENHANCE_MAX_PIXELS as f64 / pixels as f64).sqrt()
    } else {
        1.0
    };
    let scale = dim_scale.min(pixel_scale);
    let out_img = if scale < 1.0 {
        let new_w = ((w as f64) * scale).round().max(1.0) as u32;
        let new_h = ((h as f64) * scale).round().max(1.0) as u32;
        img.resize(new_w, new_h, image::imageops::FilterType::Lanczos3)
    } else {
        img
    };

    let rgb = out_img.to_rgb8();
    let mut buf = Vec::new();
    let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut buf, 92);
    enc.encode_image(&rgb)
        .map_err(|e| format!("Failed to encode image for enhance: {}", e))?;
    Ok(buf)
}

#[utoipa::path(
    post,
    path = "/image/{hash}/enhance",
    params(EnhanceQuery),
    responses(
        (status = 200, description = "Enhanced JPEG image", content_type = "image/jpeg"),
        (status = 401, description = "Unauthorized"),
        (status = 404, description = "Image not found"),
        (status = 503, description = "AI service unavailable"),
    )
)]
#[post("/image/{hash}/enhance")]
pub async fn enhance_image(
    req: HttpRequest,
    path: web::Path<String>,
    query: web::Query<EnhanceQuery>,
    pool: web::Data<MainDbPool>,
    config: web::Data<Config>,
) -> Result<HttpResponse, actix_web::Error> {
    let claims = match utils::authenticate_request(&req, "enhance_image", config.get_api_key()).await {
        Ok(c) => c,
        Err(r) => return Ok(r),
    };

    let hash = path.into_inner();
    let client = utils::get_db_client(&pool.0).await?;
    let user_uuid = utils::parse_user_uuid(&claims.user_id)?;

    let row = client.query_opt(
        "SELECT ext FROM images WHERE user_id = $1 AND hash = $2 AND deleted_at IS NULL LIMIT 1",
        &[&user_uuid, &hash],
    ).await.map_err(|e| {
        error!("DB error in enhance_image: {}", e);
        actix_web::error::ErrorInternalServerError("Database error")
    })?;

    let ext: String = match row {
        Some(r) => r.get(0),
        None => return Ok(HttpResponse::NotFound().json(
            serde_json::json!({"error": "Image not found"})
        )),
    };

    let image_path = match crate::media_utils::safe_resolve_content_path(
        config.get_images_dir(),
        &hash,
        &ext,
    ) {
        Ok(p) => p,
        Err(e) => {
            error!("Unsafe or missing image path for enhance hash '{}': {}", hash, e);
            return Ok(HttpResponse::NotFound().json(
                serde_json::json!({"error": "Image not found"})
            ));
        }
    };

    let image_data = tokio::fs::read(&image_path).await.map_err(|e| {
        error!("Failed to read image {:?}: {}", image_path, e);
        actix_web::error::ErrorInternalServerError("Failed to read image file")
    })?;

    let prepared_bytes = tokio::task::spawn_blocking(move || prepare_image_for_enhance(image_data))
        .await
        .map_err(|e| {
            error!("Image enhance preparation task panicked: {}", e);
            actix_web::error::ErrorInternalServerError("Image preparation failed")
        })?
        .map_err(|e| {
            warn!("Cannot prepare image {} for enhance: {}", hash, e);
            actix_web::error::ErrorBadRequest(e)
        })?;

    let mode = query.mode.clone().unwrap_or_else(|| "auto".to_string());

    let ai_client = crate::ai_client::AiClient::shared(&config);
    let enhance_resp = ai_client.enhance_image(prepared_bytes, mode).await.map_err(|e| {
        error!("AI service enhance failed: {}", e);
        if crate::ai_client::is_permanent_failure(&e) {
            actix_web::error::ErrorBadRequest("Invalid or unsupported image for enhancement")
        } else {
            actix_web::error::ErrorServiceUnavailable("AI service unavailable")
        }
    })?;

    info!("Enhanced image {}: ops={:?}", hash, enhance_resp.operations);
    Ok(HttpResponse::Ok()
        .content_type("image/jpeg")
        .insert_header(("X-Enhance-Operations", enhance_resp.operations.join(",")))
        .body(enhance_resp.image_data))
}

// ── Save enhanced image to library ───────────────────────────────────────────

const MAX_ENHANCED_JSON_BYTES: usize = 32 * 1024 * 1024;

#[derive(Deserialize, ToSchema)]
pub struct SaveEnhancedRequest {
    /// Base64-encoded JPEG of the enhanced image (from the /enhance endpoint)
    pub image: String,
}

/// Stream a request payload into JSON up to `limit` bytes without a route-shadowing `web::scope("")`.
async fn read_bounded_json_body<T: serde::de::DeserializeOwned>(
    req: &HttpRequest,
    mut payload: web::Payload,
    limit: usize,
) -> Result<T, actix_web::Error> {
    if let Some(len) = req
        .headers()
        .get(actix_web::http::header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<usize>().ok())
    {
        if len > limit {
            return Err(actix_web::error::ErrorPayloadTooLarge("Payload exceeds size limit"));
        }
    }
    let mut buf = web::BytesMut::new();
    while let Some(chunk) = payload.next().await {
        let chunk = chunk.map_err(|e| {
            actix_web::error::ErrorBadRequest(format!("Failed to read request body: {}", e))
        })?;
        if buf.len() + chunk.len() > limit {
            return Err(actix_web::error::ErrorPayloadTooLarge("Payload exceeds size limit"));
        }
        buf.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&buf).map_err(|e| {
        actix_web::error::ErrorBadRequest(format!("Invalid JSON payload: {}", e))
    })
}

#[utoipa::path(
    post,
    path = "/image/{hash}/save-enhanced",
    responses(
        (status = 201, description = "Enhanced image saved to library"),
        (status = 400, description = "Invalid image data"),
        (status = 401, description = "Unauthorized"),
        (status = 404, description = "Original image not found"),
    )
)]
#[post("/image/{hash}/save-enhanced")]
pub async fn save_enhanced_image(
    req: HttpRequest,
    path: web::Path<String>,
    payload: web::Payload,
    pool: web::Data<MainDbPool>,
    geotagging_pool: web::Data<GeotaggingDbPool>,
    config: web::Data<Config>,
) -> Result<HttpResponse, actix_web::Error> {
    let claims = match utils::authenticate_request(&req, "save_enhanced_image", config.get_api_key()).await {
        Ok(c) => c,
        Err(r) => return Ok(r),
    };

    let original_hash = path.into_inner();
    let client = utils::get_db_client(&pool.0).await?;
    let user_uuid = utils::parse_user_uuid(&claims.user_id)?;

    // Fetch the original image name and date so we can preserve them
    let row = client.query_opt(
        "SELECT name, created_at FROM images WHERE user_id = $1 AND hash = $2 AND deleted_at IS NULL LIMIT 1",
        &[&user_uuid, &original_hash],
    ).await.map_err(|e| {
        error!("DB error in save_enhanced_image: {}", e);
        actix_web::error::ErrorInternalServerError("Database error")
    })?;

    let (original_name, original_created_at): (String, chrono::DateTime<chrono::Utc>) = match row {
        Some(r) => (r.get(0), r.get(1)),
        None => return Ok(HttpResponse::NotFound().json(
            serde_json::json!({"error": "Original image not found"})
        )),
    };

    let body: SaveEnhancedRequest = read_bounded_json_body(&req, payload, MAX_ENHANCED_JSON_BYTES).await?;

    // Decode the base64 JPEG sent by the browser
    let image_bytes = general_purpose::STANDARD.decode(&body.image).map_err(|_| {
        actix_web::error::ErrorBadRequest("Invalid base64 image data")
    })?;
    if image_bytes.is_empty() {
        return Err(actix_web::error::ErrorBadRequest("Empty image data"));
    }
    match image::guess_format(&image_bytes) {
        Ok(image::ImageFormat::Jpeg | image::ImageFormat::Png | image::ImageFormat::WebP) => {}
        _ => return Err(actix_web::error::ErrorBadRequest("Unsupported enhanced image format")),
    }

    // Hash the bytes (blake3) — this becomes the new image's identifier
    let new_hash = blake3::hash(&image_bytes).to_hex().to_string();

    // Derive name: strip original extension, append _enhanced.jpg
    let base_stem = Path::new(&original_name)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("enhanced");
    let enhanced_name = format!("{}_enhanced.jpg", base_stem);

    // Write bytes to a temp file for ingest
    let temp_dir = Path::new(config.get_images_dir()).join(".tmp");
    tokio::fs::create_dir_all(&temp_dir).await.map_err(|_| {
        actix_web::error::ErrorInternalServerError("Failed to create temp dir")
    })?;
    let temp_path = temp_dir.join(format!("{}.tmp", uuid::Uuid::new_v4()));
    tokio::fs::write(&temp_path, &image_bytes).await.map_err(|e| {
        error!("Failed to write temp file: {}", e);
        actix_web::error::ErrorInternalServerError("Failed to write temp file")
    })?;

    // Run through the normal ingest pipeline (moves file, inserts DB row, extracts EXIF, geo)
    match ingest::process_image_file(
        &temp_path,
        &enhanced_name,
        &new_hash,
        "web-enhanced",
        &user_uuid,
        &pool,
        &geotagging_pool,
        &config,
        true,                        // move (not copy) the temp file
        Some(original_created_at),   // preserve the original photo's date
    ).await {
        Ok(result) => {
            info!("Saved enhanced image: original={} new={}", original_hash, result.hash);
            Ok(HttpResponse::Created().json(serde_json::json!({
                "status": "success",
                "hash": result.hash,
                "name": result.name,
            })))
        }
        Err(e) => {
            let _ = tokio::fs::remove_file(&temp_path).await;
            error!("Failed to ingest enhanced image: {}", e);
            Ok(HttpResponse::InternalServerError().json(
                serde_json::json!({"error": format!("Failed to save: {}", e)})
            ))
        }
    }
}

#[cfg(test)]
mod orientation_label_tests {
    use super::orientation_label;

    #[test]
    fn labels_basic_orientations() {
        assert_eq!(orientation_label(Some(4000), Some(3000), Some(1)), Some("Landscape".to_string()));
        assert_eq!(orientation_label(Some(3000), Some(4000), Some(1)), Some("Portrait".to_string()));
        assert_eq!(orientation_label(Some(2000), Some(2000), None), Some("Square".to_string()));
    }

    #[test]
    fn swapped_orientation_flips_effective_dimensions() {
        // 4000x3000 sensor rotated 90° (orientation 6) displays as portrait.
        assert_eq!(orientation_label(Some(4000), Some(3000), Some(6)), Some("Portrait".to_string()));
        assert_eq!(orientation_label(Some(3000), Some(4000), Some(8)), Some("Landscape".to_string()));
    }

    #[test]
    fn near_square_within_tolerance_is_square() {
        assert_eq!(orientation_label(Some(1000), Some(970), Some(1)), Some("Square".to_string()));
    }

    #[test]
    fn unknown_or_invalid_inputs_return_none() {
        assert_eq!(orientation_label(None, Some(100), Some(1)), None);
        assert_eq!(orientation_label(Some(0), Some(0), Some(1)), None);
        assert_eq!(orientation_label(Some(-5), Some(10), Some(1)), None);
    }
}

#[cfg(test)]
mod resolution_label_tests {
    use super::{orientation_label, resolution_label};

    #[test]
    fn resolution_reflects_displayed_dimensions() {
        // 384x256 sensor rotated 90° CW (6) displays as 256x384 portrait.
        assert_eq!(resolution_label(Some(384), Some(256), Some(6)), Some("256 × 384".to_string()));
        assert_eq!(orientation_label(Some(384), Some(256), Some(6)), Some("Portrait".to_string()));
        // Unrotated stays as stored.
        assert_eq!(resolution_label(Some(4000), Some(3000), Some(1)), Some("4000 × 3000".to_string()));
    }

    #[test]
    fn resolution_none_without_dimensions() {
        assert_eq!(resolution_label(None, None, None), None);
    }
}

#[cfg(test)]
mod render_display_jpeg_tests {
    use super::render_display_jpeg;
    use image::ImageEncoder;

    fn make_jpeg(w: u32, h: u32) -> Vec<u8> {
        let img = image::RgbImage::from_pixel(w, h, image::Rgb([30, 120, 220]));
        let mut buf = Vec::new();
        image::codecs::jpeg::JpegEncoder::new(&mut buf)
            .write_image(img.as_raw(), w, h, image::ColorType::Rgb8)
            .expect("encode jpeg");
        buf
    }

    #[test]
    fn render_display_jpeg_downscales_and_bakes_orientation() {
        let src = make_jpeg(800, 400);
        let out = render_display_jpeg(&src, Some(6), 300).expect("render ok");
        let decoded = image::load_from_memory(&out).expect("decode output jpeg");
        assert_eq!((decoded.width(), decoded.height()), (150, 300));
        assert!(
            crate::media_utils::read_exif_orientation_from_bytes(&out).is_none_or(|o| o == 1),
            "baked JPEG must not carry a rotating EXIF orientation"
        );
    }

    #[test]
    fn render_display_jpeg_does_not_upscale_small_jpeg() {
        let src = make_jpeg(200, 100);
        let out = render_display_jpeg(&src, Some(1), 1920).expect("render ok");
        assert_eq!(out, src, "upright small JPEG should take zero-reencode fast path");
    }

    #[test]
    fn render_display_jpeg_handles_rgba_png() {
        let img = image::RgbaImage::from_pixel(400, 200, image::Rgba([20, 180, 90, 255]));
        let mut src = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgba8(img)
            .write_to(&mut src, image::ImageOutputFormat::Png)
            .expect("encode png");
        let out = render_display_jpeg(&src.into_inner(), Some(8), 256).expect("render ok");
        let decoded = image::load_from_memory(&out).expect("decode output jpeg");
        assert_eq!((decoded.width(), decoded.height()), (128, 256));
    }
}

#[cfg(test)]
mod bounded_json_tests {
    use super::{read_bounded_json_body, SaveEnhancedRequest};
    use actix_web::{http::StatusCode, test, web, App, HttpRequest, HttpResponse};

    async fn echo_json(req: HttpRequest, payload: web::Payload) -> Result<HttpResponse, actix_web::Error> {
        let parsed: SaveEnhancedRequest = read_bounded_json_body(&req, payload, 128 * 1024).await?;
        Ok(HttpResponse::Ok().json(serde_json::json!({ "len": parsed.image.len() })))
    }

    #[actix_web::test]
    async fn accepts_large_json_above_default_32kb_and_rejects_over_limit() {
        let app = test::init_service(App::new().route("/json", web::post().to(echo_json))).await;

        let big = serde_json::json!({ "image": "A".repeat(64 * 1024) }).to_string();
        let req = test::TestRequest::post()
            .uri("/json")
            .insert_header(("Content-Type", "application/json"))
            .set_payload(big)
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), StatusCode::OK);
        let body: serde_json::Value = test::read_body_json(resp).await;
        assert_eq!(body["len"], 64 * 1024);

        let too_big = serde_json::json!({ "image": "A".repeat(130 * 1024) }).to_string();
        let req2 = test::TestRequest::post()
            .uri("/json")
            .insert_header(("Content-Type", "application/json"))
            .set_payload(too_big)
            .to_request();
        let resp2 = test::call_service(&app, req2).await;
        assert_eq!(resp2.status(), StatusCode::PAYLOAD_TOO_LARGE);
    }
}
