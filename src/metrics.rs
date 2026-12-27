// Custom business metrics for the Reminisce application
//
// This module defines Prometheus metrics for tracking application-specific
// events and behaviors beyond standard HTTP metrics.
use prometheus::{
    IntCounter, IntGauge, Gauge, Histogram,
    HistogramOpts, register_gauge, register_int_counter,
    register_int_gauge, register_histogram,
};
use std::sync::LazyLock as Lazy;

// ============================================================================
// User Metrics
// ============================================================================

/// Total number of user registrations
pub static USER_REGISTRATIONS_TOTAL: Lazy<IntCounter> = Lazy::new(|| {
    register_int_counter!(
        "user_registrations_total",
        "Total number of user registrations"
    ).expect("Failed to register user_registrations_total metric")
});

/// Total number of user logins
pub static USER_LOGINS_TOTAL: Lazy<IntCounter> = Lazy::new(|| {
    register_int_counter!(
        "user_logins_total",
        "Total number of successful user logins"
    ).expect("Failed to register user_logins_total metric")
});

/// Total number of failed login attempts
pub static USER_LOGIN_FAILURES_TOTAL: Lazy<IntCounter> = Lazy::new(|| {
    register_int_counter!(
        "user_login_failures_total",
        "Total number of failed login attempts"
    ).expect("Failed to register user_login_failures_total metric")
});

// ============================================================================
// Memory/Content Metrics
// ============================================================================

// ============================================================================
// Database Metrics
// ============================================================================

/// Database query duration histogram
pub static DB_QUERY_DURATION: Lazy<Histogram> = Lazy::new(|| {
    register_histogram!(
        HistogramOpts::new(
            "db_query_duration_seconds",
            "Database query execution time in seconds"
        )
        .buckets(vec![0.001, 0.005, 0.01, 0.025, 0.05, 0.1, 0.25, 0.5, 1.0, 2.5, 5.0])
    ).expect("Failed to register db_query_duration_seconds metric")
});

/// Total number of database connection errors
/// Total number of slow queries (>100ms)
pub static SLOW_QUERIES_TOTAL: Lazy<IntCounter> = Lazy::new(|| {
    register_int_counter!(
        "slow_queries_total",
        "Total number of slow database queries (>100ms)"
    ).expect("Failed to register slow_queries_total metric")
});

// ============================================================================
// P2P/Network Metrics
// ============================================================================

// ============================================================================
// File/Upload Metrics
// ============================================================================

/// Total number of file uploads
pub static FILE_UPLOADS_TOTAL: Lazy<IntCounter> = Lazy::new(|| {
    register_int_counter!(
        "file_uploads_total",
        "Total number of file uploads"
    ).expect("Failed to register file_uploads_total metric")
});

/// Total bytes uploaded
pub static BYTES_UPLOADED_TOTAL: Lazy<IntCounter> = Lazy::new(|| {
    register_int_counter!(
        "bytes_uploaded_total",
        "Total number of bytes uploaded"
    ).expect("Failed to register bytes_uploaded_total metric")
});

// ============================================================================
// DB Pool Metrics
// ============================================================================

pub static DB_POOL_SIZE: Lazy<IntGauge> = Lazy::new(|| {
    register_int_gauge!(
        "db_pool_size",
        "Current total number of connections in the pool"
    ).expect("Failed to register db_pool_size")
});

pub static DB_POOL_AVAILABLE: Lazy<IntGauge> = Lazy::new(|| {
    register_int_gauge!(
        "db_pool_available",
        "Number of available connections in the pool"
    ).expect("Failed to register db_pool_available")
});

pub static DB_POOL_ACTIVE: Lazy<IntGauge> = Lazy::new(|| {
    register_int_gauge!(
        "db_pool_active",
        "Number of active (in-use) connections in the pool"
    ).expect("Failed to register db_pool_active")
});

pub static DB_POOL_MAX_SIZE: Lazy<IntGauge> = Lazy::new(|| {
    register_int_gauge!(
        "db_pool_max_size",
        "Configured maximum size of the pool"
    ).expect("Failed to register db_pool_max_size")
});

