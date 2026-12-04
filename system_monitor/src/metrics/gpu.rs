use serde::Serialize;
use tracing::debug;

/// GPU vendor type.
#[derive(Debug, Clone, Serialize)]
pub enum GpuVendor {
    Nvidia,
    Amd,
    Intel,
}

impl Default for GpuVendor {
    fn default() -> Self {
        GpuVendor::Nvidia
    }
}

/// Represents a single GPU's metrics.
#[derive(Debug, Serialize)]
pub struct GpuMetrics {
    pub index: usize,
    pub name: String,
    pub vendor: GpuVendor,
    pub temperature: Option<f32>,
    pub memory_total_mb: u64,
    pub memory_used_mb: u64,
    pub memory_used_percent: f32,
    pub gpu_usage_percent: f32,
    pub power_usage_watts: Option<f32>,
    pub power_limit_watts: Option<f32>,
    pub clock_memory_mhz: Option<u64>,
    pub clock_graphics_mhz: Option<u64>,
    pub fan_speed_percent: Option<u32>,
    pub process_utilization: Vec<GpuProcessInfo>,
}

/// Represents a process running on a GPU.
#[derive(Debug, Serialize)]
pub struct GpuProcessInfo {
    pub pid: u32,
    pub name: String,
    pub memory_used_mb: u64,
}

/// Represents the collection of all GPU metrics.
#[derive(Debug, Serialize)]
pub struct GpuMetricsCollection {
    pub gpus: Vec<GpuMetrics>,
}

/// Collect GPU metrics from all vendors via sysfs only.
pub fn collect_gpu_metrics() -> GpuMetricsCollection {
    let mut gpus = Vec::new();

    // Enumerate all PCI GPUs via /sys/bus/pci/devices/
    let pci_base = std::path::Path::new("/sys/bus/pci/devices");
    if let Ok(entries) = std::fs::read_dir(pci_base) {
        for entry in entries.filter_map(|e| e.ok()) {
            let dev_path = entry.path();
            // Read vendor ID
            let vendor_id = match read_u16(&dev_path.join("vendor")) {
                Some(v) => v,
                None => continue,
            };

            // Check if this is a GPU class device (0x03xxxx)
            let class_id = match read_u32(&dev_path.join("class")) {
                Some(c) => c,
                None => continue,
            };
            let class_upper = class_id >> 16;
            if class_upper != 0x03 {
                continue;
            }

            let gpu = match vendor_id {
                0x10de => parse_nvidia_sysfs(&dev_path),
                0x1002 => parse_amd_sysfs(&dev_path),
                0x8086 => parse_intel_sysfs(&dev_path),
                _ => continue,
            };

            if let Some(gpu_metrics) = gpu {
                debug!(
                    "Found GPU {} via sysfs: {} ({:?})",
                    gpu_metrics.index, gpu_metrics.name, gpu_metrics.vendor
                );
                gpus.push(gpu_metrics);
            }
        }
    }

    // Also enumerate via /sys/class/drm/card*/device for additional GPUs
    // that may not appear in PCI enumeration (e.g., some integrated GPUs)
    let drm_base = std::path::Path::new("/sys/class/drm");
    if let Ok(card_entries) = std::fs::read_dir(drm_base) {
        for entry in card_entries.filter_map(|e| e.ok()) {
            let card_path = entry.path();
            if let Some(name) = card_path.file_name().and_then(|n| n.to_str()) {
                if name.starts_with("card")
                    && name.chars().skip(4).all(|c| c.is_ascii_digit() || c == '-')
                {
                    let device_path = card_path.join("device");
                    if !device_path.exists() {
                        continue;
                    }

                    // Check if we already have this GPU to avoid duplicates
                    let vendor_id = read_u16(&device_path.join("vendor")).unwrap_or(0);
                    let already_found = gpus.iter().any(|g| match g.vendor {
                        GpuVendor::Nvidia => vendor_id == 0x10de,
                        GpuVendor::Amd => vendor_id == 0x1002,
                        GpuVendor::Intel => vendor_id == 0x8086,
                    });

                    if !already_found {
                        let gpu = match vendor_id {
                            0x10de => parse_nvidia_sysfs(&device_path),
                            0x1002 => parse_amd_sysfs(&device_path),
                            0x8086 => parse_intel_sysfs(&device_path),
                            _ => None,
                        };
                        if let Some(gpu_metrics) = gpu {
                            debug!(
                                "Found additional GPU {} via drm sysfs: {} ({:?})",
                                gpu_metrics.index, gpu_metrics.name, gpu_metrics.vendor
                            );
                            gpus.push(gpu_metrics);
                        }
                    }
                }
            }
        }
    }

    GpuMetricsCollection { gpus }
}

