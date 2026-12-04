# Plan: Rust MQTT System Monitor Application

## Overview
A background-running Rust application that collects system metrics and publishes them to Home Assistant via MQTT with auto-discovery support.

---

## Core Features

### 1. Run in Background
- Use `tokio` runtime for async execution
- Implement graceful shutdown handling (SIGTERM/SIGINT)
- Persist PID file or use systemd service template reference
- Consider using `ctrlc` crate for signal handling

### 2. MQTT Connection to Home Assistant
- **Library**: `mqtt` + `tokio-tungstenite` or native `mqtt` crate with async support
- **Broker**: Connect to HA's MQTT broker (default: `192.168.x.x:1883`)
- **Credentials**: Load from config file (username/password)
- **Reconnection**: Implement exponential backoff retry logic

### 3. Smartctl Data (Disk Health)
- **Library**: `smartdmon` crate for SMART monitoring
- **Topics**: 
  - `/homeassistant/sensor/{hostname}/disk_{device}/config` (auto-discovery payload)
  - `/homeassistant/sensor/{hostname}/disk_{device}/state` (raw data)
- **Data points**: Temperature, read/write errors, reallocated sectors, wear leveling

### 4. CPU Usage
- **Library**: `sysinfo` crate
- **Topics**: 
  - `/homeassistant/sensor/{hostname}/cpu_usage/config`
  - `/homeassistant/sensor/{hostname}/cpu_usage/state`
- **Data points**: Per-core usage, total usage, load average

### 5. Memory Usage
- **Library**: `sysinfo` crate
- **Topics**: 
  - `/homeassistant/sensor/{hostname}/memory/config`
  - `/homeassistant/sensor/{hostname}/memory/state`
- **Data points**: Used/total RAM, swap usage, available memory

### 6. Temperature (System Sensors)
- **Library**: `sysinfo` crate for CPU temp; consider `sensors` crate for motherboard sensors
- **Topics**: 
  - `/homeassistant/sensor/{hostname}/cpu_temperature/config`
  - `/homeassistant/sensor/{hostname}/motherboard_temp/config` (if available)

### 7. Disk Space (`df`)
- **Library**: `sysinfo` crate or standard library `std::fs` for disk info
- **Topics**: 
  - `/homeassistant/sensor/{hostname}/disk_{mountpoint}/config`
  - `/homeassistant/sensor/{hostname}/disk_{mountpoint}/state`
- **Data points**: Used/total, available space, usage percentage

### 8. Polling Interval (Every X Seconds)
- Use `tokio::time::interval()` for periodic collection
- Configurable via config file (`poll_interval_seconds`)
- Consider separate intervals per metric if needed

### 9. Read Config File
- **Format**: TOML recommended (native Rust support, easy to read/write)
- **Location**: `/etc/system_monitor/config.toml` or user-specified path
- **Sections**:
  ```toml
  [mqtt]
  broker = "192.168.x.x:1883"
  username = ""
  password = ""

  [discovery]
  namespace = "homeassistant"
  hostname = "{hostname}"
  
  [metrics]
  poll_interval_seconds = 60
  
  [smartctl]
  enabled = true
  devices = ["sda", "nvme0n1"]
  ```

### 10. Auto-Discovery
- **Mechanism**: Publish discovery payloads to `/homeassistant/discovery/{component}/{entity_id}/config`
- **Payload format**: JSON with `topic`, `payload_template`, `discovery_payload` containing:
  - `name`: Human-readable name
  - `unique_id`: `{hostname}_{metric_type}`
  - `state_topic`: Where metric data is published
  - `unit_of_measurement`: e.g., "°C", "%", "B"
  - `device`: Device metadata (serial, model)
- **HA handles**: Entity registration, state updates, UI rendering

---

## Architecture

```
┌─────────────────┐     ┌──────────────┐     ┌─────────────────┐
│   Config File    │────▶│  MQTT Client │◀───▶│   Discovery      │
│   (TOML)         │     │              │     │   Payloads       │
└─────────────────┘     └──────────────┘     └─────────────────┘
                              │
                              ▼
                    ┌─────────────────────────┐
                    │    Metrics Collector    │
                    │  (tokio async runtime)  │
                    └─────────────────────────┘
                             │
         ┌───────────────────┼───────────────────┐
         ▼                   ▼                   ▼
   ┌─────────────┐     ┌─────────────┐   ┌─────────────┐
   │  Smartctl   │     │   CPU/Mem   │   │    df       │
   │   (disk)    │     │  (sysinfo)  │   │  (disk)     │
   └─────────────┘     └─────────────┘   └─────────────┘
```

---

## Implementation Steps

### Phase 1: Project Setup
- [ ] Initialize Cargo project with `cargo new system_monitor`
- [ ] Add dependencies to `Cargo.toml`:
  - `mqtt`, `tokio-tungstenite` (or native mqtt)
  - `sysinfo`
  - `ctrlc`
  - `toml` or `serde` + `serde_json`
  - `uuid` for unique IDs

### Phase 2: Core Infrastructure
- [ ] Implement config file parsing (`config.toml`)
- [ ] Set up MQTT client connection with reconnection logic
- [ ] Create discovery payload builder (JSON formatter)

### Phase 3: Metrics Collection
- [ ] CPU usage collector (per-core + total)
- [ ] Memory usage collector
- [ ] Disk space collector (`df` equivalent)
- [ ] Temperature collectors (CPU, motherboard if available)
- [ ] Smartctl integration for disk health

### Phase 4: MQTT Publishing
- [ ] Implement auto-discovery payload publishing
- [ ] Implement state topic publishing with proper formatting
- [ ] Add unit of measurement to each metric

### Phase 5: Background Operation
- [ ] Signal handling (SIGTERM/SIGINT)
- [ ] Graceful shutdown sequence
- [ ] Optional PID file or systemd service reference

### Phase 6: Testing & Validation
- [ ] Unit tests for config parsing
- [ ] Integration test with MQTT broker
- [ ] Verify Home Assistant discovery works correctly

---

## Notes / Considerations

- **Security**: Ensure MQTT credentials are stored securely (consider environment variables as fallback)
- **Error handling**: Log errors to HA via `/homeassistant/log` topic if available, or stderr
- **Rate limiting**: Respect MQTT broker limits; batch multiple metrics in one publish if needed
- **Timezone**: Consider storing timestamps in UTC for consistency