pub static DB_POOL_UTILIZATION: Lazy<IntGauge> = Lazy::new(|| {
    register_int_gauge!(
        "db_pool_utilization_percent",
        "Percentage of pool currently in use"
    ).expect("Failed to register db_pool_utilization_percent")
});

// ============================================================================
// Error Metrics
// ============================================================================

/// Total number of application errors by type
pub static APPLICATION_ERRORS_TOTAL: Lazy<IntCounter> = Lazy::new(|| {
    register_int_counter!(
        "application_errors_total",
        "Total number of application errors"
    ).expect("Failed to register application_errors_total metric")
});

// ============================================================================
// Processing Pipeline Metrics
// ============================================================================

/// Total number of images in the library
pub static TOTAL_IMAGES: Lazy<IntGauge> = Lazy::new(|| {
    register_int_gauge!(
        "total_images",
        "Total number of images in the library"
    ).expect("Failed to register total_images metric")
});

/// Number of media items (images + videos) that have a thumbnail stored.
pub static THUMBNAIL_COUNT: Lazy<IntGauge> = Lazy::new(|| {
    register_int_gauge!(
        "thumbnail_count",
        "Number of media items that have a thumbnail"
    ).expect("Failed to register thumbnail_count metric")
});

/// Fraction (0..1) of media items that have a thumbnail.
pub static THUMBNAIL_COVERAGE: Lazy<Gauge> = Lazy::new(|| {
    register_gauge!(
        "thumbnail_coverage_ratio",
        "Fraction of media items that have a thumbnail (0..1)"
    ).expect("Failed to register thumbnail_coverage_ratio metric")
});

/// Total number of images with embeddings
pub static IMAGES_WITH_EMBEDDING: Lazy<IntGauge> = Lazy::new(|| {
    register_int_gauge!(
        "images_with_embedding",
        "Total number of images with embeddings generated"
    ).expect("Failed to register images_with_embedding metric")
});

/// Total number of images with descriptions
pub static IMAGES_WITH_DESCRIPTION: Lazy<IntGauge> = Lazy::new(|| {
    register_int_gauge!(
        "images_with_description",
        "Total number of images with descriptions generated"
    ).expect("Failed to register images_with_description metric")
});

/// Total number of images that have been processed for faces
pub static IMAGES_FACE_PROCESSED: Lazy<IntGauge> = Lazy::new(|| {
    register_int_gauge!(
        "images_face_processed",
        "Total number of images processed for face detection"
    ).expect("Failed to register images_face_processed metric")
});

/// File verification duration histogram
pub static VERIFICATION_DURATION: Lazy<Histogram> = Lazy::new(|| {
    register_histogram!(
        HistogramOpts::new(
            "verification_duration_seconds",
            "File verification (BLAKE3 hash) duration in seconds"
        )
        .buckets(vec![0.1, 0.5, 1.0, 2.5, 5.0, 10.0, 30.0, 60.0, 120.0])
    ).expect("Failed to register verification_duration_seconds metric")
});

/// Total successful verifications
pub static VERIFICATION_SUCCESS_TOTAL: Lazy<IntCounter> = Lazy::new(|| {
    register_int_counter!(
        "verification_success_total",
        "Total number of successful file verifications"
    ).expect("Failed to register verification_success_total metric")
});

/// Total failed verifications
pub static VERIFICATION_FAILURES_TOTAL: Lazy<IntCounter> = Lazy::new(|| {
    register_int_counter!(
        "verification_failures_total",
        "Total number of failed file verifications"
    ).expect("Failed to register verification_failures_total metric")
});

/// AI description generation duration histogram
pub static AI_DESCRIPTION_DURATION: Lazy<Histogram> = Lazy::new(|| {
    register_histogram!(
        HistogramOpts::new(
            "ai_description_duration_seconds",
            "AI description generation duration in seconds"
        )
        .buckets(vec![0.5, 1.0, 2.5, 5.0, 10.0, 30.0, 60.0, 120.0, 300.0])
    ).expect("Failed to register ai_description_duration_seconds metric")
});

