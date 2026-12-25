use crate::app::health::SubscriberHealth;
use crate::app::{
    domain::PushNotification,
    ports::{NotificationPublisherPort, NotificationSubscriberPort},
};
use rumqttc::{AsyncClient, Event, Incoming, MqttOptions, QoS};
use std::sync::Arc;
use std::time::Duration;

pub struct MqttSubscriber {
    host: String,
    topic: String,
    client_id: String,
    username: String,
    password: String,
    keep_alive: u16,
    qos: u8,
    health: Option<Arc<SubscriberHealth>>,
}

impl MqttSubscriber {
    pub fn new(
        host: impl Into<String>,
        topic: impl Into<String>,
        client_id: impl Into<String>,
        username: impl Into<String>,
        password: impl Into<String>,
        keep_alive: u16,
        qos: u8,
    ) -> Self {
        let host = host.into();
        let topic = topic.into();
        let client_id = client_id.into();
        let username = username.into();
        let password = password.into();
        let mut mqttoptions = MqttOptions::new(&client_id, &host, 1883);
        if !username.is_empty() {
            mqttoptions.set_credentials(username.clone(), password.clone());
        }
        mqttoptions.set_keep_alive(Duration::from_secs(keep_alive as u64));
        Self {
            host,
            topic,
            client_id,
            username,
            password,
            keep_alive,
            qos,
            health: None,
        }
    }

    pub fn with_health(mut self, health: Arc<SubscriberHealth>) -> Self {
        self.health = Some(health);
        self
    }

    fn set_running(&self, running: bool) {
        if let Some(health) = &self.health {
            health.set_running(running);
        }
    }

    fn mqtt_options(&self) -> MqttOptions {
        let mut options = MqttOptions::new(&self.client_id, &self.host, 1883);
        if !self.username.is_empty() {
            options.set_credentials(&self.username, &self.password);
        }
        options.set_keep_alive(Duration::from_secs(self.keep_alive as u64));
        options
    }

    fn qos(&self) -> QoS {
        match self.qos {
            1 => QoS::AtLeastOnce,
            2 => QoS::ExactlyOnce,
            _ => QoS::AtMostOnce,
        }
    }
}

#[async_trait::async_trait]
impl NotificationSubscriberPort for MqttSubscriber {
    async fn subscribe<F>(&self, handler: F)
    where
        F: Fn(PushNotification) + Send + Sync + 'static,
    {
        let mut retry_delay = Duration::from_secs(1);
        loop {
            self.set_running(false);
            let (client, mut eventloop) = AsyncClient::new(self.mqtt_options(), 100);
            if let Err(error) = client.subscribe(&self.topic, self.qos()).await {
                eprintln!(
                    "Failed to subscribe to MQTT topic '{}': {}",
                    self.topic, error
                );
                tokio::time::sleep(retry_delay).await;
                retry_delay = (retry_delay * 2).min(Duration::from_secs(30));
                continue;
            }
            loop {
                match eventloop.poll().await {
                    Ok(rumqttc::Event::Incoming(Incoming::SubAck(_))) => {
                        self.set_running(true);
                    }
                    Ok(rumqttc::Event::Incoming(Incoming::Publish(message))) => {
                        match serde_json::from_slice::<PushNotification>(&message.payload) {
                            Ok(notification) => handler(notification),
                            Err(error) => {
                                eprintln!("Failed to deserialize MQTT message: {}", error)
                            }
                        }
                    }
                    Ok(Event::Incoming(Incoming::Disconnect)) => {
                        self.set_running(false);
                        break;
                    }
                    Ok(_) => {}
                    Err(error) => {
                        eprintln!("MQTT connection error: {}", error);
                        self.set_running(false);
                        break;
                    }
                }
            }
            tokio::time::sleep(retry_delay).await;
            retry_delay = (retry_delay * 2).min(Duration::from_secs(30));
        }
    }
}

pub struct MqttPublisher {
    client: AsyncClient,
    topic: String,
}

impl MqttPublisher {
    pub fn new(host: &str, topic: &str, client_id: &str, username: &str, password: &str) -> Self {
        let mut options = MqttOptions::new(client_id, host, 1883);
        if !username.is_empty() {
            options.set_credentials(username, password);
        }
        let (client, mut eventloop) = AsyncClient::new(options, 100);
        tokio::spawn(async move { while eventloop.poll().await.is_ok() {} });
        Self {
            client,
            topic: topic.to_string(),
        }
    }
}

#[async_trait::async_trait]
impl NotificationPublisherPort for MqttPublisher {
    async fn publish(&self, notification: PushNotification) {
        if let Ok(payload) = serde_json::to_vec(&notification) {
            if let Err(error) = self
                .client
                .publish(&self.topic, QoS::AtLeastOnce, false, payload)
                .await
            {
                eprintln!("Failed to publish MQTT notification: {}", error);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_mqtt_qos_values() {
        let subscriber =
            MqttSubscriber::new("127.0.0.1", "notifications", "test-client", "", "", 30, 2);
        assert!(matches!(subscriber.qos(), QoS::ExactlyOnce));
    }
}
