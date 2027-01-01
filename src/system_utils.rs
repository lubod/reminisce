use log::{error, info};
use std::future::Future;
use std::sync::{Mutex, OnceLock, RwLock};
use std::time::{Duration, Instant};
use sysinfo::{System, SystemExt};
use tokio::time::sleep;

/// Process-wide system snapshot. `System::new_all()` is expensive (processes,
/// disks, networks, CPUs) and only needs to happen once; readers take a short
/// lock and refresh the specific values they read.
fn shared_system() -> &'static RwLock<System> {
    static SYSTEM: OnceLock<RwLock<System>> = OnceLock::new();
    SYSTEM.get_or_init(|| RwLock::new(System::new_all()))
}

pub async fn get_load_average() -> f64 {
    let mut sys = shared_system().write().unwrap_or_else(|e| e.into_inner());
    sys.refresh_cpu();
    sys.load_average().one
}

pub async fn get_gpu_load() -> u32 {
    match tokio::fs::read_to_string("/sys/class/drm/card0/device/gpu_busy_percent").await {
        Ok(s) => s.trim().parse().unwrap_or(0),
        Err(_) => 0,
    }
}

pub fn get_cpu_count() -> usize {
    let sys = shared_system().read().unwrap_or_else(|e| e.into_inner());
    sys.cpus().len()
}

pub fn adjust_batch_size(load_average: f64) -> i64 {
    if load_average > 3.0 {
        0
    } else if load_average > 2.0 {
        1
    } else if load_average > 1.0 {
        2
    } else {
        3
    }
}

/// Share of the last 10 s in which at least one runnable task on the host had to
/// wait for a CPU (`some avg10`, 0-100). `None` when the kernel has no PSI.
///
/// `/proc/pressure` is host-wide even inside a container, like the load average.
pub async fn get_cpu_pressure() -> Option<f64> {
    let text = tokio::fs::read_to_string("/proc/pressure/cpu").await.ok()?;
    parse_cpu_pressure(&text)
}

pub fn parse_cpu_pressure(text: &str) -> Option<f64> {
    text.lines()
        .find(|l| l.starts_with("some "))?
        .split_whitespace()
        .find_map(|f| f.strip_prefix("avg10="))?
        .parse()
        .ok()
}

/// Share of CPU time the host spent working during the next second (0-100).
/// `None` when `/proc/stat` cannot be read.
pub async fn get_cpu_busy() -> Option<f64> {
    let before = tokio::fs::read_to_string("/proc/stat").await.ok()?;
    sleep(Duration::from_secs(1)).await;
    let after = tokio::fs::read_to_string("/proc/stat").await.ok()?;
    cpu_busy_between(&before, &after)
}

/// Compares two readings of `/proc/stat`. Waiting for I/O counts as idle.
pub fn cpu_busy_between(before: &str, after: &str) -> Option<f64> {
    let (idle_before, total_before) = parse_cpu_times(before)?;
    let (idle_after, total_after) = parse_cpu_times(after)?;
    let total = total_after.checked_sub(total_before).filter(|t| *t > 0)?;
    let idle = idle_after.saturating_sub(idle_before).min(total);
    Some(100.0 * (total - idle) as f64 / total as f64)
}

/// Returns (idle, total) ticks of all CPUs together.
fn parse_cpu_times(text: &str) -> Option<(u64, u64)> {
    let fields = text.lines().find_map(|l| l.strip_prefix("cpu "))?;
    // user nice system idle iowait irq softirq steal; guest time is already in user
    let ticks: Vec<u64> =
        fields.split_whitespace().take(8).map(|f| f.parse().ok()).collect::<Option<_>>()?;
    if ticks.len() < 5 {
        return None;
    }
    Some((ticks[3] + ticks[4], ticks.iter().sum()))
}

