use rumqttc::{AsyncClient, MqttOptions, QoS};
use tokio::sync::watch;
use tracing::{error, info, warn};

use crate::config::Config;

/// A wrapper around rumqttc's AsyncClient that handles connection and publishing.
/// The event loop runs in a background task and handles automatic reconnection.
pub struct MqttClient {
    client: AsyncClient,
    connected: watch::Receiver<bool>,
}

impl MqttClient {
    /// Connect to the MQTT broker with automatic reconnection.
    pub async fn connect(config: &Config) -> anyhow::Result<Self> {
        let broker_host = config
            .mqtt
            .broker
            .split(':')
            .next()
            .unwrap_or("127.0.0.1")
            .to_string();
        let broker_port = config
            .mqtt
            .broker
            .split(':')
            .nth(1)
            .unwrap_or("1883")
            .parse::<u16>()?;
        let client_id = config.mqtt.client_id.clone();
        let username = config.mqtt.username.clone();
        let password = config.mqtt.password.clone();
        let keep_alive = std::time::Duration::from_secs(config.mqtt.keep_alive_secs);
        let broker_display = config.mqtt.broker.clone();

        let mut mqttoptions = MqttOptions::new(&client_id, &broker_host, broker_port);
        mqttoptions.set_keep_alive(keep_alive);
        mqttoptions.set_clean_session(true);

        if !username.is_empty() {
            mqttoptions.set_credentials(&username, &password);
        }

        let (client, event_loop) = AsyncClient::new(mqttoptions, 100);

        // Create a watch channel to signal when the MQTT connection is fully established.
        // We start with `false` (not connected) and flip to `true` on CONNACK.
        let (tx, mut rx) = watch::channel(false);

        // Spawn the event loop task for reconnection
        let broker_display2 = broker_display.clone();
        tokio::spawn(async move {
            let mut event_loop = event_loop;
            loop {
                match event_loop.poll().await {
                    Ok(rumqttc::Event::Incoming(rumqttc::Incoming::ConnAck(_))) => {
                        // Connection established — signal to the caller.
                        tx.send_if_modified(|connected| {
                            if *connected {
                                false
                            } else {
                                *connected = true;
                                true
                            }
                        });
                    }
                    Ok(rumqttc::Event::Incoming(_)) => {}
                    Ok(rumqttc::Event::Outgoing(_)) => {}
                    Err(e) => {
                        error!("MQTT event loop error: {}", e);
                        tx.send_if_modified(|connected| {
                            if *connected {
                                *connected = false;
                                true
                            } else {
                                false
                            }
                        });
                        warn!(
                            "Attempting to reconnect to MQTT broker at {}",
                            broker_display2
                        );
                        tokio::time::sleep(std::time::Duration::from_secs(5)).await;
                    }
                }
            }
        });

        // Wait for the broker to send CONNACK before returning,
        // so callers don't publish before the connection is ready.
        loop {
            if *rx.borrow_and_update() {
                break;
            }
            if rx.changed().await.is_err() {
                anyhow::bail!("MQTT event loop task exited before connecting");
            }
        }

        info!("MQTT client connected to {}", broker_display);
        Ok(Self {
            client,
            connected: rx,
        })
    }

    /// Returns whether the MQTT broker reports a live connection.
    pub fn is_connected(&self) -> bool {
        *self.connected.borrow()
    }

    /// Ensure the MQTT client is connected. Waits for the background event loop
    /// (which handles reconnection automatically) to re-establish the connection.
    pub async fn ensure_connected(&mut self) -> anyhow::Result<bool> {
        if self.connected.has_changed()? && *self.connected.borrow_and_update() {
            info!("MQTT client reconnected");
            return Ok(true);
        }
        if self.is_connected() {
            return Ok(false);
        }
        info!("MQTT connection lost, waiting for reconnection...");
        loop {
            if self.connected.changed().await.is_err() {
                anyhow::bail!("MQTT event loop task exited");
            }
            if *self.connected.borrow_and_update() {
                info!("MQTT client reconnected");
                return Ok(true);
            }
        }
    }

    /// Publish a message to an MQTT topic.
    pub async fn publish(&self, topic: &str, payload: &[u8], qos: QoS) -> anyhow::Result<()> {
        self.client
            .publish(topic, qos, true, payload.to_vec())
            .await?;
        Ok(())
    }
}
