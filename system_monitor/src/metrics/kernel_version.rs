use serde::Serialize;
use tracing::debug;

#[derive(Debug, Serialize)]
pub struct KernelVersionMetrics {
    pub version: String,
    pub release: String,
    pub build_date: String,
    pub arch: String,
}

/// Collect kernel version information from /proc/version.
pub fn collect_kernel_version_metrics() -> KernelVersionMetrics {
    let content = match std::fs::read_to_string("/proc/version") {
        Ok(c) => c,
        Err(e) => {
            debug!("Failed to read /proc/version: {}", e);
            return KernelVersionMetrics {
                version: "unknown".to_string(),
                release: "unknown".to_string(),
                build_date: "unknown".to_string(),
                arch: "unknown".to_string(),
            };
        }
    };

    parse_kernel_version(&content)
}

fn parse_kernel_version(content: &str) -> KernelVersionMetrics {
    let mut version = "unknown".to_string();
    let mut release = "unknown".to_string();
    let mut build_date = "unknown".to_string();
    let mut arch = "unknown".to_string();

    // Extract version: "Linux version X.Y.Z-..."
    if let Some(pos) = content.find("Linux version ") {
        let rest = &content[pos + 14..];
        let end = rest.find(' ').unwrap_or(rest.len());
        version = rest[..end].trim().to_string();
        release = version.clone();
    }

    // Extract build date: "GNU/Linux ... built by ... on ..."
    if let Some(pos) = content.find("built by ") {
        let rest = &content[pos + 9..];
        if let Some(on_pos) = rest.find(" on ") {
            let date_part = &rest[on_pos + 4..];
            let end = date_part.find(',').unwrap_or(date_part.len());
            build_date = date_part[..end].trim().to_string();
        }
    }

    // Extract architecture: "GCC version ... # ... SMP # ... GNU/Linux" or "arch="
    if let Some(arch_pos) = content.find("arch=") {
        let rest = &content[arch_pos + 5..];
        let end = rest.find(' ').unwrap_or(rest.len());
        arch = rest[..end].trim().to_string();
    } else if let Some(gcc_pos) = content.find("GCC version ") {
        let rest = &content[gcc_pos..];
        if let Some(hash_pos) = rest.find('#') {
            let before_hash = &rest[..hash_pos];
            // Architecture is often near the end before the build info
            if let Some(smp_pos) = before_hash.rfind("SMP") {
                let smp_part = &before_hash[smp_pos..];
                if let Some(end) = smp_part.find(' ') {
                    arch = smp_part[..end].trim().to_string();
                }
            }
        }
    }

    KernelVersionMetrics {
        version,
        release,
        build_date,
        arch,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_kernel_version_basic() {
        let input = "Linux version 5.15.0-91-generic (buildd@lcy02-amd64-040) (gcc-12 (Ubuntu 12.3.0-1ubuntu1~22.04) 12.3.0, GNU ld (GNU Binutils for Ubuntu) 2.40) #101-Ubuntu SMP Thu Nov 16 14:02:35 UTC 2023 GNU/Linux";
        let metrics = parse_kernel_version(input);
        assert_eq!(metrics.version, "5.15.0-91-generic");
        assert_eq!(metrics.release, "5.15.0-91-generic");
    }

    #[test]
    fn test_parse_kernel_version_empty() {
        let metrics = parse_kernel_version("");
        assert_eq!(metrics.version, "unknown");
        assert_eq!(metrics.release, "unknown");
        assert_eq!(metrics.build_date, "unknown");
        assert_eq!(metrics.arch, "unknown");
    }

    #[test]
    fn test_collect_kernel_version_metrics() {
        let metrics = collect_kernel_version_metrics();
        assert!(!metrics.version.is_empty() && metrics.version != "unknown");
    }
}
