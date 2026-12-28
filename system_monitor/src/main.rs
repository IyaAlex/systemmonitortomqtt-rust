mod config;
mod discovery;
mod metrics;
mod mqtt;

use anyhow::Context;
use config::Config;
use discovery::{
    build_all_discovery, build_boot_date_state, build_cpu_state, build_disk_discovery,
    build_disk_space_state, build_gpu_discovery, build_kernel_version_discovery,
    build_kernel_version_state, build_mdadm_discovery, build_mdadm_state, build_memory_state,
    build_network_discovery, build_network_state, build_route_discovery, build_route_state,
    build_smartctl_state, sanitize_gpu_name,
};
use metrics::boot_date::collect_boot_date_metrics;
use metrics::cpu::collect_cpu_metrics;
use metrics::disk_space::collect_disk_space_metrics;
use metrics::gpu::collect_gpu_metrics;
use metrics::kernel_version::collect_kernel_version_metrics;
use metrics::mdadm::collect_mdadm_metrics;
use metrics::memory::collect_memory_metrics;
use metrics::network::collect_ip_info;
use metrics::network::collect_route_info;
use metrics::smartctl::collect_smartctl_metrics;
use metrics::temperature::collect_temperature_metrics;
use mqtt::MqttClient;
use serde_json::json;
use tokio::sync::mpsc;
use tracing::{error, info};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    // Initialize logging
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .init();

    // Load configuration
    let config_path = std::env::var("CONFIG_PATH")
        .ok()
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| {
            let etc_path = std::path::PathBuf::from("/etc/system_monitor/config.toml");
            if etc_path.exists() {
                etc_path
            } else {
                std::path::PathBuf::from("./config.toml")
            }
        });

    info!("Loading configuration from {}", config_path.display());
    let config = Config::load(&config_path).context("Failed to load config file")?;

    // Get hostname
    let hostname = if !config.discovery.hostname.is_empty() {
        config.discovery.hostname.clone()
    } else {
        hostname::get()
            .context("Failed to get hostname")?
            .to_string_lossy()
            .to_string()
    };

    // Update config with actual hostname
    let mut config = config;
    config.discovery.hostname = hostname.clone();

    info!("Starting system_monitor for host: {}", hostname);

    // Connect to MQTT
    let mut mqtt = MqttClient::connect(&config)
        .await
        .context("Failed to connect to MQTT broker")?;

    publish_discovery(&config, &mqtt, &hostname).await?;

    // Set up polling interval
    let poll_interval = std::time::Duration::from_secs(config.metrics.poll_interval_seconds);
    info!("Polling every {:?} seconds", poll_interval);

    // Set up shutdown channel
    let (shutdown_tx, mut shutdown_rx) = mpsc::channel::<()>(1);

    // Spawn shutdown handler
    tokio::spawn(async move {
        if let Err(_) = tokio::signal::ctrl_c().await {
            // Signal capture failed
        }
        let _ = shutdown_tx.send(()).await;
    });

    info!("Monitoring started. Press Ctrl+C to stop.");

    // Main polling loop
    let mut interval = tokio::time::interval(poll_interval);
    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

    loop {
        tokio::select! {
            _ = interval.tick() => {
                match mqtt.ensure_connected().await {
                    Ok(reconnected) => {
                        if reconnected
                            && let Err(e) = publish_discovery(&config, &mqtt, &hostname).await
                        {
                            error!(
                                "Failed to republish discovery after MQTT reconnection: {}",
                                e
                            );
                            continue;
                        }
                        if let Err(e) = collect_and_publish(&config, &mqtt, &hostname).await {
                            error!("Error collecting/publishing metrics: {}", e);
                        }
                    }
                    Err(e) => error!("Failed to ensure MQTT connection: {}", e),
                }
            }
            _ = shutdown_rx.recv() => {
                info!("Shutting down gracefully...");
                break;
            }
        }
    }

    info!("Shutdown complete");
    Ok(())
}

