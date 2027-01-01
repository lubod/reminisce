use reminisce::system_utils::*;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

#[tokio::test]
async fn test_system_utils_calculations() {
    let cpu_count = get_cpu_count();
    assert!(cpu_count > 0);

    let _load = get_load_average().await;
    let _gpu = get_gpu_load().await;

    // Batch size adjustments
    assert_eq!(adjust_batch_size(3.5), 0);
    assert_eq!(adjust_batch_size(2.5), 1);
    assert_eq!(adjust_batch_size(1.5), 2);
    assert_eq!(adjust_batch_size(0.5), 3);
}

fn host(cpu_pressure: Option<f64>, load_average: f64, gpu_load: u32) -> HostLoad {
    HostLoad { cpu_pressure, cpu_busy: None, load_average, cpu_count: 4, gpu_load }
}

#[test]
fn test_parse_cpu_pressure() {
    let text = "some avg10=12.34 avg60=2.13 avg300=3.51 total=15203038691\nfull avg10=0.00 avg60=0.00 avg300=0.00 total=0\n";
    assert_eq!(parse_cpu_pressure(text), Some(12.34));
    assert_eq!(parse_cpu_pressure(""), None);
    assert_eq!(parse_cpu_pressure("some avg60=1.0"), None);
    assert_eq!(parse_cpu_pressure("some avg10=x"), None);
}

#[test]
fn test_load_level_prefers_pressure_over_load_average() {
    // A burst that already ended: high load average, nobody waits for a CPU
    assert_eq!(host(Some(2.0), 20.0, 0).level(), LoadLevel::Low);
    // Tasks really wait although the load average has not caught up yet
    assert_eq!(host(Some(85.0), 0.5, 0).level(), LoadLevel::Overloaded);
    assert_eq!(host(Some(10.0), 0.5, 0).level(), LoadLevel::Moderate);
    assert_eq!(host(Some(16.0), 0.5, 0).level(), LoadLevel::High);
    assert_eq!(host(Some(30.0), 0.5, 0).level(), LoadLevel::VeryHigh);
}

#[test]
fn test_cpu_busy_between() {
    let before = "cpu  100 0 100 700 100 0 0 0 50 0\ncpu0 1 1 1 1 1 0 0 0 0 0\n";
    let after = "cpu  160 10 110 710 110 0 0 0 90 0\ncpu0 1 1 1 1 1 0 0 0 0 0\n";
    assert_eq!(cpu_busy_between(before, after), Some(80.0));
    assert_eq!(cpu_busy_between(before, before), None, "no time passed");
    assert_eq!(cpu_busy_between("", after), None);
    assert_eq!(cpu_busy_between("cpu  1 2 x 4 5\n", after), None);
}

#[test]
fn test_pressure_on_an_idle_host_does_not_pause() {
    // One process throttled by its own CPU quota: high pressure, CPUs almost idle
    let throttled = HostLoad { cpu_busy: Some(3.0), ..host(Some(48.0), 0.2, 0) };
    assert_eq!(throttled.level(), LoadLevel::Low);
    assert!(!PauseGate::new("test").should_pause(&throttled));

    let overloaded = HostLoad { cpu_busy: Some(98.0), ..host(Some(48.0), 0.2, 0) };
    assert_eq!(overloaded.level(), LoadLevel::Overloaded);
    assert!(PauseGate::new("test").should_pause(&overloaded));
}

#[test]
fn test_load_level_falls_back_to_load_average() {
    assert_eq!(host(None, 0.5, 0).level(), LoadLevel::Low);
    assert_eq!(host(None, 2.4, 0).level(), LoadLevel::Moderate);
    assert_eq!(host(None, 3.0, 0).level(), LoadLevel::High);
    assert_eq!(host(None, 4.0, 0).level(), LoadLevel::VeryHigh);
    assert_eq!(host(None, 10.0, 0).level(), LoadLevel::Overloaded);
}

#[test]
fn test_pause_gate_does_not_flap() {
    let gate = PauseGate::new("test");
    assert!(!gate.should_pause(&host(Some(30.0), 0.5, 0)), "very high load alone does not pause");
    assert!(gate.should_pause(&host(Some(45.0), 0.5, 0)));
    assert!(gate.should_pause(&host(Some(30.0), 0.5, 0)), "stays paused just under the limit");
    assert!(!gate.should_pause(&host(Some(16.0), 0.5, 0)));
    assert!(!gate.should_pause(&host(Some(30.0), 0.5, 0)), "does not pause again below the limit");
}

#[test]
fn test_worker_concurrency_scales_with_load() {
    let normal = calculate_worker_concurrency(&host(Some(1.0), 0.5, 10));
    assert!(normal.verification >= 2);
    assert!(normal.embedding >= 1 && normal.face_detection >= 1 && normal.description >= 1);
    assert!(!normal.gpu_overloaded);

    let busy = calculate_worker_concurrency(&host(Some(30.0), 0.5, 10));
    assert!(busy.verification < normal.verification);

    assert!(calculate_worker_concurrency(&host(Some(1.0), 0.5, 95)).gpu_overloaded);
}

#[test]
fn test_parallel_batch_size() {
    let low = calculate_parallel_batch_size(5, LoadLevel::Low);
    let high = calculate_parallel_batch_size(5, LoadLevel::High);
    let overloaded = calculate_parallel_batch_size(5, LoadLevel::Overloaded);
    assert!(low > high && high > overloaded);
    assert!(overloaded >= 3, "a cycle that runs always gets some work");
}

#[tokio::test]
async fn test_run_worker_loop_lifecycle() {
    let token = CancellationToken::new();
    let token_clone = token.clone();

    let mut tick_count = 0;
    let worker_handle = tokio::spawn(async move {
        run_worker_loop(
            "test_worker",
            Duration::from_millis(10),
            Duration::from_millis(50),
            token_clone,
            move || {
                tick_count += 1;
                async move {
                    if tick_count == 1 {
                        Ok(true) // did work
                    } else if tick_count == 2 {
                        Ok(false) // idle
                    } else {
                        Err("simulated error".to_string())
                    }
                }
            },
        ).await;
    });

    tokio::time::sleep(Duration::from_millis(80)).await;
    token.cancel();

    let res = tokio::time::timeout(Duration::from_secs(2), worker_handle).await;
    assert!(res.is_ok(), "worker loop exited cleanly on cancellation");
}
