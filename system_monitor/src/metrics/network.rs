use serde::Serialize;
use tracing::debug;

#[derive(Debug, Serialize)]
pub struct NetworkInfo {
    pub interface: String,
    pub address: String,
    pub prefix_len: u8,
    pub scope: String,
    pub family: String,
}

#[derive(Debug, Serialize)]
pub struct RouteInfo {
    pub destination: String,
    pub gateway: String,
    pub interface: String,
    pub protocol: String,
    pub metric: u32,
    pub source: String,
}

/// Collect IP addresses using `ip addr show <interface>` for each configured interface.
///
/// If `interfaces` is empty, nothing is collected.
pub fn collect_ip_info(interfaces: &[String]) -> Vec<NetworkInfo> {
    if interfaces.is_empty() {
        debug!("collect_ip_info: no interfaces configured, returning empty");
        return Vec::new();
    }

    let mut infos = Vec::new();

    let outputs: Vec<Option<String>> = interfaces
        .iter()
        .map(|iface| {
            let output = std::process::Command::new("ip")
                .args(["addr", "show", iface])
                .output();
            match output {
                Ok(o) if o.status.success() => Some(String::from_utf8_lossy(&o.stdout).to_string()),
                Ok(_) => {
                    debug!("'ip addr show {iface}' returned non-zero exit status");
                    None
                }
                Err(e) => {
                    debug!("Failed to run 'ip addr show {iface}': {e}");
                    None
                }
            }
        })
        .collect();

    for output in outputs {
        if let Some(output) = output {
            let mut current_interface: Option<String> = None;

            for line in output.lines() {
                // Match interface line: "2: eth0: <flags>"
                if let Some(iface) = line.split(':').next() {
                    let iface = iface.trim();
                    if iface.chars().all(|c| c.is_ascii_digit()) {
                        let parts: Vec<&str> = line.splitn(3, ':').collect();
                        if parts.len() >= 2 {
                            current_interface = Some(parts[1].trim().to_string());
                        }
                        continue;
                    }
                }

                // Match inet line: "    inet 192.168.1.100/24 brd ..."
                if let Some(ref iface) = current_interface {
                    if line.contains("inet ") {
                        let parts: Vec<&str> = line.split_whitespace().collect();
                        if parts.len() >= 3 {
                            // parts[0] = "inet", parts[1] = "192.168.1.100/24"
                            let addr_parts: Vec<&str> = parts[1].split('/').collect();
                            if addr_parts.len() == 2 {
                                let prefix = addr_parts[1].parse::<u8>().unwrap_or(0);
                                let scope = if parts.len() >= 5 {
                                    parts[4].to_string()
                                } else {
                                    "unknown".to_string()
                                };
                                let family = if line.contains("inet6") {
                                    "inet6".to_string()
                                } else {
                                    "inet".to_string()
                                };

                                debug!(
                                    "IP: {} -> {}/{}, scope={}, family={}",
                                    iface, addr_parts[0], prefix, scope, family
                                );

                                infos.push(NetworkInfo {
                                    interface: iface.clone(),
                                    address: addr_parts[0].to_string(),
                                    prefix_len: prefix,
                                    scope,
                                    family,
                                });
                            }
                        }
                    }
                }
            }
        }
    }

    let count = infos.len();
    debug!(
        "collect_ip_info: collected {count} IP(s) for interfaces {:?}",
        interfaces
    );
    if count == 0 && !interfaces.is_empty() {
        debug!(
            "collect_ip_info: no IPs found for interfaces {:?}; check that they have inet (IPv4) addresses",
            interfaces
        );
    }
    infos
}

/// Collect only the default gateway route using `ip route show default`.
/// If `interfaces` is provided, only the route matching one of those interfaces is returned.
pub fn collect_route_info(interfaces: &[String]) -> Vec<RouteInfo> {
    let mut routes = Vec::new();

    let output = match std::process::Command::new("ip")
        .args(["route", "show", "default"])
        .output()
    {
        Ok(o) if o.status.success() => String::from_utf8_lossy(&o.stdout).to_string(),
        Ok(_) => return routes,
        Err(e) => {
            debug!("Failed to run 'ip route show': {}", e);
            return routes;
        }
    };

    for line in output.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }

        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.is_empty() {
            continue;
        }

        let destination = if parts[0] == "default" {
            "default".to_string()
        } else {
            continue; // only collect default routes
        };

        let mut gateway = "none".to_string();
        let mut interface = "none".to_string();
        let mut protocol = "unknown".to_string();
        let mut metric: u32 = 0;
        let mut source = "none".to_string();

        let mut i = 1;
        while i < parts.len() {
            match parts[i] {
                "via" => {
                    if i + 1 < parts.len() {
                        gateway = parts[i + 1].to_string();
                        i += 2;
                        continue;
                    }
                }
                "dev" => {
                    if i + 1 < parts.len() {
                        interface = parts[i + 1].to_string();
                        i += 2;
                        continue;
                    }
                }
                "proto" => {
                    if i + 1 < parts.len() {
                        protocol = parts[i + 1].to_string();
                        i += 2;
                        continue;
                    }
                }
                "metric" => {
                    if i + 1 < parts.len() {
                        metric = parts[i + 1].parse().unwrap_or(0);
                        i += 2;
                        continue;
                    }
                }
                "src" => {
                    if i + 1 < parts.len() {
                        source = parts[i + 1].to_string();
                        i += 2;
                        continue;
                    }
                }
                _ => {}
            }
            i += 1;
        }

        // Filter by configured interfaces if specified
        if !interfaces.is_empty() && !interfaces.contains(&interface) {
            continue;
        }

        debug!(
            "Route: {} via {} dev {} proto {} metric {}",
            destination, gateway, interface, protocol, metric
        );

        routes.push(RouteInfo {
            destination,
            gateway,
            interface,
            protocol,
            metric,
            source,
        });
    }

    routes
}
