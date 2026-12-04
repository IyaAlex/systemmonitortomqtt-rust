use serde::Serialize;
use sysinfo::System;
use tracing::debug;

#[derive(Debug, Serialize)]
pub struct TemperatureMetrics {
    pub cpu: Option<f32>,
    pub motherboard: Option<f32>,
}

pub fn collect_temperature_metrics(cpu_path: &str, motherboard_path: &str) -> TemperatureMetrics {
    let mut system = System::new_all();
    system.refresh_cpu_specifics(sysinfo::CpuRefreshKind::everything());

    let cpu_temp = read_thermal_zone(cpu_path);
    let motherboard_temp = read_thermal_zone(motherboard_path);

    debug!(
        "Temperature metrics: cpu={:?}°C, motherboard={:?}",
        cpu_temp, motherboard_temp
    );

    TemperatureMetrics {
        cpu: cpu_temp,
        motherboard: motherboard_temp,
    }
}

fn read_thermal_zone(path: &str) -> Option<f32> {
    if let Ok(content) = std::fs::read_to_string(path) {
        if let Ok(milli_celsius) = content.trim().parse::<i64>() {
            return Some((milli_celsius as f32) / 1000.0);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_temperature_metrics_collect() {
        let metrics =
            collect_temperature_metrics("/tmp/nonexistent_cpu_temp", "/tmp/nonexistent_mobo_temp");
        // Both temps should be None since the paths don't exist
        assert!(metrics.cpu.is_none());
        assert!(metrics.motherboard.is_none());
    }
}
