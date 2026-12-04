use serde::Serialize;
use sysinfo::{MemoryRefreshKind, System};
use tracing::debug;

#[derive(Debug, Serialize)]
pub struct MemoryMetrics {
    pub total: u64,
    pub available: u64,
    pub used: u64,
    pub used_percent: f32,
    pub swap_total: u64,
    pub swap_used: u64,
    pub swap_used_percent: f32,
}

pub fn collect_memory_metrics() -> MemoryMetrics {
    let mut system = System::new_all();
    system.refresh_memory_specifics(MemoryRefreshKind::everything());

    let total = system.total_memory();
    let available = system.available_memory();
    let used = total.saturating_sub(available);
    let used_percent = if total > 0 {
        (used as f64 / total as f64 * 100.0).round() * 10.0 / 10.0
    } else {
        0.0
    };

    let swap_total = system.total_swap();
    let swap_used = system.used_swap();
    let swap_used_percent = if swap_total > 0 {
        (swap_used as f64 / swap_total as f64 * 100.0).round() * 10.0 / 10.0
    } else {
        0.0
    };

    debug!(
        "Memory metrics: used={}/{} MB ({:.1}%), swap={}/{} MB ({:.1}%)",
        used / 1024 / 1024,
        total / 1024 / 1024,
        used_percent,
        swap_used / 1024 / 1024,
        swap_total / 1024 / 1024,
        swap_used_percent
    );

    MemoryMetrics {
        total,
        available,
        used,
        used_percent: used_percent as f32,
        swap_total,
        swap_used,
        swap_used_percent: swap_used_percent as f32,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_memory_metrics_collect() {
        let metrics = collect_memory_metrics();
        assert!(metrics.total > 0);
        assert!(metrics.used <= metrics.total);
        assert!(metrics.used_percent >= 0.0);
        assert!(metrics.used_percent <= 100.0);
    }
}
