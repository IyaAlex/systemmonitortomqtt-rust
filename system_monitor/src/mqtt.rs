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
        let client_id2 = client_id.clone();
        let username2 = username.clone();
        let password2 = password.clone();
        let keep_alive2 = keep_alive;
        let broker_host2 = broker_host.clone();
        let broker_port2 = broker_port;

        tokio::spawn(async move {
            let mut event_loop = event_loop;
            loop {
                match event_loop.poll().await {
                    Ok(rumqttc::Event::Incoming(rumqttc::Incoming::ConnAck(_))) => {
                        // Connection established — signal to the caller.
                        let _ = tx.send(true);
                    }
                    Ok(rumqttc::Event::Incoming(_)) => {}
                    Ok(rumqttc::Event::Outgoing(_)) => {}
                    Err(e) => {
                        error!("MQTT event loop error: {}", e);
                        warn!(
                            "Attempting to reconnect to MQTT broker at {}",
                            broker_display2
                        );
                        tokio::time::sleep(std::time::Duration::from_secs(5)).await;

                        // Reconnect
                        let mut new_mqttoptions =
                            MqttOptions::new(&client_id2, &broker_host2, broker_port2);
                        new_mqttoptions.set_keep_alive(keep_alive2);
                        new_mqttoptions.set_clean_session(true);
                        if !username2.is_empty() {
                            new_mqttoptions.set_credentials(&username2, &password2);
                        }
                        let new_event_loop = rumqttc::EventLoop::new(new_mqttoptions, 100);
                        event_loop = new_event_loop;
                    }
                }
            }
        });

        // Wait for the broker to send CONNACK before returning,
        // so callers don't publish before the connection is ready.
        rx.changed().await.ok();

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
    pub async fn ensure_connected(&mut self) -> anyhow::Result<()> {
        if self.is_connected() {
            return Ok(());
        }
        info!("MQTT connection lost, waiting for reconnection...");
        // The background event loop already handles reconnection automatically.
        // We just need to wait for the watch channel to signal a new connection.
        let mut rx = self.connected.clone();
        if rx.changed().await.is_err() {
            anyhow::bail!("MQTT event loop task exited");
        }
        if self.is_connected() {
            info!("MQTT client reconnected");
        } else {
            anyhow::bail!("MQTT connection still not established after reconnection attempt");
        }
        Ok(())
    }

    /// Publish a message to an MQTT topic.
    pub async fn publish(&self, topic: &str, payload: &[u8], qos: QoS) -> anyhow::Result<()> {
        self.client
            .publish(topic, qos, false, payload.to_vec())
            .await?;
        Ok(())
    }
}