async fn publish_discovery(
    config: &Config,
    mqtt: &MqttClient,
    hostname: &str,
) -> anyhow::Result<()> {
    info!("Publishing Home Assistant auto-discovery payloads...");
    let discovery_payloads = build_all_discovery(config);
    for (topic, payload) in &discovery_payloads {
        let payload_str =
            serde_json::to_string(payload).context("Failed to serialize discovery payload")?;
        mqtt.publish(topic, payload_str.as_bytes(), rumqttc::QoS::AtLeastOnce)
            .await
            .context("Failed to publish discovery payload")?;
        info!(
            "Published discovery: {} -> {}",
            topic, payload["state_topic"]
        );
    }

    let disk_collection = collect_disk_space_metrics();
    for (topic, payload) in build_disk_discovery(config, hostname, &disk_collection.disks) {
        let state_topic = payload["state_topic"].as_str().unwrap();
        let payload_str = serde_json::to_string(&payload)?;
        mqtt.publish(&topic, payload_str.as_bytes(), rumqttc::QoS::AtLeastOnce)
            .await?;
        info!("Published disk discovery: {} -> {}", topic, state_topic);
    }

    if config.smartctl.enabled && !config.smartctl.devices.is_empty() {
        for device in &config.smartctl.devices {
            let state_topic = format!("homeassistant/sensor/{}/disk_health_{}", hostname, device);
            let (topic, payload) = discovery::build_discovery_payload(
                config,
                hostname,
                &format!("disk_health_{}", device),
                &format!("Disk {} Health", device),
                &format!("{}_disk_health_{}", hostname, device),
                &state_topic,
                "",
                "",
                "mdi:harddisk",
            );
            let payload_str = serde_json::to_string(&payload)?;
            mqtt.publish(&topic, payload_str.as_bytes(), rumqttc::QoS::AtLeastOnce)
                .await?;
            info!("Published smartctl discovery: {} -> {}", topic, state_topic);
        }
    }

    let mdadm_arrays = collect_mdadm_metrics();
    for (topic, payload) in build_mdadm_discovery(config, hostname, &mdadm_arrays) {
        let state_topic = payload["state_topic"].as_str().unwrap();
        let payload_str = serde_json::to_string(&payload)?;
        mqtt.publish(&topic, payload_str.as_bytes(), rumqttc::QoS::AtLeastOnce)
            .await?;
        info!("Published mdadm discovery: {} -> {}", topic, state_topic);
    }

    if config.gpu.enabled {
        let gpu_collection = collect_gpu_metrics();
        for (topic, payload) in build_gpu_discovery(config, hostname, &gpu_collection) {
            let state_topic = payload["state_topic"].as_str().unwrap();
            let payload_str = serde_json::to_string(&payload)?;
            mqtt.publish(&topic, payload_str.as_bytes(), rumqttc::QoS::AtLeastOnce)
                .await?;
            info!("Published GPU discovery: {} -> {}", topic, state_topic);
        }
    }

    if config.network.enabled {
        let ip_collection = collect_ip_info(&config.network.interfaces);
        for (topic, payload) in build_network_discovery(config, hostname, &ip_collection) {
            let state_topic = payload["state_topic"].as_str().unwrap();
            let payload_str = serde_json::to_string(&payload)?;
            mqtt.publish(&topic, payload_str.as_bytes(), rumqttc::QoS::AtLeastOnce)
                .await?;
            info!("Published IP discovery: {} -> {}", topic, state_topic);
        }
    }

    let route_collection = collect_route_info(&config.network.interfaces);
    for (topic, payload) in build_route_discovery(config, hostname, &route_collection) {
        let state_topic = payload["state_topic"].as_str().unwrap();
        let payload_str = serde_json::to_string(&payload)?;
        mqtt.publish(&topic, payload_str.as_bytes(), rumqttc::QoS::AtLeastOnce)
            .await?;
        info!("Published route discovery: {} -> {}", topic, state_topic);
    }

    let (topic, payload) = build_kernel_version_discovery(config, hostname);
    let state_topic = payload["state_topic"].as_str().unwrap();
    let payload_str = serde_json::to_string(&payload)?;
    mqtt.publish(&topic, payload_str.as_bytes(), rumqttc::QoS::AtLeastOnce)
        .await?;
    info!(
        "Published kernel version discovery: {} -> {}",
        topic, state_topic
    );

    Ok(())
}