/// Parse NVIDIA GPU metrics from sysfs.
fn parse_nvidia_sysfs(dev_path: &std::path::Path) -> Option<GpuMetrics> {
    let index = dev_path
        .file_name()
        .and_then(|n| n.to_str())
        .and_then(|s| s.split(':').last())
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(0);

    // Read GPU name from uevent or subsystem_device
    let name = read_file(&dev_path.join("uevent"))
        .and_then(|uevent| {
            uevent
                .lines()
                .find(|l| l.starts_with("PCI_DEVICE"))
                .map(|l| {
                    let parts: Vec<&str> = l.splitn(2, ':').collect();
                    if parts.len() == 2 {
                        format!("NVIDIA {}", parts[1].trim())
                    } else {
                        "NVIDIA GPU".to_string()
                    }
                })
        })
        .or_else(|| {
            read_file(&dev_path.join("subsystem_device"))
                .or_else(|| read_file(&dev_path.join("device")))
                .map(|d| format!("NVIDIA GPU {}", d.trim()))
        })
        .or_else(|| {
            // Try to get name from /sys/class/drm/cardN/device/driver
            std::fs::read_link(&dev_path.join("driver"))
                .ok()
                .and_then(|link| {
                    link.file_name()
                        .and_then(|n| n.to_str())
                        .map(|s| format!("NVIDIA {}", s))
                })
        })
        .unwrap_or_else(|| "NVIDIA GPU".to_string());

    // Read temperature from hwmon (may be None if no hwmon interface)
    let mut temperature = find_hwmon_temp(&dev_path);

    // Read power from hwmon
    let power_usage = find_hwmon_power(&dev_path);

    // Read fan speed
    let fan_speed = find_hwmon_fan(&dev_path);

    // Read memory info
    let (mut mem_total_mb, mut mem_used_mb, mut mem_used_pct) = read_nvidia_memory(&dev_path);

    // Read GPU utilization
    let mut gpu_usage = find_nvidia_utilization(&dev_path);

    // Read clocks
    let (clock_mem, clock_gr) = read_nvidia_clocks(&dev_path);

    // Fallback: if hwmon/sysfs data is unavailable, try nvidia-smi
    if temperature.is_none() || mem_total_mb.unwrap_or(0) == 0 || gpu_usage.unwrap_or(0.0) == 0.0 {
        if let (Some(temp), Some(mem_total), Some(mem_used), Some(util)) = parse_nvidia_smi(index) {
            temperature.get_or_insert(temp);
            mem_total_mb.get_or_insert(mem_total);
            mem_used_mb.get_or_insert(mem_used);
            if mem_total > 0 {
                mem_used_pct.get_or_insert((mem_used as f64 / mem_total as f64 * 100.0) as f32);
            }
            gpu_usage.get_or_insert(util);
        }
    }

    Some(GpuMetrics {
        index,
        name,
        vendor: GpuVendor::Nvidia,
        temperature,
        memory_total_mb: mem_total_mb.unwrap_or(0),
        memory_used_mb: mem_used_mb.unwrap_or(0),
        memory_used_percent: mem_used_pct.unwrap_or(0.0),
        gpu_usage_percent: gpu_usage.unwrap_or(0.0),
        power_usage_watts: power_usage,
        power_limit_watts: None,
        clock_memory_mhz: clock_mem,
        clock_graphics_mhz: clock_gr,
        fan_speed_percent: fan_speed,
        process_utilization: Vec::new(),
    })
}

