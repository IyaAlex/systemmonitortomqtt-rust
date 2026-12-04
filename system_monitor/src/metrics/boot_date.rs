use serde::Serialize;
use sysinfo::System;
use tracing::debug;

#[derive(Debug, Serialize)]
pub struct BootDateMetrics {
    pub boot_time: u64,
    pub uptime_seconds: u64,
}

pub fn collect_boot_date_metrics() -> BootDateMetrics {
    let boot_time = System::boot_time();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let uptime_seconds = now.saturating_sub(boot_time);

    debug!(
        "Boot date: boot_time={}, uptime={}s",
        boot_time, uptime_seconds
    );

    BootDateMetrics {
        boot_time,
        uptime_seconds,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_boot_date_collect() {
        let metrics = collect_boot_date_metrics();
        assert!(metrics.boot_time > 0);
        assert!(metrics.uptime_seconds > 0);
    }
}
