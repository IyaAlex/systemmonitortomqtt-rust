use serde::Serialize;
use tracing::{debug, warn};

#[derive(Debug, Serialize)]
pub struct MdadmRaidInfo {
    pub name: String,
    pub level: String,
    pub state: String,
    pub active_devices: u64,
    pub working_devices: u64,
    pub failed_devices: u64,
    pub spare_devices: u64,
    pub size_kb: u64,
    pub component_size: u64,
    pub disks: Vec<String>,
}

/// Parse /proc/mdstat to collect RAID array metrics.
pub fn collect_mdadm_metrics() -> Vec<MdadmRaidInfo> {
    let content = match std::fs::read_to_string("/proc/mdstat") {
        Ok(c) => c,
        Err(e) => {
            warn!("Failed to read /proc/mdstat: {}", e);
            return Vec::new();
        }
    };

    parse_mdstat(&content)
}

fn parse_mdstat(content: &str) -> Vec<MdadmRaidInfo> {
    let mut results = Vec::new();
    let mut current_array: Option<MdadmRaidInfo> = None;

    for line in content.lines() {
        // Detect a new RAID array line: e.g. "md0 : active raid1 sda1[0] sdb1[1]"
        if let Some(array) = parse_array_line(line) {
            if let Some(prev) = current_array.take() {
                results.push(prev);
            }
            current_array = Some(array);
        } else if let Some(ref mut arr) = current_array {
            // Parse detail lines for working/failed/spare counts
            if let Some(counts) = parse_detail_line(line) {
                arr.working_devices = counts.working;
                arr.failed_devices = counts.failed;
                arr.spare_devices = counts.spare;
            }
            // Parse size line: "size=1953514360 (1.8 TiB)"
            if let Some(size) = parse_size(line) {
                arr.size_kb = size;
            }
            // Parse component size: "component size=512378590"
            if let Some(comp_size) = parse_component_size(line) {
                arr.component_size = comp_size;
            }
            // Parse state line: "state=active" or "state=degraded"
            if let Some(state) = parse_state(line) {
                arr.state = state;
            }
            // Parse disk list from the array header line (e.g. "active raid1 sda1[0] sdb1[1]")
            // already handled in parse_array_line
        }
    }

    if let Some(prev) = current_array.take() {
        results.push(prev);
    }

    debug!("Mdadm metrics: {} arrays collected", results.len());
    results
}

/// Parse a RAID array header line.
/// Examples:
///   "md0 : active raid1 sda1[0] sdb1[1]"
///   "md1 : inactive sda1[0] sdb1[1]"
///   "md2 : active raid5 sda1[0] sdb1[1] sdc1[3] sdd1[4]"
fn parse_array_line(line: &str) -> Option<MdadmRaidInfo> {
    let trimmed = line.trim();
    // Must contain " :" pattern for array definition
    if !trimmed.contains(" : ") {
        return None;
    }

    let parts: Vec<&str> = trimmed.split(" : ").collect();
    if parts.len() != 2 {
        return None;
    }

    let name = parts[0].trim().to_string();
    // Skip non-RAID lines like "Personalities : [raid1]" or "unused devices : ..."
    if !name.starts_with("md") {
        return None;
    }
    let rest = parts[1].trim();

    // Extract level from the rest: "active raid1 sda1[0] ..."
    let words: Vec<&str> = rest.split_whitespace().collect();
    if words.is_empty() {
        return None;
    }

    let state = words[0].to_string(); // active, inactive, recovering, etc.

    // Level is the second word: raid1, raid5, raid6, etc.
    let level = if words.len() > 1 && words[1].starts_with("raid") {
        words[1].to_string()
    } else {
        "unknown".to_string()
    };

    // Active devices count from the state line
    let active_devices = parse_active_devices(&state, &words);

    // Disks: everything after "active raid1" or "inactive raid1"
    let disks_start = if words.len() > 2 && words[1].starts_with("raid") {
        2
    } else {
        1
    };
    let disks: Vec<String> = words[disks_start..]
        .iter()
        .filter_map(|d| {
            // Remove bracket suffix: "sda1[0]" -> "sda1"
            if let Some(pos) = d.find('[') {
                Some(d[..pos].to_string())
            } else {
                Some(d.to_string())
            }
        })
        .filter(|d| !d.is_empty())
        .collect();

    Some(MdadmRaidInfo {
        name,
        level,
        state,
        active_devices,
        working_devices: 0,
        failed_devices: 0,
        spare_devices: 0,
        size_kb: 0,
        component_size: 0,
        disks,
    })
}

/// Parse the active devices count from the state.
/// For "active" state, count the number of disks.
/// For "active(auto-read-only)" or "active(degraded)", also count disks.
fn parse_active_devices(_state: &str, words: &[&str]) -> u64 {
    let disks_start = if words.len() > 1 && words[1].starts_with("raid") {
        2
    } else {
        1
    };
    if disks_start < words.len() {
        words[disks_start..].len() as u64
    } else {
        0
    }
}