/// Total successful AI descriptions
pub static AI_DESCRIPTION_SUCCESS_TOTAL: Lazy<IntCounter> = Lazy::new(|| {
    register_int_counter!(
        "ai_description_success_total",
        "Total number of successful AI description generations"
    ).expect("Failed to register ai_description_success_total metric")
});

/// Total failed AI descriptions
pub static AI_DESCRIPTION_FAILURES_TOTAL: Lazy<IntCounter> = Lazy::new(|| {
    register_int_counter!(
        "ai_description_failures_total",
        "Total number of failed AI description generations"
    ).expect("Failed to register ai_description_failures_total metric")
});

/// Embedding generation duration histogram
pub static EMBEDDING_DURATION: Lazy<Histogram> = Lazy::new(|| {
    register_histogram!(
        HistogramOpts::new(
            "embedding_duration_seconds",
            "Image embedding generation duration in seconds"
        )
        .buckets(vec![0.1, 0.25, 0.5, 1.0, 2.5, 5.0, 10.0, 30.0, 60.0])
    ).expect("Failed to register embedding_duration_seconds metric")
});

/// Total successful embeddings
pub static EMBEDDING_SUCCESS_TOTAL: Lazy<IntCounter> = Lazy::new(|| {
    register_int_counter!(
        "embedding_success_total",
        "Total number of successful embedding generations"
    ).expect("Failed to register embedding_success_total metric")
});

/// Total failed embeddings
pub static EMBEDDING_FAILURES_TOTAL: Lazy<IntCounter> = Lazy::new(|| {
    register_int_counter!(
        "embedding_failures_total",
        "Total number of failed embedding generations"
    ).expect("Failed to register embedding_failures_total metric")
});

/// Face detection duration histogram
pub static FACE_DETECTION_DURATION: Lazy<Histogram> = Lazy::new(|| {
    register_histogram!(
        HistogramOpts::new(
            "face_detection_duration_seconds",
            "Face detection duration in seconds"
        )
        .buckets(vec![0.1, 0.25, 0.5, 1.0, 2.5, 5.0, 10.0, 30.0, 60.0])
    ).expect("Failed to register face_detection_duration_seconds metric")
});

/// Total successful face detections
pub static FACE_DETECTION_SUCCESS_TOTAL: Lazy<IntCounter> = Lazy::new(|| {
    register_int_counter!(
        "face_detection_success_total",
        "Total number of successful face detection runs"
    ).expect("Failed to register face_detection_success_total metric")
});

/// Total failed face detections
pub static FACE_DETECTION_FAILURES_TOTAL: Lazy<IntCounter> = Lazy::new(|| {
    register_int_counter!(
        "face_detection_failures_total",
        "Total number of failed face detection runs"
    ).expect("Failed to register face_detection_failures_total metric")
});

/// Total faces detected
pub static FACES_DETECTED_TOTAL: Lazy<IntCounter> = Lazy::new(|| {
    register_int_counter!(
        "faces_detected_total",
        "Total number of faces detected across all images"
    ).expect("Failed to register faces_detected_total metric")
});

/// Face clustering duration histogram
pub static FACE_CLUSTERING_DURATION: Lazy<Histogram> = Lazy::new(|| {
    register_histogram!(
        HistogramOpts::new(
            "face_clustering_duration_seconds",
            "Face clustering duration in seconds"
        )
        .buckets(vec![0.1, 0.5, 1.0, 2.5, 5.0, 10.0, 30.0, 60.0, 120.0])
    ).expect("Failed to register face_clustering_duration_seconds metric")
});

/// Thumbnail generation duration histogram
pub static THUMBNAIL_DURATION: Lazy<Histogram> = Lazy::new(|| {
    register_histogram!(
        HistogramOpts::new(
            "thumbnail_duration_seconds",
            "Thumbnail generation duration in seconds"
        )
        .buckets(vec![0.01, 0.05, 0.1, 0.25, 0.5, 1.0, 2.5, 5.0, 10.0])
    ).expect("Failed to register thumbnail_duration_seconds metric")
});

