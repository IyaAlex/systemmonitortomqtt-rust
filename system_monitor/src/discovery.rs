use serde_json::json;

use crate::config::Config;
use crate::metrics::boot_date::BootDateMetrics;
use crate::metrics::cpu::CpuMetrics;
use crate::metrics::disk_space::DiskSpaceMetrics;
use crate::metrics::kernel_version::KernelVersionMetrics;

use crate::metrics::mdadm::MdadmRaidInfo;
use crate::metrics::memory::MemoryMetrics;
use crate::metrics::network::{NetworkInfo, RouteInfo};
use crate::metrics::smartctl::SmartctlDiskInfo;

/// Build Home Assistant auto-discovery payload for a sensor.
///
/// HA expects discovery payloads on the topic:
///   `homeassistant/<component>/<node_id>/<object_id>/config`
///
/// The `state_topic` in the payload tells HA where to listen for state updates.
pub fn build_discovery_payload(
    config: &Config,
    node_id: &str,
    object_id: &str,
    name: &str,
    unique_id: &str,
    state_topic: &str,
    unit_of_measurement: &str,
    device_class: &str,
    icon: &str,
) -> (String, serde_json::Value) {
    let hostname = &config.discovery.hostname;

    // Discovery topic follows HA convention: homeassistant/sensor/<node_id>/<object_id>/config
    let discovery_topic = format!(
        "{}/{}/{}/config",
        config.discovery_base(),
        node_id,
        object_id
    );

    let mut payload = json!({
        "name": name,
        "unique_id": format!("{}_{}", hostname, unique_id),
        "state_topic": state_topic,
        "value_template": "{{ value_json.state | default('unknown') }}",
        "json_attributes_topic": state_topic,
        "json_attributes_template": "{{ value_json | tojson }}",
        "icon": icon,
        "device": {
            "name": format!("{} System Monitor", hostname),
            "identifiers": format!("{}_monitor", hostname),
            "manufacturer": "system_monitor",
            "model": "System Monitor",
        },
    });

    if !unit_of_measurement.is_empty() {
        payload["unit_of_measurement"] = json!(unit_of_measurement);
    }

    if !device_class.is_empty() {
        payload["device_class"] = json!(device_class);
    }

    (discovery_topic, payload)
}

/// Build discovery payloads for all core metrics.
///
/// Returns (discovery_topic, payload) pairs. The discovery_topic follows the
/// HA convention: homeassistant/sensor/<node_id>/<object_id>/config
pub fn build_all_discovery(config: &Config) -> Vec<(String, serde_json::Value)> {
    let mut payloads = Vec::new();
    let hostname = &config.discovery.hostname;

    // CPU usage
    let state_topic = format!("homeassistant/sensor/{}/cpu_usage", hostname);
    let (topic, payload) = build_discovery_payload(
        config,
        hostname,
        "cpu_usage",
        "CPU Usage",
        "cpu_usage",
        &state_topic,
        "%",
        "",
        "mdi:cpu-64-bit",
    );
    payloads.push((topic, payload));

    // CPU temperature
    let state_topic = format!("homeassistant/sensor/{}/cpu_temperature", hostname);
    let (topic, payload) = build_discovery_payload(
        config,
        hostname,
        "cpu_temperature",
        "CPU Temperature",
        "cpu_temperature",
        &state_topic,
        "°C",
        "temperature",
        "mdi:thermometer",
    );
    payloads.push((topic, payload));

    // Motherboard temperature
    let state_topic = format!("homeassistant/sensor/{}/motherboard_temperature", hostname);
    let (topic, payload) = build_discovery_payload(
        config,
        hostname,
        "motherboard_temperature",
        "Motherboard Temperature",
        "motherboard_temperature",
        &state_topic,
        "°C",
        "temperature",
        "mdi:thermometer",
    );
    payloads.push((topic, payload));

    // Memory usage
    let state_topic = format!("homeassistant/sensor/{}/memory", hostname);
    let (topic, payload) = build_discovery_payload(
        config,
        hostname,
        "memory",
        "Memory Usage",
        "memory",
        &state_topic,
        "%",
        "",
        "mdi:memory",
    );
    payloads.push((topic, payload));

    // Boot date
    let state_topic = format!("homeassistant/sensor/{}/boot_date", hostname);
    let (topic, payload) = build_discovery_payload(
        config,
        hostname,
        "boot_date",
        "Boot Date",
        "boot_date",
        &state_topic,
        "",
        "timestamp",
        "mdi:clock",
    );
    payloads.push((topic, payload));

    payloads
}

