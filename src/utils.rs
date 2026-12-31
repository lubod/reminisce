use log::error;

pub use crate::system_utils::{
    HostLoad, LoadLevel, PauseGate, WorkerConcurrencyLimits,
    get_cpu_pressure, get_load_average, get_gpu_load, get_cpu_count,
    adjust_batch_size, calculate_worker_concurrency, calculate_parallel_batch_size,
    run_worker_loop,
};
pub use crate::auth_utils::{parse_user_uuid, ensure_user_exists, authenticate_request};
pub use crate::geo_utils::{extract_gps_coordinates, reverse_geocode};
pub use crate::media_utils::{
    ExistenceCheckResult, get_subdirectory_path, check_if_exists,
    determine_image_type, determine_video_type,
    list_thumbnails, total_thumbnails,
    parse_date_from_image_name, parse_date_from_video_name,
    cleanup_temp_files, cleanup_temp_files_spawn,
};

/// Get a DB client from the pool, returning 500 on failure.
pub async fn get_db_client(pool: &deadpool_postgres::Pool) -> Result<deadpool_postgres::Client, actix_web::Error> {
    pool.get().await.map_err(|e| {
        error!("Failed to get DB client: {}", e);
        actix_web::error::ErrorInternalServerError("Database connection failed")
    })
}

/// Assert that the given table name is one of the strictly whitelisted database tables.
/// This prevents SQL injection patterns when database tables must be dynamically interpolated.
pub fn validate_table_name(table: &str) -> Result<(), &'static str> {
    let allowed = [
        "images", "videos", "starred_images", "starred_videos", 
        "users", "persons", "faces", "image_labels", "video_labels"
    ];
    if !allowed.contains(&table) {
        Err("CRITICAL SECURITY: Invalid database table name dynamic query interpolation attempted")
    } else {
        Ok(())
    }
}

