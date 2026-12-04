use serde::Serialize;
use tracing::debug;

#[derive(Debug, Serialize)]
pub struct DiskSpaceMetrics {
    pub mountpoint: String,
    pub total: u64,
    pub used: u64,
    pub available: u64,
    pub used_percent: f32,
}

#[derive(Debug, Serialize)]
pub struct DiskSpaceCollection {
    pub disks: Vec<DiskSpaceMetrics>,
}

pub fn collect_disk_space_metrics() -> DiskSpaceCollection {
    let mut disks = Vec::new();

    // Use /proc/mounts on Linux to get mounted filesystems
    let mounts = match read_mounts() {
        Ok(m) => m,
        Err(e) => {
            debug!("Failed to read mounts: {}", e);
            return DiskSpaceCollection { disks: Vec::new() };
        }
    };

    for mount in &mounts {
        let fs_type = &mount.fs_type;
        // Skip virtual/overlay filesystems
        if is_virtual_fs(fs_type) {
            continue;
        }

        let total = mount.block_size as u64 * mount.blocks as u64;
        let available = mount.block_size as u64 * mount.bavail as u64;
        let used = total.saturating_sub(available);
        let used_percent = if total > 0 {
            (used as f64 / total as f64 * 100.0).round() * 10.0 / 10.0
        } else {
            0.0
        };

        disks.push(DiskSpaceMetrics {
            mountpoint: mount.mountpoint.clone(),
            total,
            used,
            available,
            used_percent: used_percent as f32,
        });
    }

    debug!("Disk space metrics: {} disks collected", disks.len());
    DiskSpaceCollection { disks }
}

fn is_virtual_fs(fs_type: &str) -> bool {
    matches!(
        fs_type,
        "proc"
            | "sysfs"
            | "devpts"
            | "devtmpfs"
            | "tmpfs"
            | "debugfs"
            | "tracefs"
            | "cgroup"
            | "cgroup2"
            | "pstore"
            | "securityfs"
            | "mqueue"
            | "hugetlbfs"
            | "configfs"
            | "binfmt_misc"
            | "autofs"
            | "fusectl"
    )
}

#[derive(Debug)]
struct MountInfo {
    mountpoint: String,
    fs_type: String,
    block_size: u64,
    blocks: u64,
    bavail: u64,
}

fn read_mounts() -> anyhow::Result<Vec<MountInfo>> {
    let content = std::fs::read_to_string("/proc/mounts")?;
    let mut mounts = Vec::new();

    for line in content.lines() {
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() < 4 {
            continue;
        }

        let mountpoint = parts[1].to_string();
        let fs_type = parts[2].to_string();

        // Skip virtual filesystems
        if is_virtual_fs(&fs_type) {
            continue;
        }

        // Try to get disk usage via statvfs
        if let Ok(stat) = statvfs(&mountpoint) {
            mounts.push(MountInfo {
                mountpoint,
                fs_type,
                block_size: stat.f_bsize,
                blocks: stat.f_blocks,
                bavail: stat.f_bavail,
            });
        }
    }

    Ok(mounts)
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
struct Statvfs {
    f_bsize: u64,
    f_frsize: u64,
    f_blocks: u64,
    f_bfree: u64,
    f_bavail: u64,
    f_files: u64,
    f_ffree: u64,
    f_favail: u64,
    f_fsid: u64,
    f_flag: i64,
    f_namemax: u64,
}

fn statvfs(path: &str) -> anyhow::Result<Statvfs> {
    use std::ffi::CString;

    let c_path = CString::new(path)?;
    let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };

    // Safety: statvfs is a standard C syscall
    let ret = unsafe { libc::statvfs(c_path.as_ptr(), &mut stat) };
    if ret != 0 {
        return Err(anyhow::anyhow!("statvfs failed for {}", path));
    }

    Ok(Statvfs {
        f_bsize: stat.f_bsize,
        f_frsize: stat.f_frsize,
        f_blocks: stat.f_blocks,
        f_bfree: stat.f_bfree,
        f_bavail: stat.f_bavail,
        f_files: stat.f_files,
        f_ffree: stat.f_ffree,
        f_favail: stat.f_favail,
        f_fsid: stat.f_fsid,
        f_flag: stat.f_flag as i64,
        f_namemax: stat.f_namemax,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_disk_space_metrics_collect() {
        let collection = collect_disk_space_metrics();
        // At least root filesystem should be present
        assert!(
            !collection.disks.is_empty(),
            "Should collect at least some disk metrics"
        );
    }
}
