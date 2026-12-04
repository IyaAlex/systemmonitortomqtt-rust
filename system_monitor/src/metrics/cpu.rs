use serde::Serialize;
use sysinfo::{CpuRefreshKind, System};
use tracing::debug;

#[derive(Debug, Serialize)]
pub struct CpuMetrics {
    pub total_usage_percent: f32,
    pub per_core_usage_percent: Vec<f32>,
    pub load_average_1: f64,
    pub load_average_5: f64,
    pub load_average_15: f64,
    pub num_cpus: usize,
}

pub fn collect_cpu_metrics() -> CpuMetrics {
    let mut system = System::new_all();
    system.refresh_cpu_specifics(CpuRefreshKind::everything());

    let cpus = system.cpus();
    let per_core: Vec<f32> = cpus.iter().map(|c| c.cpu_usage()).collect();
    let num_cpus = per_core.len();
    let total: f32 = per_core.iter().sum::<f32>() / num_cpus.max(1) as f32;

    let loads = System::load_average();

    debug!(
        "CPU metrics: total={:.1}%, cpus={}, loads={:.2},{:.2},{:.2}",
        total,
        per_core.len(),
        loads.one,
        loads.five,
        loads.fifteen,
    );

    CpuMetrics {
        total_usage_percent: (total * 10.0).round() / 10.0,
        per_core_usage_percent: per_core,
        load_average_1: loads.one,
        load_average_5: loads.five,
        load_average_15: loads.fifteen,
        num_cpus,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_cpu_metrics_collect() {
        let metrics = collect_cpu_metrics();
        assert!(metrics.total_usage_percent >= 0.0);
        assert!(metrics.total_usage_percent <= 100.0 * metrics.num_cpus as f32);
        assert!(!metrics.per_core_usage_percent.is_empty());
    }
}