/// How busy the host is, as far as background workers are concerned.
///
/// CPU pressure decides when it is available: it reports real waiting and settles
/// within seconds. The load average also counts tasks blocked on I/O and stays high
/// for a minute after a burst, so it is only the fallback.
///
/// Pressure also rises when a single process is held back by its own CPU quota on an
/// otherwise idle host, so it only counts while the CPUs are really busy.
#[derive(Debug, Clone, Copy)]
pub struct HostLoad {
    pub cpu_pressure: Option<f64>,
    /// Measured only when the pressure is high enough to matter.
    pub cpu_busy: Option<f64>,
    pub load_average: f64,
    pub cpu_count: usize,
    pub gpu_load: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum LoadLevel {
    Low,
    Moderate,
    High,
    VeryHigh,
    Overloaded,
}

impl HostLoad {
    pub async fn read() -> Self {
        let cpu_pressure = get_cpu_pressure().await;
        let cpu_busy = match cpu_pressure {
            Some(pressure) if pressure > PRESSURE_BOUNDS[0] => get_cpu_busy().await,
            _ => None,
        };
        Self {
            cpu_pressure,
            cpu_busy,
            load_average: get_load_average().await,
            cpu_count: get_cpu_count(),
            gpu_load: get_gpu_load().await,
        }
    }

    pub fn level(&self) -> LoadLevel {
        if self.cpu_pressure.is_some() && self.cpu_busy.is_some_and(|busy| busy < BUSY_MIN) {
            return LoadLevel::Low;
        }
        // (value, lower bounds of Moderate, High, VeryHigh, Overloaded)
        let (value, bounds) = match self.cpu_pressure {
            Some(pressure) => (pressure, PRESSURE_BOUNDS),
            None => (self.load_average / (self.cpu_count as f64).max(1.0), LOAD_BOUNDS),
        };
        match bounds.iter().filter(|b| value > **b).count() {
            0 => LoadLevel::Low,
            1 => LoadLevel::Moderate,
            2 => LoadLevel::High,
            3 => LoadLevel::VeryHigh,
            _ => LoadLevel::Overloaded,
        }
    }
}

impl std::fmt::Display for HostLoad {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if let Some(pressure) = self.cpu_pressure {
            write!(f, "CPU pressure {:.0}%, ", pressure)?;
        }
        if let Some(busy) = self.cpu_busy {
            write!(f, "CPU busy {:.0}%, ", busy)?;
        }
        write!(f, "load {:.1} on {} CPUs, GPU {}%", self.load_average, self.cpu_count, self.gpu_load)
    }
}

// Measured on a 24-thread host: 90 % CPU use settles near 15 % pressure, 120 % demand
// near 24 % and 150 % demand near 44 %.
const PRESSURE_BOUNDS: [f64; 4] = [8.0, 14.0, 20.0, 35.0];
// Below this CPU use there is room for the workers, whatever the pressure says.
const BUSY_MIN: f64 = 75.0;
const LOAD_BOUNDS: [f64; 4] = [0.5, 0.7, 0.9, 1.2];

/// Remembers whether a worker is paused, so that a pause is logged once when it
/// starts and once when it ends, and so that it does not flap around the limit.
pub struct PauseGate {
    worker: &'static str,
    paused_since: Mutex<Option<Instant>>,
}

impl PauseGate {
    pub const fn new(worker: &'static str) -> Self {
        Self { worker, paused_since: Mutex::new(None) }
    }

    /// Returns true while the worker should skip its cycle. A pause starts at
    /// `Overloaded` and ends once the level drops below `VeryHigh`.
    pub fn should_pause(&self, load: &HostLoad) -> bool {
        let mut since = self.paused_since.lock().unwrap_or_else(|e| e.into_inner());
        let level = load.level();
        match *since {
            None if level == LoadLevel::Overloaded => {
                info!("{} paused, the host is overloaded ({})", self.worker, load);
                *since = Some(Instant::now());
            }
            Some(start) if level < LoadLevel::VeryHigh => {
                info!("{} resumed after {} s ({})", self.worker, start.elapsed().as_secs(), load);
                *since = None;
            }
            _ => {}
        }
        since.is_some()
    }
}

/// Weighted concurrency limits for all worker types.
/// Priority order: verification > embedding > face_detection > description
#[derive(Debug, Clone, Copy)]
pub struct WorkerConcurrencyLimits {
    pub verification: usize,
    pub embedding: usize,
    pub face_detection: usize,
    pub description: usize,
    pub gpu_overloaded: bool,
}