/// Total successful thumbnail generations
pub static THUMBNAIL_SUCCESS_TOTAL: Lazy<IntCounter> = Lazy::new(|| {
    register_int_counter!(
        "thumbnail_success_total",
        "Total number of successful thumbnail generations"
    ).expect("Failed to register thumbnail_success_total metric")
});

/// Total failed thumbnail generations
pub static THUMBNAIL_FAILURES_TOTAL: Lazy<IntCounter> = Lazy::new(|| {
    register_int_counter!(
        "thumbnail_failures_total",
        "Total number of failed thumbnail generations"
    ).expect("Failed to register thumbnail_failures_total metric")
});

// ============================================================================
// Processing Delay Metrics (End-to-End Latency)
// ============================================================================

/// Thumbnail processing delay (time from upload to thumbnail ready)
pub static THUMBNAIL_PROCESSING_DELAY: Lazy<Histogram> = Lazy::new(|| {
    register_histogram!(
        HistogramOpts::new(
            "thumbnail_processing_delay_seconds",
            "Time from image upload to thumbnail generation completion in seconds"
        )
        .buckets(vec![1.0, 5.0, 10.0, 30.0, 60.0, 120.0, 300.0, 600.0, 1800.0, 3600.0])
    ).expect("Failed to register thumbnail_processing_delay_seconds metric")
});

/// AI description processing delay (time from upload to description ready)
pub static AI_DESCRIPTION_PROCESSING_DELAY: Lazy<Histogram> = Lazy::new(|| {
    register_histogram!(
        HistogramOpts::new(
            "ai_description_processing_delay_seconds",
            "Time from image upload to AI description completion in seconds"
        )
        .buckets(vec![5.0, 10.0, 30.0, 60.0, 120.0, 300.0, 600.0, 1800.0, 3600.0])
    ).expect("Failed to register ai_description_processing_delay_seconds metric")
});

/// Embedding processing delay (time from upload to embedding ready)
pub static EMBEDDING_PROCESSING_DELAY: Lazy<Histogram> = Lazy::new(|| {
    register_histogram!(
        HistogramOpts::new(
            "embedding_processing_delay_seconds",
            "Time from image upload to embedding completion in seconds"
        )
        .buckets(vec![5.0, 10.0, 30.0, 60.0, 120.0, 300.0, 600.0, 1800.0, 3600.0])
    ).expect("Failed to register embedding_processing_delay_seconds metric")
});

/// Face detection processing delay (time from upload to detection ready)
pub static FACE_DETECTION_PROCESSING_DELAY: Lazy<Histogram> = Lazy::new(|| {
    register_histogram!(
        HistogramOpts::new(
            "face_detection_processing_delay_seconds",
            "Time from image upload to face detection completion in seconds"
        )
        .buckets(vec![5.0, 10.0, 30.0, 60.0, 120.0, 300.0, 600.0, 1800.0, 3600.0])
    ).expect("Failed to register face_detection_processing_delay_seconds metric")
});

/// AI orientation detection duration histogram
pub static ORIENTATION_DURATION: Lazy<Histogram> = Lazy::new(|| {
    register_histogram!(
        HistogramOpts::new(
            "orientation_detection_duration_seconds",
            "AI orientation detection duration in seconds"
        )
        .buckets(vec![0.05, 0.1, 0.25, 0.5, 1.0, 2.5, 5.0, 10.0, 30.0])
    ).expect("Failed to register orientation_detection_duration_seconds metric")
});

/// Total successful AI orientation detections
pub static ORIENTATION_SUCCESS_TOTAL: Lazy<IntCounter> = Lazy::new(|| {
    register_int_counter!(
        "orientation_detection_success_total",
        "Total number of successful AI orientation detection runs"
    ).expect("Failed to register orientation_detection_success_total metric")
});

/// Total failed AI orientation detections
pub static ORIENTATION_FAILURES_TOTAL: Lazy<IntCounter> = Lazy::new(|| {
    register_int_counter!(
        "orientation_detection_failures_total",
        "Total number of failed AI orientation detection runs"
    ).expect("Failed to register orientation_detection_failures_total metric")
});