/// Build discovery payloads for disk space sensors.
pub fn build_disk_discovery(
    config: &Config,
    hostname: &str,
    disks: &[DiskSpaceMetrics],
) -> Vec<(String, serde_json::Value)> {
    let mut payloads = Vec::new();

    for disk in disks {
        let mount_name = sanitize_mount_name(&disk.mountpoint);
        let object_id = format!("disk_{}", mount_name);
        let state_topic = format!("homeassistant/sensor/{}/disk_{}", hostname, mount_name);

        let (topic, payload) = build_discovery_payload(
            config,
            hostname,
            &object_id,
            &format!("Disk {} Usage", disk.mountpoint),
            &format!("{}_disk_{}", hostname, mount_name),
            &state_topic,
            "%",
            "",
            "mdi:harddisk",
        );
        payloads.push((topic, payload));
    }

    payloads
}

fn sanitize_network_name(name: &str) -> String {
    name.chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect::<String>()
        .to_lowercase()
        .trim_start_matches('_')
        .to_string()
}

fn sanitize_mount_name(mountpoint: &str) -> String {
    mountpoint
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

/// Build the state payload for CPU metrics.
///
/// The state is published as JSON. The `value_template` in the discovery
/// payload extracts the `state` field for the sensor's main value.
pub fn build_cpu_state(metrics: &CpuMetrics) -> serde_json::Value {
    json!({
        "state": metrics.total_usage_percent,
        "per_core_usage_percent": metrics.per_core_usage_percent,
        "load_average_1": metrics.load_average_1,
        "load_average_5": metrics.load_average_5,
        "load_average_15": metrics.load_average_15,
        "num_cpus": metrics.num_cpus,
    })
}

/// Build the state payload for memory metrics.
pub fn build_memory_state(metrics: &MemoryMetrics) -> serde_json::Value {
    json!({
        "state": metrics.used_percent,
        "total_mb": metrics.total / 1024 / 1024,
        "available_mb": metrics.available / 1024 / 1024,
        "used_mb": metrics.used / 1024 / 1024,
        "swap_total_mb": metrics.swap_total / 1024 / 1024,
        "swap_used_mb": metrics.swap_used / 1024 / 1024,
        "swap_used_percent": metrics.swap_used_percent,
    })
}

/// Build the state payload for disk space.
pub fn build_disk_space_state(metrics: &DiskSpaceMetrics) -> serde_json::Value {
    json!({
        "state": metrics.used_percent,
        "total_gb": metrics.total as f64 / 1024.0 / 1024.0 / 1024.0,
        "used_gb": metrics.used as f64 / 1024.0 / 1024.0 / 1024.0,
        "available_gb": metrics.available as f64 / 1024.0 / 1024.0 / 1024.0,
        "mountpoint": metrics.mountpoint,
    })
}

/// Build the state payload for smartctl disk health.
///
/// Uses reallocated_sectors as the primary health indicator:
/// - 0 sectors → "healthy"
/// - >0 sectors → "degraded" (reallocated sectors indicate bad sectors being remapped)
pub fn build_smartctl_state(metrics: &SmartctlDiskInfo) -> serde_json::Value {
    let state = if metrics.reallocated_sectors > 0 {
        "degraded"
    } else if metrics.health_status == "PASSED" {
        "healthy"
    } else if metrics.health_status == "FAILED" {
        "failure"
    } else {
        "healthy"
    };

    json!({
        "state": state,
        "model": metrics.model,
        "serial": metrics.serial,
        "temperature": metrics.temperature,
        "health_status": metrics.health_status,
        "reallocated_sectors": metrics.reallocated_sectors,
        "current_pending_sector": metrics.current_pending_sector,
        "offline_uncorrectable": metrics.offline_uncorrectable,
        "wear_leveling_count": metrics.wear_leveling_count,
        "total_written": metrics.total_written,
        "power_on_hours": metrics.power_on_hours,
        "read_errors": metrics.read_errors,
        "write_errors": metrics.write_errors,
    })
}

/// Build discovery payloads for mdadm RAID arrays.
pub fn build_mdadm_discovery(
    config: &Config,
    hostname: &str,
    arrays: &[MdadmRaidInfo],
) -> Vec<(String, serde_json::Value)> {
    let mut payloads = Vec::new();

    for array in arrays {
        let object_id = format!("raid_{}", array.name);
        let state_topic = format!("homeassistant/sensor/{}/raid_{}", hostname, array.name);

        let (topic, payload) = build_discovery_payload(
            config,
            hostname,
            &object_id,
            &format!("RAID {} Status", array.name),
            &format!("{}_raid_{}", hostname, array.name),
            &state_topic,
            "",
            "",
            "mdi:harddisk",
        );
        payloads.push((topic, payload));
    }

    payloads
}

/// Build the state payload for kernel version.
pub fn build_kernel_version_state(metrics: &KernelVersionMetrics) -> serde_json::Value {
    json!({
        "state": metrics.version,
        "version": metrics.version,
        "release": metrics.release,
        "build_date": metrics.build_date,
        "arch": metrics.arch,
    })
}

/// Build the discovery payload for kernel version.
pub fn build_kernel_version_discovery(
    config: &Config,
    hostname: &str,
) -> (String, serde_json::Value) {
    let state_topic = format!("homeassistant/sensor/{}/kernel_version", hostname);
    build_discovery_payload(
        config,
        hostname,
        "kernel_version",
        "Kernel Version",
        "kernel_version",
        &state_topic,
        "",
        "",
        "mdi:kernel",
    )
}

/// Build the state payload for boot date.
pub fn build_boot_date_state(metrics: &BootDateMetrics) -> serde_json::Value {
    let boot_date = chrono::DateTime::<chrono::Utc>::from_timestamp(metrics.boot_time as i64, 0)
        .map(|dt| dt.to_rfc3339())
        .unwrap_or_else(|| "unknown".to_string());

    json!({
        "state": boot_date,
        "boot_time": metrics.boot_time,
        "uptime_seconds": metrics.uptime_seconds,
    })
}

/// Build the state payload for GPU metrics.
/// Build the state payload for mdadm RAID arrays.
pub fn build_mdadm_state(metrics: &MdadmRaidInfo) -> serde_json::Value {
    let state = if metrics.failed_devices > 0 {
        "degraded"
    } else if metrics.state == "active" {
        "active"
    } else if metrics.state == "inactive" {
        "inactive"
    } else if metrics.state == "recovering" || metrics.state == "recover" {
        "recovering"
    } else if metrics.state == "resync" || metrics.state == "rescue" {
        "resyncing"
    } else {
        "unknown"
    };

    json!({
        "state": state,
        "name": metrics.name,
        "level": metrics.level,
        "state": metrics.state,
        "active_devices": metrics.active_devices,
        "working_devices": metrics.working_devices,
        "failed_devices": metrics.failed_devices,
        "spare_devices": metrics.spare_devices,
        "size_kb": metrics.size_kb,
        "component_size": metrics.component_size,
        "disks": metrics.disks,
    })
}

/// Build discovery payloads for GPU sensors.
///
/// For each GPU, creates three sensors:
/// - GPU usage (percentage)
/// - GPU temperature (°C)
/// - GPU memory usage (percentage)
pub fn build_gpu_discovery(
    config: &Config,
    hostname: &str,
    gpu_collection: &crate::metrics::gpu::GpuMetricsCollection,
) -> Vec<(String, serde_json::Value)> {
    let mut payloads = Vec::new();

    for gpu in &gpu_collection.gpus {
        let gpu_name_sanitized = sanitize_gpu_name(&gpu.name);
        let object_id = format!("gpu_{}", gpu_name_sanitized);

        // GPU usage sensor
        let state_topic = format!(
            "homeassistant/sensor/{}/gpu_{}_usage",
            hostname, gpu_name_sanitized
        );
        let (topic, payload) = build_discovery_payload(
            config,
            hostname,
            &format!("{}_usage", object_id),
            &format!("GPU {} Usage", gpu.name),
            &format!("{}_gpu_usage", gpu_name_sanitized),
            &state_topic,
            "%",
            "",
            "mdi:gpu-64-bit",
        );
        payloads.push((topic, payload));

        // GPU temperature sensor
        let temp_topic = format!(
            "homeassistant/sensor/{}/gpu_{}_temperature",
            hostname, gpu_name_sanitized
        );
        let (topic, payload) = build_discovery_payload(
            config,
            hostname,
            &format!("{}_temperature", object_id),
            &format!("GPU {} Temperature", gpu.name),
            &format!("{}_gpu_temp", gpu_name_sanitized),
            &temp_topic,
            "°C",
            "temperature",
            "mdi:thermometer",
        );
        payloads.push((topic, payload));

        // GPU memory sensor
        let mem_topic = format!(
            "homeassistant/sensor/{}/gpu_{}_memory",
            hostname, gpu_name_sanitized
        );
        let (topic, payload) = build_discovery_payload(
            config,
            hostname,
            &format!("{}_memory", object_id),
            &format!("GPU {} Memory Usage", gpu.name),
            &format!("{}_gpu_memory", gpu_name_sanitized),
            &mem_topic,
            "%",
            "",
            "mdi:memory",
        );
        payloads.push((topic, payload));
    }

    payloads
}

pub(crate) fn sanitize_gpu_name(name: &str) -> String {
    name.chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect::<String>()
        .to_lowercase()
        .trim_start_matches('_')
        .to_string()
}

/// Build discovery payloads for IP address sensors per interface.
pub fn build_network_discovery(
    config: &Config,
    hostname: &str,
    ips: &[NetworkInfo],
) -> Vec<(String, serde_json::Value)> {
    let mut payloads = Vec::new();

    for ip in ips {
        let iface_id = sanitize_network_name(&ip.interface);

        let state_topic = format!(
            "homeassistant/sensor/{}/network_{}_ip_{}",
            hostname,
            iface_id,
            sanitize_network_name(&ip.address)
        );
        let (topic, payload) = build_discovery_payload(
            config,
            hostname,
            &format!("network_{}_ip", iface_id),
            &format!("Network {}", ip.interface),
            &format!("{}_network_ip", hostname),
            &state_topic,
            "",
            "",
            "mdi:ip",
        );
        payloads.push((topic, payload));
    }

    payloads
}

/// Build discovery payloads for route sensors.
pub fn build_route_discovery(
    config: &Config,
    hostname: &str,
    routes: &[RouteInfo],
) -> Vec<(String, serde_json::Value)> {
    let mut payloads = Vec::new();

    for route in routes.iter() {
        let dest_id = sanitize_network_name(&route.destination);
        let object_id = format!("route_{}", dest_id);
        let state_topic = format!("homeassistant/sensor/{}/route_{}", hostname, dest_id);
        let (topic, payload) = build_discovery_payload(
            config,
            hostname,
            &object_id,
            &format!("Route {}", route.destination),
            &format!("{}_route_{}", hostname, dest_id),
            &state_topic,
            "",
            "",
            "mdi:route",
        );
        payloads.push((topic, payload));
    }

    payloads
}

/// Build the state payload for network IP info.
pub fn build_network_state(info: &NetworkInfo) -> serde_json::Value {
    json!({
        "state": info.address,
        "interface": info.interface,
        "prefix_len": info.prefix_len,
        "scope": info.scope,
        "family": info.family,
    })
}

/// Build the state payload for route info.
pub fn build_route_state(info: &RouteInfo) -> serde_json::Value {
    json!({
        "state": info.gateway,
        "destination": info.destination,
        "gateway": info.gateway,
        "interface": info.interface,
        "protocol": info.protocol,
        "metric": info.metric,
        "source": info.source,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_config() -> Config {
        Config {
            mqtt: crate::config::MqttConfig {
                broker: "192.168.1.100:1883".to_string(),
                username: "user".to_string(),
                password: "pass".to_string(),
                client_id: "test".to_string(),
                keep_alive_secs: 30,
            },
            discovery: crate::config::DiscoveryConfig {
                namespace: "homeassistant".to_string(),
                hostname: "testhost".to_string(),
            },
            metrics: crate::config::MetricsConfig {
                poll_interval_seconds: 60,
            },
            temperature: crate::config::TemperatureConfig::default(),
            smartctl: crate::config::SmartctlConfig::default(),
            gpu: crate::config::GpuConfig::default(),
            network: crate::config::NetworkConfig::default(),
        }
    }

    #[test]
    fn test_discovery_topic_format() {
        let config = test_config();
        let payloads = build_all_discovery(&config);
        for (topic, _) in &payloads {
            // Must match HA convention: homeassistant/sensor/<node_id>/<object_id>/config
            assert!(
                topic.starts_with("homeassistant/sensor/"),
                "Discovery topic '{}' must start with 'homeassistant/sensor/'",
                topic
            );
            let parts: Vec<&str> = topic.split('/').collect();
            assert_eq!(
                parts.len(),
                5,
                "Discovery topic '{}' should have 5 parts, got {}",
                topic,
                parts.len()
            );
        }
    }

    #[test]
    fn test_discovery_payload_has_required_fields() {
        let config = test_config();
        let payloads = build_all_discovery(&config);
        for (topic, payload) in &payloads {
            assert!(payload["name"].is_string(), "topic {}: missing name", topic);
            assert!(
                payload["unique_id"].is_string(),
                "topic {}: missing unique_id",
                topic
            );
            assert!(
                payload["state_topic"].is_string(),
                "topic {}: missing state_topic",
                topic
            );
            assert!(
                payload["value_template"].is_string(),
                "topic {}: missing value_template",
                topic
            );
            assert!(
                payload["device"]["name"].is_string(),
                "topic {}: missing device.name",
                topic
            );
        }
    }

    #[test]
    fn test_state_topic_matches_discovery() {
        let config = test_config();
        let payloads = build_all_discovery(&config);
        for (discovery_topic, payload) in &payloads {
            let state_topic = payload["state_topic"].as_str().unwrap();
            // state_topic should be the discovery topic without the trailing '/config'
            let expected_state_topic = discovery_topic.strip_suffix("/config").unwrap();
            assert_eq!(
                state_topic, expected_state_topic,
                "state_topic '{}' should match discovery topic '{}' without '/config'",
                state_topic, discovery_topic
            );
        }
    }

    #[test]
    fn test_build_cpu_state() {
        let metrics = CpuMetrics {
            total_usage_percent: 45.5,
            per_core_usage_percent: vec![40.0, 50.0],
            load_average_1: 1.5,
            load_average_5: 1.2,
            load_average_15: 1.0,
            num_cpus: 2,
        };
        let state = build_cpu_state(&metrics);
        assert_eq!(state["state"].as_f64().unwrap(), 45.5);
        assert_eq!(state["num_cpus"].as_u64().unwrap(), 2);
    }

    #[test]
    fn test_build_memory_state() {
        let metrics = MemoryMetrics {
            total: 8 * 1024 * 1024 * 1024,
            available: 4 * 1024 * 1024 * 1024,
            used: 4 * 1024 * 1024 * 1024,
            used_percent: 50.0,
            swap_total: 2 * 1024 * 1024 * 1024,
            swap_used: 100 * 1024 * 1024,
            swap_used_percent: 5.0,
        };
        let state = build_memory_state(&metrics);
        assert_eq!(state["state"].as_f64().unwrap(), 50.0);
        assert_eq!(state["total_mb"].as_u64().unwrap(), 8192);
    }

    #[test]
    fn test_build_smartctl_state() {
        let metrics = SmartctlDiskInfo {
            device: "sda".to_string(),
            model: "Samsung SSD".to_string(),
            serial: "S123".to_string(),
            temperature: Some(35.5),
            health_status: "PASSED".to_string(),
            reallocated_sectors: 0,
            current_pending_sector: 0,
            offline_uncorrectable: 0,
            wear_leveling_count: Some(95),
            total_written: Some(1000),
            power_on_hours: 5000,
            read_errors: 0,
            write_errors: 0,
        };
        let state = build_smartctl_state(&metrics);
        assert_eq!(state["state"].as_str().unwrap(), "healthy");
        assert_eq!(state["model"].as_str().unwrap(), "Samsung SSD");
        assert_eq!(state["temperature"].as_f64().unwrap(), 35.5);
    }
}