/// Parse the detail line that shows working/failed/spare counts.
/// Examples:
///   "  [2/2] = [UU]"           (U=up, _=down format)
///   "  [4/3] = [UUU_]"         (U=up, _=down format)
///   "  [2/2] = [2/0]"          (numeric: [up/down])
fn parse_detail_line(line: &str) -> Option<DetailCounts> {
    let trimmed = line.trim();
    // Find first bracket pair: [active/total]
    let open1 = trimmed.find('[')?;
    let close1 = trimmed[open1..].find(']')?;
    let inner1 = &trimmed[open1 + 1..open1 + close1];
    let parts1: Vec<&str> = inner1.split('/').collect();
    // In [active/total], the second number is the working count
    let working = if parts1.len() >= 2 {
        parts1[1].parse::<u64>().ok()
    } else {
        None
    }?;

    // Find second bracket pair
    let rest_after_first = &trimmed[open1 + close1 + 1..];
    let open2 = rest_after_first.find('[')?;
    let close2 = rest_after_first[open2..].find(']')?;
    let inner2 = &rest_after_first[open2 + 1..open2 + close2];

    // Try numeric format first: [up/down]
    let parts2: Vec<&str> = inner2.split('/').collect();
    if parts2.len() >= 2 && parts2[0].parse::<u64>().is_ok() && parts2[1].parse::<u64>().is_ok() {
        // Numeric format: [up/down] where down = failed
        let failed = parts2[1].parse::<u64>().ok()?;
        return Some(DetailCounts {
            working,
            failed,
            spare: 0,
        });
    }

    // U/_ format: count '_' as failed
    let failed = inner2.chars().filter(|&c| c == '_').count() as u64;

    Some(DetailCounts {
        working,
        failed,
        spare: 0,
    })
}

struct DetailCounts {
    working: u64,
    failed: u64,
    spare: u64,
}

/// Parse size from a line like "size=1953514360 (1.8 TiB)"
fn parse_size(line: &str) -> Option<u64> {
    let trimmed = line.trim();
    // Match "size=" only when it's a standalone key (not part of "state=", "component size=", etc.)
    if let Some(pos) = trimmed.find("size=") {
        // Must be at start of line or preceded by a space
        let is_space_before = pos > 0 && trimmed.as_bytes()[pos - 1] == b' ';
        // Reject if preceded by a letter (e.g., "state=", "components size=")
        let preceded_by_letter = pos > 0 && trimmed.as_bytes()[pos - 1].is_ascii_alphabetic();
        if preceded_by_letter {
            return None;
        }
        // Reject if preceded by a space (that means it's "component size=")
        if is_space_before {
            return None;
        }
        let rest = &trimmed[pos + 5..];
        let end = rest
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(rest.len());
        rest[..end].parse::<u64>().ok()
    } else {
        None
    }
}

/// Parse component size from a line like "component size=512378590"
fn parse_component_size(line: &str) -> Option<u64> {
    let trimmed = line.trim();
    if let Some(pos) = trimmed.find("component size=") {
        let rest = &trimmed[pos + 15..];
        let end = rest
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(rest.len());
        rest[..end].parse::<u64>().ok()
    } else {
        None
    }
}

/// Parse state from a line like "state=active" or "state=degraded"
fn parse_state(line: &str) -> Option<String> {
    let trimmed = line.trim();
    if let Some(pos) = trimmed.find("state=") {
        let rest = &trimmed[pos + 6..];
        let end = rest.find(' ').unwrap_or(rest.len());
        Some(rest[..end].to_string())
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_mdstat_basic() {
        let input = r#"Personalities : [raid1] [raid6] [raid5] [raid4]
md0 : active raid1 sda1[0] sdb1[1]
      1953514360 blocks super 1.2 [2/2] [UU]

unused devices: <none>
"#;
        let results = parse_mdstat(input);
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].name, "md0");
        assert_eq!(results[0].level, "raid1");
        assert_eq!(results[0].state, "active");
        assert_eq!(results[0].active_devices, 2);
        assert_eq!(results[0].disks, vec!["sda1", "sdb1"]);
    }

    #[test]
    fn test_parse_mdstat_degraded() {
        let input = r#"Personalities : [raid1] [raid6] [raid5] [raid4]
md2 : active raid5 sda1[0] sdb1[1] sdc1[3] sdd1[4]
      5860447232 blocks level 5, 512k chunk, algorithm 2 [4/3] [UUU_]
      state=degraded
      component size=1953482411

unused devices: <none>
"#;
        let results = parse_mdstat(input);
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].name, "md2");
        assert_eq!(results[0].level, "raid5");
        assert_eq!(results[0].state, "degraded");
        assert_eq!(results[0].active_devices, 4);
        assert_eq!(results[0].working_devices, 3);
        assert_eq!(results[0].failed_devices, 1);
        assert_eq!(results[0].component_size, 1953482411);
    }

    #[test]
    fn test_parse_mdstat_multiple_arrays() {
        let input = r#"Personalities : [raid1] [raid6] [raid5] [raid4]
md0 : active raid1 sda1[0] sdb1[1]
      1953514360 blocks [2/2] [UU]

md1 : active raid5 sda1[0] sdb1[1] sdc1[2]
      2930223616 blocks level 5, 512k chunk, algorithm 2 [3/3] [UUU]

unused devices: <none>
"#;
        let results = parse_mdstat(input);
        assert_eq!(results.len(), 2);
        assert_eq!(results[0].name, "md0");
        assert_eq!(results[1].name, "md1");
    }

    #[test]
    fn test_parse_mdstat_no_arrays() {
        let input = r#"Personalities : [raid1]
unused devices: <none>
"#;
        let results = parse_mdstat(input);
        assert!(results.is_empty());
    }

    #[test]
    fn test_parse_mdstat_with_spares() {
        let input = r#"Personalities : [raid1] [raid6] [raid5] [raid4]
md0 : active raid1 sda1[0] sdb1[1] sdc1[2](S)
      1953514360 blocks [2/2] [UU]
      [==>..................]  recovery = 12.5% (123456789/987654321) finish=65.4min speed=12345K/sec

unused devices: <none>
"#;
        let results = parse_mdstat(input);
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].name, "md0");
        assert_eq!(results[0].disks, vec!["sda1", "sdb1", "sdc1"]);
    }

    #[test]
    fn test_parse_mdstat_empty() {
        let input = "";
        let results = parse_mdstat(input);
        assert!(results.is_empty());
    }
}
