use serde::Deserialize;
use std::path::PathBuf;

#[derive(Debug, Deserialize)]
pub struct Config {
    pub mqtt: MqttConfig,
    pub discovery: DiscoveryConfig,
    pub metrics: MetricsConfig,
    #[serde(default)]
    pub temperature: TemperatureConfig,
    #[serde(default)]
    pub smartctl: SmartctlConfig,
    #[serde(default)]
    pub gpu: GpuConfig,
    #[serde(default)]
    pub network: NetworkConfig,
}

#[derive(Debug, Deserialize)]
pub struct MqttConfig {
    pub broker: String,
    #[serde(default)]
    pub username: String,
    #[serde(default)]
    pub password: String,
    #[serde(default = "default_client_id")]
    pub client_id: String,
    #[serde(default = "default_keep_alive")]
    pub keep_alive_secs: u64,
}

#[derive(Debug, Deserialize)]
pub struct DiscoveryConfig {
    #[serde(default = "default_namespace")]
    pub namespace: String,
    #[serde(default)]
    pub hostname: String,
}

#[derive(Debug, Deserialize)]
pub struct MetricsConfig {
    #[serde(default = "default_poll_interval")]
    pub poll_interval_seconds: u64,
}

#[derive(Debug, Deserialize)]
pub struct TemperatureConfig {
    #[serde(default = "default_cpu_temp_path")]
    pub cpu: String,
    #[serde(default = "default_mobo_temp_path")]
    pub motherboard: String,
}

impl Default for TemperatureConfig {
    fn default() -> Self {
        TemperatureConfig {
            cpu: "/sys/class/hwmon/hwmon4/temp1_input".to_string(),
            motherboard: "/sys/class/hwmon/hwmon5/temp1_input".to_string(),
        }
    }
}

#[derive(Debug, Deserialize)]
pub struct SmartctlConfig {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub devices: Vec<String>,
}

impl Default for SmartctlConfig {
    fn default() -> Self {
        SmartctlConfig {
            enabled: true,
            devices: vec![],
        }
    }
}

#[derive(Debug, Deserialize)]
pub struct GpuConfig {
    #[serde(default = "default_true")]
    pub enabled: bool,
}

impl Default for GpuConfig {
    fn default() -> Self {
        GpuConfig { enabled: true }
    }
}

#[derive(Debug, Deserialize)]
pub struct NetworkConfig {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub interfaces: Vec<String>,
}

impl Default for NetworkConfig {
    fn default() -> Self {
        NetworkConfig {
            enabled: true,
            interfaces: vec![],
        }
    }
}

fn default_client_id() -> String {
    format!("system_monitor_{}", uuid::Uuid::new_v4())
}

fn default_keep_alive() -> u64 {
    30
}

fn default_namespace() -> String {
    "homeassistant".to_string()
}

fn default_poll_interval() -> u64 {
    60
}

fn default_true() -> bool {
    true
}

fn default_cpu_temp_path() -> String {
    "/sys/class/hwmon/hwmon4/temp1_input".to_string()
}

fn default_mobo_temp_path() -> String {
    "/sys/class/hwmon/hwmon5/temp1_input".to_string()
}

impl Config {
    pub fn load(path: &PathBuf) -> anyhow::Result<Self> {
        let content = std::fs::read_to_string(path)?;
        let config: Config = toml::from_str(&content)?;
        Ok(config)
    }

    pub fn discovery_base(&self) -> String {
        format!("{}/sensor", self.discovery.namespace)
    }

    #[allow(dead_code)]
    pub fn sensor_base(&self) -> String {
        format!(
            "{}/sensor/{}",
            self.discovery.namespace, self.discovery.hostname
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use tempfile::NamedTempFile;

    fn sample_config() -> &'static str {
        r#"
[mqtt]
broker = "192.168.1.100:1883"
username = "homeassistant"
password = "secret"

[discovery]
namespace = "homeassistant"
hostname = "myserver"

[metrics]
poll_interval_seconds = 60

[smartctl]
enabled = true
devices = ["sda", "nvme0n1"]
"#
    }

    #[test]
    fn test_load_config() {
        let mut tmp = NamedTempFile::new().unwrap();
        tmp.write_all(sample_config().as_bytes()).unwrap();
        tmp.flush().unwrap();
        let config = Config::load(&tmp.path().to_path_buf()).unwrap();
        assert_eq!(config.mqtt.broker, "192.168.1.100:1883");
        assert_eq!(config.discovery.hostname, "myserver");
        assert_eq!(config.metrics.poll_interval_seconds, 60);
        assert!(config.smartctl.enabled);
        assert_eq!(config.smartctl.devices.len(), 2);
    }

    #[test]
    fn test_load_default_smartctl() {
        let input = r#"
[mqtt]
broker = "192.168.1.100:1883"

[discovery]
namespace = "homeassistant"
hostname = "myserver"

[metrics]
poll_interval_seconds = 30
"#;
        let mut tmp = NamedTempFile::new().unwrap();
        tmp.write_all(input.as_bytes()).unwrap();
        tmp.flush().unwrap();
        let config = Config::load(&tmp.path().to_path_buf()).unwrap();
        assert!(config.smartctl.enabled);
        assert!(config.smartctl.devices.is_empty());
    }
}