/// Calculate weighted concurrency limits based on host load, GPU load and CPU count.
/// Whether to work at all is decided by [`PauseGate`].
pub fn calculate_worker_concurrency(load: &HostLoad) -> WorkerConcurrencyLimits {
    let base = ((load.cpu_count as f64) * 0.7).max(1.0);

    let load_multiplier = match load.level() {
        LoadLevel::Low => 1.0,
        LoadLevel::Moderate => 0.9,
        LoadLevel::High => 0.75,
        LoadLevel::VeryHigh | LoadLevel::Overloaded => 0.5,
    };

    let ai_multiplier = if load.gpu_load > 80 {
        0.3
    } else if load.gpu_load > 50 {
        0.6
    } else {
        1.0
    };

    let available = (base * load_multiplier).max(1.0);

    WorkerConcurrencyLimits {
        verification: ((available * 1.5).ceil() as usize).clamp(2, 16),
        embedding: ((available * ai_multiplier).ceil() as usize).clamp(1, 10),
        face_detection: ((available * 0.75 * ai_multiplier).ceil() as usize).clamp(1, 8),
        description: ((available * 0.25 * ai_multiplier).ceil().max(1.0) as usize).clamp(1, 4),
        gpu_overloaded: load.gpu_load > 90,
    }
}

/// Calculate optimal batch size for parallel processing.
pub fn calculate_parallel_batch_size(concurrency: usize, level: LoadLevel) -> i64 {
    let multiplier = match level {
        LoadLevel::Low | LoadLevel::Moderate => 5,
        LoadLevel::High | LoadLevel::VeryHigh => 3,
        LoadLevel::Overloaded => 2,
    };

    ((concurrency * multiplier) as i64).clamp(3, 50)
}

/// Generic helper for adaptive worker loops with exponential backoff.
///
/// Returns `Ok(true)` if work was done (resets to `min_interval`),
/// `Ok(false)` if idle (doubles interval up to `max_interval`),
/// or `Err` which also triggers backoff.
pub async fn run_worker_loop<F, Fut>(
    name: &str,
    min_interval: Duration,
    max_interval: Duration,
    shutdown_token: tokio_util::sync::CancellationToken,
    mut task: F,
) where
    F: FnMut() -> Fut,
    Fut: Future<Output = Result<bool, String>> + Send + 'static,
{
    let mut current_interval = min_interval;

    while !shutdown_token.is_cancelled() {
        // Run the task in a spawned task to isolate and catch any potential panics
        let mut handle = tokio::spawn(task());

        tokio::select! {
            _ = shutdown_token.cancelled() => {
                info!("Shutdown requested. Worker '{}' stopping gracefully...", name);
                if let Err(e) = handle.await {
                    log::warn!("Worker '{}' did not finish cleanly on shutdown: {:?}", name, e);
                }
                break;
            }
            res = &mut handle => {
                match res {
                    Ok(Ok(did_work)) => {
                        if did_work {
                            current_interval = min_interval;
                        } else {
                            current_interval = (current_interval * 2).min(max_interval);
                        }
                    }
                    Ok(Err(e)) => {
                        error!("Worker '{}' failed: {}", name, e);
                        current_interval = (current_interval * 2).min(max_interval);
                    }
                    Err(join_err) => {
                        if join_err.is_panic() {
                            error!("Worker '{}' panicked! Panic caught to prevent process crash.", name);
                        } else {
                            error!("Worker '{}' task was cancelled or failed to join: {}", name, join_err);
                        }
                        current_interval = (current_interval * 2).min(max_interval);
                    }
                }
            }
        }

        if shutdown_token.is_cancelled() {
            break;
        }

        // Sleep, but abort sleep immediately if shutdown is cancelled
        tokio::select! {
            _ = shutdown_token.cancelled() => {
                info!("Shutdown requested during sleep. Worker '{}' exiting.", name);
                break;
            }
            _ = sleep(current_interval) => {}
        }
    }
    info!("Worker '{}' has stopped.", name);
}