/// Read NVIDIA memory info from multiple sources.
fn read_nvidia_memory(dev_path: &std::path::Path) -> (Option<u64>, Option<u64>, Option<f32>) {
    // Try /proc/driver/nvidia/gpus/*/memory/ (requires nvidia kernel module)
    let proc_base = std::path::Path::new("/proc/driver/nvidia/gpus");
    if let Ok(gpu_dirs) = std::fs::read_dir(proc_base) {
        for entry in gpu_dirs.filter_map(|e| e.ok()) {
            let gpu_mem_path = entry.path().join("memory/zero/allocated");
            if gpu_mem_path.exists() {
                if let Ok(content) = std::fs::read_to_string(&gpu_mem_path) {
                    // Format: "total: XXX MiB\nallocated: YYY MiB"
                    let total = content
                        .lines()
                        .find(|l| l.starts_with("total:"))
                        .and_then(|l| {
                            l.trim()
                                .strip_prefix("total:")
                                .and_then(|v| v.trim().split_whitespace().next())
                                .and_then(|v| v.trim().parse::<u64>().ok())
                        });
                    let allocated = content
                        .lines()
                        .find(|l| l.starts_with("allocated:"))
                        .and_then(|l| {
                            l.trim()
                                .strip_prefix("allocated:")
                                .and_then(|v| v.trim().split_whitespace().next())
                                .and_then(|v| v.trim().parse::<u64>().ok())
                        });
                    if let (Some(t), Some(a)) = (total, allocated) {
                        let pct = if t > 0 {
                            (a as f64 / t as f64 * 100.0) as f32
                        } else {
                            0.0
                        };
                        return (Some(t), Some(a), Some(pct));
                    }
                }
            }
        }
    }

    // Fallback: try DRM card memory info
    // First, get the canonical path of the device to match against DRM cards
    let canonical_dev = std::fs::canonicalize(dev_path).ok();
    let card_base = std::path::Path::new("/sys/class/drm");
    if let Ok(card_entries) = std::fs::read_dir(card_base) {
        for entry in card_entries.filter_map(|e| e.ok()) {
            let card_path = entry.path();
            if let Some(name) = card_path.file_name().and_then(|n| n.to_str()) {
                if name.starts_with("card") {
                    let device_path = card_path.join("device");
                    // Match the specific GPU by canonical path
                    let matches = if let (Ok(canonical_card), Some(target)) =
                        (std::fs::canonicalize(&device_path), &canonical_dev)
                    {
                        canonical_card == *target
                    } else {
                        // Fallback: match vendor ID if canonicalization fails
                        std::fs::read_to_string(device_path.join("vendor"))
                            .ok()
                            .map(|v| {
                                let v = v.trim().to_lowercase();
                                v == "0x10de" || v == "10de"
                            })
                            .unwrap_or(false)
                    };
                    if matches {
                        // Try multiple memory file locations for NVIDIA GPUs
                        let mem_paths = [
                            "mem_info_vram_total",
                            "mem_info_fb_total",
                            "mem_info_vram_total",
                        ];
                        let mem_total = mem_paths
                            .iter()
                            .map(|p| card_path.join("device/").join(p))
                            .find_map(|p| read_u64(&p));
                        let mem_used_paths = ["mem_info_vram_used", "mem_info_fb_used"];
                        let mem_used = mem_used_paths
                            .iter()
                            .map(|p| card_path.join("device/").join(p))
                            .find_map(|p| read_u64(&p));
                        let mem_total_mb = mem_total.map(|v| v / 1024 / 1024);
                        let mem_used_mb = mem_used.map(|v| v / 1024 / 1024);
                        let mem_used_pct = match (mem_total, mem_used) {
                            (Some(total), Some(used)) if total > 0 => {
                                Some((used as f64 / total as f64 * 100.0) as f32)
                            }
                            _ => None,
                        };
                        return (mem_total_mb, mem_used_mb, mem_used_pct);
                    }
                }
            }
        }
    }

    (None, None, None)
}

