use serde::Serialize;
use tracing::{debug, warn};

#[derive(Debug, Serialize)]
pub struct SmartctlDiskInfo {
    pub device: String,
    pub model: String,
    pub serial: String,
    pub temperature: Option<f32>,
    pub health_status: String,
    pub reallocated_sectors: u64,
    pub current_pending_sector: u64,
    pub offline_uncorrectable: u64,
    pub wear_leveling_count: Option<u32>,
    pub total_written: Option<u64>,
    pub power_on_hours: u64,
    pub read_errors: u64,
    pub write_errors: u64,
}

pub fn collect_smartctl_metrics(devices: &[String]) -> Vec<SmartctlDiskInfo> {
    let mut results = Vec::new();

    for device in devices {
        match collect_smartctl_for_device(device) {
            Ok(info) => results.push(info),
            Err(e) => {
                warn!("Failed to collect smartctl data for {}: {}", device, e);
            }
        }
    }

    debug!("Smartctl metrics: {} disks collected", results.len());
    results
}

fn collect_smartctl_for_device(device: &str) -> anyhow::Result<SmartctlDiskInfo> {
    // Run smartctl command
    let output = std::process::Command::new("smartctl")
        .args(["-A", &format!("/dev/{}", device)])
        .output()?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(anyhow::anyhow!(
            "smartctl failed for /dev/{}: {}",
            device,
            stderr
        ));
    }

    let stdout = String::from_utf8_lossy(&output.stdout);

    // Parse the output
    let mut model = String::new();
    let mut serial = String::new();
    let mut health_status = String::new();
    let mut temperature: Option<f32> = None;
    let mut power_on_hours: u64 = 0;
    let mut reallocated_sectors: u64 = 0;
    let mut current_pending_sector: u64 = 0;
    let mut offline_uncorrectable: u64 = 0;
    let mut wear_leveling_count: Option<u32> = None;
    let mut total_written: Option<u64> = None;
    let mut read_errors: u64 = 0;
    let mut write_errors: u64 = 0;

    // Parse IDENTIFY DEVICE information
    for line in stdout.lines() {
        let line = line.trim();

        if line.contains("Model Family:") {
            if let Some(model_name) = line.split(':').nth(1) {
                model = model_name.trim().to_string();
            }
        } else if line.contains("Model Number:") {
            if let Some(model_num) = line.split(':').nth(1) {
                model = format!(
                    "{}{}",
                    if model.is_empty() { "" } else { " - " },
                    model_num.trim()
                );
            }
        } else if line.contains("Serial Number:") {
            if let Some(sn) = line.split(':').nth(1) {
                serial = sn.trim().to_string();
            }
        } else if line.contains("SMART overall-health") {
            if line.contains("PASSED") {
                health_status = "PASSED".to_string();
            } else if line.contains("FAILED") {
                health_status = "FAILED".to_string();
            }
        } else if line.contains("Temperature_Celsius") || line.contains("Temperature") {
            if let Some(val) = parse_smart_value(line) {
                temperature = Some(val as f32);
            }
        } else if line.contains("Power_On_Hours") {
            if let Some(val) = parse_smart_value(line) {
                power_on_hours = val as u64;
            }
        } else if line.contains("Reallocated_Sector_Ct") {
            if let Some(val) = parse_smart_value(line) {
                reallocated_sectors = val as u64;
            }
        } else if line.contains("Current_Pending_Sector") {
            if let Some(val) = parse_smart_value(line) {
                current_pending_sector = val as u64;
            }
        } else if line.contains("Offline_Uncorrectable") {
            if let Some(val) = parse_smart_value(line) {
                offline_uncorrectable = val as u64;
            }
        } else if line.contains("Wear_Leveling_Count") {
            if let Some(val) = parse_smart_value(line) {
                wear_leveling_count = Some(val as u32);
            }
        } else if line.contains("NVMe_Wear_Leveling") || line.contains("Media_Wearout_Indicator") {
            if let Some(val) = parse_smart_value(line) {
                wear_leveling_count = Some(val as u32);
            }
        } else if line.contains("Data_Units_Written") || line.contains("Lifetime_Written_Words") {
            if let Some(val) = parse_smart_value(line) {
                total_written = Some(val as u64);
            }
        } else if line.contains("Reported_Uncorrect") {
            if let Some(val) = parse_smart_value(line) {
                read_errors = val as u64;
            }
        } else if line.contains("Command_Timeout") {
            if let Some(val) = parse_smart_value(line) {
                write_errors = val as u64;
            }
        }
    }

    Ok(SmartctlDiskInfo {
        device: device.to_string(),
        model: if model.is_empty() {
            "Unknown".to_string()
        } else {
            model
        },
        serial: if serial.is_empty() {
            "Unknown".to_string()
        } else {
            serial
        },
        temperature,
        health_status: if health_status.is_empty() {
            "UNKNOWN".to_string()
        } else {
            health_status
        },
        reallocated_sectors,
        current_pending_sector,
        offline_uncorrectable,
        wear_leveling_count,
        total_written,
        power_on_hours,
        read_errors,
        write_errors,
    })
}

fn parse_smart_value(line: &str) -> Option<f64> {
    let parts: Vec<&str> = line.split_whitespace().collect();
    // SMART attribute format: ID  ATTRIBUTE_NAME  FLAG  VALUE  WORST  THRESH  TYPE  UPDATED  FAILED  RAW_VALUE
    // RAW_VALUE is typically the last field
    if parts.len() >= 10 {
        // Skip ID, name, flag, value, worst, thresh, type, updated, failed
        // RAW_VALUE is the last field
        parts.last().and_then(|v| v.parse::<f64>().ok())
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_smart_value() {
        // SMART attribute format: ID ATTRIBUTE_NAME FLAG VALUE WORST THRESH TYPE UPDATED FAILED RAW_VALUE
        let line = "1 Raw_Read_Error_Rate 0x002f 200 050 051 Pre-fail Always - 0";
        let val = parse_smart_value(line);
        assert_eq!(val, Some(0.0));

        let line2 = "5 Reallocated_Sector_Ct 0x0033 200 000 051 Pre-fail Always - 0";
        let val2 = parse_smart_value(line2);
        assert_eq!(val2, Some(0.0));
    }

    #[test]
    fn test_collect_smartctl_metrics_no_devices() {
        let results = collect_smartctl_metrics(&[]);
        assert!(results.is_empty());
    }
}