async fn collect_and_publish(
    config: &Config,
    mqtt: &MqttClient,
    hostname: &str,
) -> anyhow::Result<()> {
    // CPU metrics
    let cpu_metrics = collect_cpu_metrics();
    let cpu_state = build_cpu_state(&cpu_metrics);
    let cpu_state_str = serde_json::to_string(&cpu_state)?;
    let state_topic = format!("homeassistant/sensor/{}/cpu_usage", hostname);
    mqtt.publish(
        &state_topic,
        cpu_state_str.as_bytes(),
        rumqttc::QoS::AtLeastOnce,
    )
    .await?;
    info!(
        "Published CPU metrics: {:.1}% usage -> {}",
        cpu_metrics.total_usage_percent, state_topic
    );

    // CPU temperature
    let temp_metrics =
        collect_temperature_metrics(&config.temperature.cpu, &config.temperature.motherboard);
    let cpu_state_topic = format!("homeassistant/sensor/{}/cpu_temperature", hostname);
    let cpu_temp_state = json!({
        "state": temp_metrics.cpu,
        "cpu": temp_metrics.cpu,
        "motherboard": temp_metrics.motherboard,
    });
    let cpu_temp_str = serde_json::to_string(&cpu_temp_state)?;
    mqtt.publish(
        &cpu_state_topic,
        cpu_temp_str.as_bytes(),
        rumqttc::QoS::AtLeastOnce,
    )
    .await?;
    info!(
        "Published CPU temperature: {:?}°C -> {}",
        temp_metrics.cpu, cpu_state_topic
    );

    // Motherboard temperature
    let mobo_state_topic = format!("homeassistant/sensor/{}/motherboard_temperature", hostname);
    let mobo_temp_state = json!({
        "state": temp_metrics.motherboard,
        "cpu": temp_metrics.cpu,
        "motherboard": temp_metrics.motherboard,
    });
    let mobo_temp_str = serde_json::to_string(&mobo_temp_state)?;
    mqtt.publish(
        &mobo_state_topic,
        mobo_temp_str.as_bytes(),
        rumqttc::QoS::AtLeastOnce,
    )
    .await?;
    info!(
        "Published motherboard temperature: {:?}°C -> {}",
        temp_metrics.motherboard, mobo_state_topic
    );

    // Memory metrics
    let mem_metrics = collect_memory_metrics();
    let mem_state = build_memory_state(&mem_metrics);
    let mem_state_str = serde_json::to_string(&mem_state)?;
    let state_topic = format!("homeassistant/sensor/{}/memory", hostname);
    mqtt.publish(
        &state_topic,
        mem_state_str.as_bytes(),
        rumqttc::QoS::AtLeastOnce,
    )
    .await?;
    info!(
        "Published memory metrics: {:.1}% usage -> {}",
        mem_metrics.used_percent, state_topic
    );

    // Disk space metrics
    let disk_collection = collect_disk_space_metrics();
    for disk in &disk_collection.disks {
        let mount_name = sanitize_mount_name(&disk.mountpoint);
        let disk_state = build_disk_space_state(disk);
        let disk_state_str = serde_json::to_string(&disk_state)?;
        let state_topic = format!("homeassistant/sensor/{}/disk_{}", hostname, mount_name);
        mqtt.publish(
            &state_topic,
            disk_state_str.as_bytes(),
            rumqttc::QoS::AtLeastOnce,
        )
        .await?;
        info!(
            "Published disk {} usage: {:.1}% ({} GB / {} GB) -> {}",
            disk.mountpoint,
            disk.used_percent,
            disk.used as f64 / 1024.0 / 1024.0 / 1024.0,
            disk.total as f64 / 1024.0 / 1024.0 / 1024.0,
            state_topic
        );
    }

    // Smartctl metrics
    if config.smartctl.enabled && !config.smartctl.devices.is_empty() {
        let smart_metrics = collect_smartctl_metrics(&config.smartctl.devices);
        for disk in &smart_metrics {
            let smart_state = build_smartctl_state(disk);
            let smart_state_str = serde_json::to_string(&smart_state)?;
            let state_topic = format!(
                "homeassistant/sensor/{}/disk_health_{}",
                hostname, disk.device
            );
            mqtt.publish(
                &state_topic,
                smart_state_str.as_bytes(),
                rumqttc::QoS::AtLeastOnce,
            )
            .await?;
            info!(
                "Published smartctl for /dev/{}: health={}, temp={:?}°C -> {}",
                disk.device, disk.health_status, disk.temperature, state_topic
            );
        }
    }

    // Mdadm RAID metrics
    let mdadm_arrays = collect_mdadm_metrics();
    for array in &mdadm_arrays {
        let mdadm_state = build_mdadm_state(array);
        let mdadm_state_str = serde_json::to_string(&mdadm_state)?;
        let state_topic = format!("homeassistant/sensor/{}/raid_{}", hostname, array.name);
        mqtt.publish(
            &state_topic,
            mdadm_state_str.as_bytes(),
            rumqttc::QoS::AtLeastOnce,
        )
        .await?;
        info!(
            "Published mdadm raid {}: state={}, active={}/{} working, {} failed, {} spare -> {}",
            array.name,
            array.state,
            array.working_devices,
            array.active_devices,
            array.failed_devices,
            array.spare_devices,
            state_topic
        );
    }

    // GPU metrics
    if config.gpu.enabled {
        let gpu_collection = collect_gpu_metrics();
        for gpu in &gpu_collection.gpus {
            let gpu_name_sanitized = sanitize_gpu_name(&gpu.name);

            // GPU usage sensor
            let usage_json = json!({
                "state": gpu.gpu_usage_percent,
                "name": gpu.name,
                "index": gpu.index,
                "temperature": gpu.temperature,
                "memory_total_mb": gpu.memory_total_mb,
                "memory_used_mb": gpu.memory_used_mb,
                "memory_used_percent": gpu.memory_used_percent,
                "gpu_usage_percent": gpu.gpu_usage_percent,
                "power_usage_watts": gpu.power_usage_watts,
                "power_limit_watts": gpu.power_limit_watts,
                "clock_memory_mhz": gpu.clock_memory_mhz,
                "clock_graphics_mhz": gpu.clock_graphics_mhz,
                "fan_speed_percent": gpu.fan_speed_percent,
                "process_utilization": gpu.process_utilization,
            });
            let usage_topic = format!(
                "homeassistant/sensor/{}/gpu_{}_usage",
                hostname, gpu_name_sanitized
            );
            mqtt.publish(
                &usage_topic,
                serde_json::to_string(&usage_json)?.as_bytes(),
                rumqttc::QoS::AtLeastOnce,
            )
            .await?;

            // GPU temperature sensor
            let temp_json = json!({
                "state": gpu.temperature,
                "name": gpu.name,
                "index": gpu.index,
            });
            let temp_topic = format!(
                "homeassistant/sensor/{}/gpu_{}_temperature",
                hostname, gpu_name_sanitized
            );
            mqtt.publish(
                &temp_topic,
                serde_json::to_string(&temp_json)?.as_bytes(),
                rumqttc::QoS::AtLeastOnce,
            )
            .await?;

            // GPU memory sensor
            let mem_json = json!({
                "state": gpu.memory_used_percent,
                "name": gpu.name,
                "index": gpu.index,
                "memory_total_mb": gpu.memory_total_mb,
                "memory_used_mb": gpu.memory_used_mb,
            });
            let mem_topic = format!(
                "homeassistant/sensor/{}/gpu_{}_memory",
                hostname, gpu_name_sanitized
            );
            mqtt.publish(
                &mem_topic,
                serde_json::to_string(&mem_json)?.as_bytes(),
                rumqttc::QoS::AtLeastOnce,
            )
            .await?;

            info!(
                "Published GPU {} metrics: {:.1}% usage, temp={:?}°C, mem={}/{} MB ({:.1}%) -> {usage_topic}, {temp_topic}, {mem_topic}",
                gpu.name,
                gpu.gpu_usage_percent,
                gpu.temperature,
                gpu.memory_used_mb,
                gpu.memory_total_mb,
                gpu.memory_used_percent,
            );
        }
    }

    // IP address state
    if config.network.enabled {
        let ip_collection = collect_ip_info(&config.network.interfaces);
        for ip in &ip_collection {
            let iface_id = sanitize_network_name(&ip.interface);
            let addr_id = sanitize_network_name(&ip.address);
            let state_topic = format!(
                "homeassistant/sensor/{}/network_{}_ip_{}",
                hostname, iface_id, addr_id
            );
            let ip_state = build_network_state(ip);
            let ip_state_str = serde_json::to_string(&ip_state)?;
            mqtt.publish(
                &state_topic,
                ip_state_str.as_bytes(),
                rumqttc::QoS::AtLeastOnce,
            )
            .await?;
            info!(
                "Published IP {}/{} ({}/{}): {} -> {}",
                ip.interface, ip.address, ip.family, ip.prefix_len, ip.scope, state_topic
            );
        }
    }

    // Route state
    let route_collection = collect_route_info(&config.network.interfaces);
    for route in &route_collection {
        let dest_id = sanitize_network_name(&route.destination);
        let state_topic = format!("homeassistant/sensor/{}/route_{}", hostname, dest_id);
        let route_state = build_route_state(route);
        let route_state_str = serde_json::to_string(&route_state)?;
        mqtt.publish(
            &state_topic,
            route_state_str.as_bytes(),
            rumqttc::QoS::AtLeastOnce,
        )
        .await?;
        info!(
            "Published route {}: via={} -> {}",
            route.destination, route.gateway, state_topic
        );
    }

    // Kernel version
    let kernel_metrics = collect_kernel_version_metrics();
    let kernel_state = build_kernel_version_state(&kernel_metrics);
    let kernel_state_str = serde_json::to_string(&kernel_state)?;
    let kernel_state_topic = format!("homeassistant/sensor/{}/kernel_version", hostname);
    mqtt.publish(
        &kernel_state_topic,
        kernel_state_str.as_bytes(),
        rumqttc::QoS::AtLeastOnce,
    )
    .await?;
    info!(
        "Published kernel version: {} ({}) -> {}",
        kernel_metrics.version, kernel_metrics.arch, kernel_state_topic
    );

    // Boot date
    let boot_metrics = collect_boot_date_metrics();
    let boot_state = build_boot_date_state(&boot_metrics);
    let boot_state_str = serde_json::to_string(&boot_state)?;
    let boot_state_topic = format!("homeassistant/sensor/{}/boot_date", hostname);
    mqtt.publish(
        &boot_state_topic,
        boot_state_str.as_bytes(),
        rumqttc::QoS::AtLeastOnce,
    )
    .await?;
    info!(
        "Published boot date: boot_time={}, uptime={}s -> {}",
        boot_metrics.boot_time, boot_metrics.uptime_seconds, boot_state_topic
    );

    Ok(())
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