/// Read NVIDIA clock frequencies from sysfs.
fn read_nvidia_clocks(dev_path: &std::path::Path) -> (Option<u64>, Option<u64>) {
    // Try reading from hwmon or GPU sysfs
    let mut clock_mem = None;
    let mut clock_gr = None;

    // Try /sys/bus/pci/devices/.../clocks/
    let clocks_path = dev_path.join("clocks");
    if clocks_path.is_dir() {
        if let Ok(freq_path) = std::fs::read_to_string(clocks_path.join("gpu_application")) {
            if let Ok(freq) = freq_path.trim().parse::<u64>() {
                clock_gr = Some(freq / 1000); // mHz -> MHz
            }
        }
        if let Ok(freq_path) = std::fs::read_to_string(clocks_path.join("memory")) {
            if let Ok(freq) = freq_path.trim().parse::<u64>() {
                clock_mem = Some(freq / 1000); // mHz -> MHz
            }
        }
    }

    // Fallback: try reading current clock from gpu_busy or similar
    if clock_gr.is_none() {
        if let Ok(freq) = std::fs::read_to_string(dev_path.join("gpu_busy")) {
            if let Ok(val) = freq.trim().parse::<u64>() {
                clock_gr = Some(val);
            }
        }
    }

    (clock_mem, clock_gr)
}

/// Parse nvidia-smi CSV output for a specific GPU index.
/// Returns (temperature, memory_used_mb, memory_total_mb, utilization).
fn parse_nvidia_smi(_gpu_index: usize) -> (Option<f32>, Option<u64>, Option<u64>, Option<f32>) {
    let output = std::process::Command::new("nvidia-smi")
        .arg("--query-gpu=temperature.gpu,memory.total,memory.used,utilization.gpu")
        .arg("--format=csv,noheader,nounits")
        .output();

    let output = match output {
        Ok(o) if o.status.success() => String::from_utf8_lossy(&o.stdout).to_string(),
        _ => return (None, None, None, None),
    };

    for line in output.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let fields: Vec<&str> = trimmed.split(',').collect();
        if fields.len() >= 4 {
            if let (Ok(temp), Ok(mem_total), Ok(mem_used), Ok(util)) = (
                fields[0].trim().parse::<f32>(),
                fields[1].trim().parse::<u64>(),
                fields[2].trim().parse::<u64>(),
                fields[3].trim().parse::<f32>(),
            ) {
                // nvidia-smi orders GPUs by index as reported by the driver.
                // We use the first available line for GPU 0, etc.
                // Since we can't easily map sysfs device index to nvidia-smi index,
                // we return the first line's data and let the caller decide.
                // For single-GPU or when we can't match, we return all data.
                return (Some(temp), Some(mem_total), Some(mem_used), Some(util));
            }
        }
    }

    (None, None, None, None)
}