/// Orientation detection processing delay (time from upload to detection ready)
pub static ORIENTATION_PROCESSING_DELAY: Lazy<Histogram> = Lazy::new(|| {
    register_histogram!(
        HistogramOpts::new(
            "orientation_detection_processing_delay_seconds",
            "Time from image upload to AI orientation detection completion in seconds"
        )
        .buckets(vec![5.0, 10.0, 30.0, 60.0, 120.0, 300.0, 600.0, 1800.0, 3600.0])
    ).expect("Failed to register orientation_detection_processing_delay_seconds metric")
});


// ============================================================================
// Duplicate Detection Metrics
// ============================================================================

pub static DUPLICATE_PAIRS_TOTAL: Lazy<IntGauge> = Lazy::new(|| {
    register_int_gauge!(
        "duplicate_pairs_total",
        "Total known duplicate image pairs across all users"
    ).expect("Failed to register duplicate_pairs_total metric")
});

pub static DUPLICATE_CHECKED_IMAGES: Lazy<IntGauge> = Lazy::new(|| {
    register_int_gauge!(
        "duplicate_checked_images",
        "Number of images that have been checked for duplicates"
    ).expect("Failed to register duplicate_checked_images metric")
});

// ============================================================================
// Startup Registration
// ============================================================================

/// Force-register every Lazy metric so they appear in /metrics at 0 from startup.
/// Without this, counters and histograms only appear after their first increment,
/// which causes Grafana dashboards to show "no data" instead of 0.
pub fn init_metrics() {
    Lazy::force(&USER_REGISTRATIONS_TOTAL);
    Lazy::force(&USER_LOGINS_TOTAL);
    Lazy::force(&USER_LOGIN_FAILURES_TOTAL);
    Lazy::force(&DB_QUERY_DURATION);
    Lazy::force(&SLOW_QUERIES_TOTAL);
    Lazy::force(&FILE_UPLOADS_TOTAL);
    Lazy::force(&BYTES_UPLOADED_TOTAL);
    Lazy::force(&APPLICATION_ERRORS_TOTAL);
    Lazy::force(&VERIFICATION_DURATION);
    Lazy::force(&VERIFICATION_SUCCESS_TOTAL);
    Lazy::force(&VERIFICATION_FAILURES_TOTAL);
    Lazy::force(&AI_DESCRIPTION_DURATION);
    Lazy::force(&AI_DESCRIPTION_SUCCESS_TOTAL);
    Lazy::force(&AI_DESCRIPTION_FAILURES_TOTAL);
    Lazy::force(&EMBEDDING_DURATION);
    Lazy::force(&EMBEDDING_SUCCESS_TOTAL);
    Lazy::force(&EMBEDDING_FAILURES_TOTAL);
    Lazy::force(&FACE_DETECTION_DURATION);
    Lazy::force(&FACE_DETECTION_SUCCESS_TOTAL);
    Lazy::force(&FACE_DETECTION_FAILURES_TOTAL);
    Lazy::force(&FACES_DETECTED_TOTAL);
    Lazy::force(&FACE_CLUSTERING_DURATION);
    Lazy::force(&THUMBNAIL_DURATION);
    Lazy::force(&THUMBNAIL_SUCCESS_TOTAL);
    Lazy::force(&THUMBNAIL_COUNT);
    Lazy::force(&THUMBNAIL_COVERAGE);
    Lazy::force(&THUMBNAIL_FAILURES_TOTAL);
    Lazy::force(&THUMBNAIL_PROCESSING_DELAY);
    Lazy::force(&AI_DESCRIPTION_PROCESSING_DELAY);
    Lazy::force(&EMBEDDING_PROCESSING_DELAY);
    Lazy::force(&FACE_DETECTION_PROCESSING_DELAY);
    Lazy::force(&ORIENTATION_DURATION);
    Lazy::force(&ORIENTATION_SUCCESS_TOTAL);
    Lazy::force(&ORIENTATION_FAILURES_TOTAL);
    Lazy::force(&ORIENTATION_PROCESSING_DELAY);
    Lazy::force(&DUPLICATE_PAIRS_TOTAL);
    Lazy::force(&DUPLICATE_CHECKED_IMAGES);
    Lazy::force(&DB_POOL_SIZE);
    Lazy::force(&DB_POOL_AVAILABLE);
    Lazy::force(&DB_POOL_ACTIVE);
    Lazy::force(&DB_POOL_MAX_SIZE);
    Lazy::force(&DB_POOL_UTILIZATION);
    Lazy::force(&TOTAL_IMAGES);
    Lazy::force(&IMAGES_WITH_EMBEDDING);
    Lazy::force(&IMAGES_WITH_DESCRIPTION);
    Lazy::force(&IMAGES_FACE_PROCESSED);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Forcing every metric (via init_metrics) plus a recording call per metric
    /// type covers the static registrations and keeps them usable.
    #[test]
    fn all_metrics_register_and_record() {
        // Lazy::force runs each closure exactly once, so this covers every
        // static registration and is idempotent across repeated runs.
        init_metrics();

        // Touch every metric type so the recording API paths are exercised.
        for i in 1..=3 {
            USER_REGISTRATIONS_TOTAL.inc();
            USER_LOGINS_TOTAL.inc();
            USER_LOGIN_FAILURES_TOTAL.inc();
            SLOW_QUERIES_TOTAL.inc();
            FILE_UPLOADS_TOTAL.inc();
            BYTES_UPLOADED_TOTAL.inc_by(i as u64);
            APPLICATION_ERRORS_TOTAL.inc();
            VERIFICATION_SUCCESS_TOTAL.inc();
            VERIFICATION_FAILURES_TOTAL.inc();
            AI_DESCRIPTION_SUCCESS_TOTAL.inc();
            AI_DESCRIPTION_FAILURES_TOTAL.inc();
            EMBEDDING_SUCCESS_TOTAL.inc();
            EMBEDDING_FAILURES_TOTAL.inc();
            FACE_DETECTION_SUCCESS_TOTAL.inc();
            FACE_DETECTION_FAILURES_TOTAL.inc();
            FACES_DETECTED_TOTAL.inc();
            THUMBNAIL_SUCCESS_TOTAL.inc();
            THUMBNAIL_FAILURES_TOTAL.inc();
            ORIENTATION_SUCCESS_TOTAL.inc();
            ORIENTATION_FAILURES_TOTAL.inc();

            DB_POOL_SIZE.set(i);
            DB_POOL_AVAILABLE.set(i);
            DB_POOL_ACTIVE.set(i);
            DB_POOL_MAX_SIZE.set(i);
            DB_POOL_UTILIZATION.set(i);
            TOTAL_IMAGES.set(i);
            THUMBNAIL_COUNT.set(i);
            THUMBNAIL_COVERAGE.set(0.5);
            IMAGES_WITH_EMBEDDING.set(i);
            IMAGES_WITH_DESCRIPTION.set(i);
            IMAGES_FACE_PROCESSED.set(i);
            DUPLICATE_PAIRS_TOTAL.set(i);
            DUPLICATE_CHECKED_IMAGES.set(i);

            DB_QUERY_DURATION.observe(0.01 * i as f64);
            VERIFICATION_DURATION.observe(1.0);
            AI_DESCRIPTION_DURATION.observe(0.2);
            EMBEDDING_DURATION.observe(0.3);
            FACE_DETECTION_DURATION.observe(0.4);
            FACE_CLUSTERING_DURATION.observe(0.6);
            THUMBNAIL_DURATION.observe(0.05);
            THUMBNAIL_PROCESSING_DELAY.observe(0.1);
            AI_DESCRIPTION_PROCESSING_DELAY.observe(0.1);
            EMBEDDING_PROCESSING_DELAY.observe(0.1);
            FACE_DETECTION_PROCESSING_DELAY.observe(0.1);
            ORIENTATION_DURATION.observe(0.4);
            ORIENTATION_PROCESSING_DELAY.observe(0.1);
        }
    }

}
