# system_monitor

A Rust background service that collects system metrics and publishes them to Home Assistant via MQTT with auto-discovery support.

## Credits

- **Created and by Maintained by**: Qwen 3.6-35b-a3b
- **Fully vibecoded**
 
## Features

- **CPU Usage** — total and per-core utilization, load averages
- **Memory Usage** — RAM and swap (used, available, percentages)
- **Disk Space** — per-mountpoint usage (used / total / available)
- **Temperature** — CPU and motherboard thermal sensors
- **Disk Health** — SMART data via `smartctl` (reallocated sectors, wear leveling, power-on hours, etc.)
- **RAID Status** — mdadm array state (active, degraded, recovering, etc.)
- **Boot Date** — system uptime and boot timestamp

All metrics are automatically discovered by Home Assistant — no manual sensor configuration needed.

## Quick Start

### Build

```bash
cd system_monitor
cargo build --release
```

The binary will be at `target/release/system_monitor`.

### Configure

Copy the sample config and edit it for your environment:

```bash
sudo mkdir -p /etc/system_monitor
sudo cp config/config.toml /etc/system_monitor/config.toml
sudo nano /etc/system_monitor/config.toml
```

At minimum, set the MQTT broker address and optionally provide credentials:

```toml
[mqtt]
broker = "192.168.1.100:1883"
username = "homeassistant"
password = "secret"
```

### Run

```bash
# Direct execution
./target/release/system_monitor

# Or with a custom config path
CONFIG_PATH=/path/to/config.toml ./target/release/system_monitor
```

### Install as a systemd Service

```bash
sudo cp system_monitor.service /etc/systemd/system/
sudo systemctl daemon-reload
sudo systemctl enable --now system_monitor
```

Logs are available via `journalctl -u system_monitor`.

## Configuration Reference

| Section | Key | Default | Description |
|---|---|---|---|
| `mqtt` | `broker` | _(required)_ | MQTT broker address (`host:port`) |
| `mqtt` | `username` | `""` | Broker username |
| `mqtt` | `password` | `""` | Broker password |
| `mqtt` | `keep_alive_secs` | `30` | MQTT keep-alive interval |
| `discovery` | `namespace` | `"homeassistant"` | HA MQTT discovery prefix |
| `discovery` | `hostname` | `""` (auto) | Hostname used in entity IDs |
| `metrics` | `poll_interval_seconds` | `60` | How often to collect metrics |
| `temperature` | `cpu` | `"/sys/class/hwmon/hwmon4/temp1_input"` | CPU temp sensor path |
| `temperature` | `motherboard` | `"/sys/class/hwmon/hwmon5/temp1_input"` | Motherboard temp sensor path |
| `smartctl` | `enabled` | `true` | Enable SMART monitoring |
| `smartctl` | `devices` | `[]` | Block devices to monitor (e.g. `["sda", "nvme0n1"]`) |

## MQTT Topics

### Discovery (published at startup and after each MQTT reconnect)

```
homeassistant/sensor/<hostname>/<sensor_id>/config
```

Each sensor gets its own discovery payload, which Home Assistant uses to auto-create entities under a device named `<hostname> System Monitor`.

### State Updates (published every poll interval)

| Metric | Topic |
|---|---|
| CPU Usage | `homeassistant/sensor/<hostname>/cpu_usage` |
| CPU Temperature | `homeassistant/sensor/<hostname>/cpu_temperature` |
| Motherboard Temp | `homeassistant/sensor/<hostname>/motherboard_temperature` |
| Memory Usage | `homeassistant/sensor/<hostname>/memory` |
| Disk Space | `homeassistant/sensor/<hostname>/disk_<mountpoint>` |
| Disk Health (SMART) | `homeassistant/sensor/<hostname>/disk_health_<device>` |
| RAID Status | `homeassistant/sensor/<hostname>/raid_<array>` |
| Boot Date | `homeassistant/sensor/<hostname>/boot_date` |

All state topics publish a JSON payload. The `state` field (extracted via `value_template`) is the primary sensor value; additional fields are available as JSON attributes in Home Assistant.

Discovery and state messages are published as retained MQTT messages, so Home Assistant can recover the latest entities and values when it reconnects. If the broker restarts, the service re-publishes discovery and fresh metrics after reconnecting.

## Architecture

```
Config (TOML) ──▶ MQTT Client ──▶ Home Assistant Broker
                         │
                         ▼
                  Metrics Collector
                   (tokio async)
                         │
          ┌──────────────┼──────────────┐
          ▼              ▼              ▼
      smartctl        sysinfo         /proc
     (disk health)  (CPU/mem/temp)  (boot date)
```

## Development

```bash
# Run tests
cargo test

# Run clippy
cargo clippy

# Format
cargo fmt
```

## License

MIT