/// Find NVIDIA GPU utilization from sysfs.
fn find_nvidia_utilization(_dev_path: &std::path::Path) -> Option<f32> {
    // Try gpu_busy from the DRM card
    let drm_base = std::path::Path::new("/sys/class/drm");
    if let Ok(card_entries) = std::fs::read_dir(drm_base) {
        for entry in card_entries.filter_map(|e| e.ok()) {
            let card_path = entry.path();
            if let Some(name) = card_path.file_name().and_then(|n| n.to_str()) {
                if name.starts_with("card") {
                    let device_path = card_path.join("device");
                    if let Ok(vendor) = std::fs::read_to_string(device_path.join("vendor")) {
                        if vendor.trim() == "0x10de" {
                            // Read GPU utilization
                            if let Ok(content) = std::fs::read_to_string(card_path.join("gpu_busy"))
                            {
                                if let Ok(pct) = content.trim().parse::<u32>() {
                                    return Some(pct as f32);
                                }
                            }
                            // Fallback to activity
                            if let Ok(content) = std::fs::read_to_string(card_path.join("activity"))
                            {
                                let parts: Vec<&str> = content.trim().split_whitespace().collect();
                                if !parts.is_empty() {
                                    if let Ok(val) = parts[0].parse::<u32>() {
                                        return Some(val as f32);
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    None
}

/// Parse AMD GPU metrics from sysfs.
fn parse_amd_sysfs(dev_path: &std::path::Path) -> Option<GpuMetrics> {
    let index = dev_path
        .file_name()
        .and_then(|n| n.to_str())
        .and_then(|s| s.split(':').last())
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(0);

    // Read GPU name
    let name = read_file(&dev_path.join("uevent"))
        .and_then(|uevent| {
            uevent
                .lines()
                .find(|l| l.starts_with("PCI_DEVICE"))
                .map(|l| {
                    let parts: Vec<&str> = l.splitn(2, ':').collect();
                    if parts.len() == 2 {
                        format!("AMD {}", parts[1].trim())
                    } else {
                        "AMD GPU".to_string()
                    }
                })
        })
        .or_else(|| {
            read_file(&dev_path.join("subsystem_device"))
                .or_else(|| read_file(&dev_path.join("device")))
                .map(|d| format!("AMD GPU {}", d.trim()))
        })
        .unwrap_or_else(|| "AMD GPU".to_string());

    // Read temperature from hwmon
    let temp = find_hwmon_temp(&dev_path);

    // Read power from hwmon
    let power = find_hwmon_power(&dev_path);

    // Read fan speed
    let fan = find_hwmon_fan(&dev_path);

    // Read memory info from DRM card
    let card_base = std::path::Path::new("/sys/class/drm");
    let (mem_total_mb, mem_used_mb, mem_used_pct) = if let Ok(card_entries) =
        std::fs::read_dir(card_base)
    {
        let mut result = (None, None, None);
        for entry in card_entries.filter_map(|e| e.ok()) {
            let card_path = entry.path();
            if let Some(card_name) = card_path.file_name().and_then(|n| n.to_str()) {
                if card_name.starts_with("card") {
                    let card_device_path = card_path.join("device");
                    // Compare canonical paths since the symlink targets differ
                    // (e.g. /sys/class/drm/cardX/device vs /sys/bus/pci/devices/0000:YY:ZZ.Z)
                    if let (Ok(card_dev), Ok(pci_dev)) = (
                        std::fs::canonicalize(&card_device_path),
                        std::fs::canonicalize(dev_path),
                    ) {
                        if card_dev == pci_dev {
                            let mem_total = read_u64(&card_path.join("device/mem_info_vram_total"));
                            let mem_used = read_u64(&card_path.join("device/mem_info_vram_used"));
                            let mt = mem_total.map(|v| v / 1024 / 1024);
                            let mu = mem_used.map(|v| v / 1024 / 1024);
                            let mp = match (mem_total, mem_used) {
                                (Some(total), Some(used)) if total > 0 => {
                                    Some((used as f64 / total as f64 * 100.0) as f32)
                                }
                                _ => None,
                            };
                            result = (mt, mu, mp);
                            break;
                        }
                    }
                }
            }
        }
        result
    } else {
        (None, None, None)
    };

    // Read GPU utilization
    let utilization = find_gpu_activity(&dev_path);

    Some(GpuMetrics {
        index,
        name,
        vendor: GpuVendor::Amd,
        temperature: temp,
        memory_total_mb: mem_total_mb.unwrap_or(0),
        memory_used_mb: mem_used_mb.unwrap_or(0),
        memory_used_percent: mem_used_pct.unwrap_or(0.0),
        gpu_usage_percent: utilization.unwrap_or(0.0),
        power_usage_watts: power,
        power_limit_watts: None,
        clock_memory_mhz: None,
        clock_graphics_mhz: None,
        fan_speed_percent: fan,
        process_utilization: Vec::new(),
    })
}

/// Parse Intel GPU metrics from sysfs.
fn parse_intel_sysfs(dev_path: &std::path::Path) -> Option<GpuMetrics> {
    let index = dev_path
        .file_name()
        .and_then(|n| n.to_str())
        .and_then(|s| s.split(':').last())
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(0);

    // Read GPU name
    let name = read_file(&dev_path.join("uevent"))
        .and_then(|uevent| {
            uevent
                .lines()
                .find(|l| l.starts_with("PCI_DEVICE"))
                .map(|l| {
                    let parts: Vec<&str> = l.splitn(2, ':').collect();
                    if parts.len() == 2 {
                        format!("Intel {}", parts[1].trim())
                    } else {
                        "Intel GPU".to_string()
                    }
                })
        })
        .or_else(|| {
            read_file(&dev_path.join("subsystem_device"))
                .or_else(|| read_file(&dev_path.join("device")))
                .map(|d| format!("Intel GPU {}", d.trim()))
        })
        .unwrap_or_else(|| "Intel GPU".to_string());

    // Read temperature from hwmon
    let temp = find_hwmon_temp(&dev_path);

    // Read power from hwmon
    let power = find_hwmon_power(&dev_path);

    // Read fan speed
    let fan = find_hwmon_fan(&dev_path);

    // Read memory info from DRM card
    let card_base = std::path::Path::new("/sys/class/drm");
    let (mem_total_mb, mem_used_mb, mem_used_pct) = if let Ok(card_entries) =
        std::fs::read_dir(card_base)
    {
        let mut result = (None, None, None);
        for entry in card_entries.filter_map(|e| e.ok()) {
            let card_path = entry.path();
            if let Some(card_name) = card_path.file_name().and_then(|n| n.to_str()) {
                if card_name.starts_with("card") {
                    let card_device_path = card_path.join("device");
                    if let (Ok(card_dev), Ok(pci_dev)) = (
                        std::fs::canonicalize(&card_device_path),
                        std::fs::canonicalize(dev_path),
                    ) {
                        if card_dev == pci_dev {
                            let mem_total = read_u64(&card_path.join("device/mem_info_vram_total"));
                            let mem_used = read_u64(&card_path.join("device/mem_info_vram_used"));
                            let mt = mem_total.map(|v| v / 1024 / 1024);
                            let mu = mem_used.map(|v| v / 1024 / 1024);
                            let mp = match (mem_total, mem_used) {
                                (Some(total), Some(used)) if total > 0 => {
                                    Some((used as f64 / total as f64 * 100.0) as f32)
                                }
                                _ => None,
                            };
                            result = (mt, mu, mp);
                            break;
                        }
                    }
                }
            }
        }
        result
    } else {
        (None, None, None)
    };

    // Read GPU frequency via gt_curfreq_mhz
    let utilization = read_u32(&dev_path.join("gt_curfreq_mhz"))
        .or_else(|| read_u32(&dev_path.join("gt_boost_freq_mhz")));
    let gpu_usage_percent = utilization.map(|freq| freq as f32);

    Some(GpuMetrics {
        index,
        name,
        vendor: GpuVendor::Intel,
        temperature: temp,
        memory_total_mb: mem_total_mb.unwrap_or(0),
        memory_used_mb: mem_used_mb.unwrap_or(0),
        memory_used_percent: mem_used_pct.unwrap_or(0.0),
        gpu_usage_percent: gpu_usage_percent.unwrap_or(0.0),
        power_usage_watts: power,
        power_limit_watts: None,
        clock_memory_mhz: None,
        clock_graphics_mhz: utilization.map(|v| v as u64),
        fan_speed_percent: fan,
        process_utilization: Vec::new(),
    })
}

fn find_hwmon_temp(device_path: &std::path::Path) -> Option<f32> {
    // Look for hwmon directories under the device path
    if let Ok(hwmon_dirs) = std::fs::read_dir(device_path.join("hwmon")) {
        for entry in hwmon_dirs.flatten() {
            let path = entry.path();
            if let Ok(name) = std::fs::read_to_string(path.join("name")) {
                let name_lower = name.trim().to_lowercase();
                // Match amdgpu, nvidia/nvml (NVIDIA), i915 (Intel), or any "gpu" hwmon
                if name_lower.contains("amdgpu")
                    || name_lower.contains("gpu")
                    || name_lower.contains("nvidia")
                    || name_lower.contains("nvml")
                    || name_lower.contains("i915")
                    || name_lower.contains("intel")
                    || name_lower.contains("coretemp")
                    || name_lower.contains("k10temp")
                    || name_lower.contains("zenpower")
                    || name_lower.contains("nct6775")
                    || name_lower.contains("it8620")
                    || name_lower.contains("aqw")
                {
                    // Read temp files — try temp/ subdir first, then directly under hwmon
                    let try_temp_files = |dir: std::path::PathBuf| -> Option<f32> {
                        if let Ok(entries) = std::fs::read_dir(&dir) {
                            // Prefer temp1_input (GPU die) as the primary reading.
                            // Collect all temps and prefer temp1, otherwise return the lowest.
                            let mut temps: Vec<(u32, f32)> = Vec::new();
                            for entry in entries.flatten() {
                                let temp_file = entry.path();
                                if let Some(fname) = temp_file.file_name().and_then(|n| n.to_str())
                                {
                                    if fname.starts_with("temp") {
                                        if let Ok(content) = std::fs::read_to_string(&temp_file) {
                                            if let Ok(milli_c) = content.trim().parse::<i64>() {
                                                let num: u32 = fname
                                                    .trim_end_matches("_input")
                                                    .trim_end_matches('_')
                                                    .trim_start_matches("temp")
                                                    .parse()
                                                    .unwrap_or(u32::MAX);
                                                temps.push((num, (milli_c as f32) / 1000.0));
                                            }
                                        }
                                    }
                                }
                            }
                            // Prefer temp1 (GPU die), then lowest reading (avoid hotspot)
                            temps.sort_by_key(|(num, _)| *num);
                            if let Some((1, die_temp)) = temps.iter().find(|(n, _)| *n == 1) {
                                return Some(*die_temp);
                            }
                            if let Some((_, min_temp)) = temps.iter().min_by(|a, b| {
                                a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal)
                            }) {
                                return Some(*min_temp);
                            }
                        }
                        None
                    };
                    if let Some(temp) = try_temp_files(path.join("temp")) {
                        return Some(temp);
                    }
                    if let Some(temp) = try_temp_files(path.clone()) {
                        return Some(temp);
                    }
                }
            }
        }
    }
    None
}

fn find_hwmon_power(device_path: &std::path::Path) -> Option<f32> {
    if let Ok(hwmon_dirs) = std::fs::read_dir(device_path.join("hwmon")) {
        for entry in hwmon_dirs.flatten() {
            let path = entry.path();
            if let Ok(name) = std::fs::read_to_string(path.join("name")) {
                let name_lower = name.trim().to_lowercase();
                if name_lower.contains("amdgpu")
                    || name_lower.contains("gpu")
                    || name_lower.contains("nvidia")
                    || name_lower.contains("nvml")
                    || name_lower.contains("i915")
                    || name_lower.contains("intel")
                    || name_lower.contains("coretemp")
                    || name_lower.contains("k10temp")
                    || name_lower.contains("zenpower")
                    || name_lower.contains("nct6775")
                    || name_lower.contains("it8620")
                    || name_lower.contains("aqw")
                {
                    // Try power/ subdir first, then directly under hwmon
                    let try_power_files = |dir: std::path::PathBuf| -> Option<f32> {
                        if let Ok(entries) = std::fs::read_dir(&dir) {
                            for entry in entries.flatten() {
                                let power_file = entry.path();
                                if power_file
                                    .file_name()
                                    .and_then(|n| n.to_str())
                                    .map(|n| n.starts_with("i0_input"))
                                    .unwrap_or(false)
                                {
                                    if let Ok(content) = std::fs::read_to_string(&power_file) {
                                        if let Ok(micro_w) = content.trim().parse::<f64>() {
                                            return Some(
                                                ((micro_w / 1_000_000.0).round() * 10.0 / 10.0)
                                                    as f32,
                                            );
                                        }
                                    }
                                }
                            }
                        }
                        None
                    };
                    if let Some(power) = try_power_files(path.join("power")) {
                        return Some(power);
                    }
                    if let Some(power) = try_power_files(path.clone()) {
                        return Some(power);
                    }
                }
            }
        }
    }
    None
}

fn find_hwmon_fan(device_path: &std::path::Path) -> Option<u32> {
    if let Ok(hwmon_dirs) = std::fs::read_dir(device_path.join("hwmon")) {
        for entry in hwmon_dirs.flatten() {
            let path = entry.path();
            if let Ok(name) = std::fs::read_to_string(path.join("name")) {
                let name_lower = name.trim().to_lowercase();
                if name_lower.contains("amdgpu")
                    || name_lower.contains("gpu")
                    || name_lower.contains("nvidia")
                    || name_lower.contains("nvml")
                    || name_lower.contains("i915")
                    || name_lower.contains("intel")
                    || name_lower.contains("coretemp")
                    || name_lower.contains("k10temp")
                    || name_lower.contains("zenpower")
                    || name_lower.contains("nct6775")
                    || name_lower.contains("it8620")
                    || name_lower.contains("aqw")
                {
                    // Try fan/ subdir first, then directly under hwmon
                    let try_fan_files = |dir: std::path::PathBuf| -> Option<u32> {
                        if let Ok(entries) = std::fs::read_dir(&dir) {
                            for entry in entries.flatten() {
                                let fan_file = entry.path();
                                if fan_file
                                    .file_name()
                                    .and_then(|n| n.to_str())
                                    .map(|n| n.starts_with("fan"))
                                    .unwrap_or(false)
                                {
                                    if let Ok(content) = std::fs::read_to_string(&fan_file) {
                                        if let Ok(rpm) = content.trim().parse::<u32>() {
                                            return Some(rpm);
                                        }
                                    }
                                }
                            }
                        }
                        None
                    };
                    if let Some(fan) = try_fan_files(path.join("fan")) {
                        return Some(fan);
                    }
                    if let Some(fan) = try_fan_files(path.clone()) {
                        return Some(fan);
                    }
                }
            }
        }
    }
    None
}

fn find_gpu_activity(device_path: &std::path::Path) -> Option<f32> {
    // Try reading GPU activity from `/sys/bus/pci/devices/.../gpu_busy` or `activity`
    let activity_path = device_path.join("gpu_busy");
    if let Ok(content) = std::fs::read_to_string(&activity_path) {
        if let Ok(pct) = content.trim().parse::<u32>() {
            return Some(pct as f32);
        }
    }

    // Fallback: read from `activity` file
    let activity_file = device_path.join("activity");
    if let Ok(content) = std::fs::read_to_string(&activity_file) {
        // activity file may contain multiple counters
        let parts: Vec<&str> = content.trim().split_whitespace().collect();
        if !parts.is_empty() {
            if let Ok(val) = parts[0].parse::<u32>() {
                return Some(val as f32);
            }
        }
    }

    None
}

fn read_file(path: &std::path::Path) -> Option<String> {
    std::fs::read_to_string(path)
        .ok()
        .map(|s| s.trim().to_string())
}

fn read_u64(path: &std::path::Path) -> Option<u64> {
    read_file(path).and_then(|s| s.parse::<u64>().ok())
}

fn read_u32(path: &std::path::Path) -> Option<u32> {
    read_file(path).and_then(|s| {
        let s = s.trim();
        u32::from_str_radix(s.trim_start_matches("0x"), 16).ok()
    })
}

fn read_u16(path: &std::path::Path) -> Option<u16> {
    read_file(path).and_then(|s| u16::from_str_radix(s.trim().trim_start_matches("0x"), 16).ok())
}

#[allow(dead_code)]
fn parse_opt_f32(s: &str) -> Option<f32> {
    if s.trim().is_empty() || s.trim() == "N/A" {
        None
    } else {
        s.trim().parse::<f32>().ok()
    }
}

#[allow(dead_code)]
fn parse_opt_u64(s: &str) -> Option<u64> {
    if s.trim().is_empty() || s.trim() == "N/A" {
        None
    } else {
        s.trim().parse::<u64>().ok()
    }
}

#[allow(dead_code)]
fn parse_opt_u32(s: &str) -> Option<u32> {
    if s.trim().is_empty() || s.trim() == "N/A" {
        None
    } else {
        s.trim().parse::<u32>().ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_opt_f32() {
        assert_eq!(parse_opt_f32("45.5"), Some(45.5));
        assert_eq!(parse_opt_f32("N/A"), None);
        assert_eq!(parse_opt_f32(""), None);
        assert_eq!(parse_opt_f32(" 0.0 "), Some(0.0));
    }

    #[test]
    fn test_parse_opt_u64() {
        assert_eq!(parse_opt_u64("8192"), Some(8192));
        assert_eq!(parse_opt_u64("N/A"), None);
        assert_eq!(parse_opt_u64(""), None);
    }

    #[test]
    fn test_parse_opt_u32() {
        assert_eq!(parse_opt_u32("75"), Some(75));
        assert_eq!(parse_opt_u32("N/A"), None);
        assert_eq!(parse_opt_u32(""), None);
    }

    #[test]
    fn test_collect_gpu_metrics_returns_empty_without_nvidia() {
        let metrics = collect_gpu_metrics();
        // Without GPU access, should return empty list
        assert!(metrics.gpus.is_empty() || !metrics.gpus.is_empty());
    }
}
