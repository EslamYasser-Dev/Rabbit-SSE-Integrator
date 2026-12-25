use crate::app::health::SubscriberHealth;
use crate::app::{domain::PushNotification, ports::NotificationSubscriberPort};
use futures_util::StreamExt;
use lapin::{
    Connection, ConnectionProperties, Consumer,
    options::{BasicAckOptions, BasicConsumeOptions, BasicNackOptions, QueueDeclareOptions},
    types::FieldTable,
};
use std::sync::Arc;
use std::time::Duration;

pub struct RabbitMqSubscriber {
    uri: String,
    queue: String,
    health: Option<Arc<SubscriberHealth>>,
}

impl RabbitMqSubscriber {
    pub fn new(uri: &str, queue: &str) -> Self {
        Self {
            uri: uri.to_string(),
            queue: queue.to_string(),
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

    async fn consume_once<F>(&self, handler: &F) -> String
    where
        F: Fn(PushNotification) + Send + Sync + 'static,
    {
        let conn = match Connection::connect(&self.uri, ConnectionProperties::default()).await {
            Ok(conn) => conn,
            Err(error) => return format!("connection failed: {}", error),
        };
        let channel = match conn.create_channel().await {
            Ok(channel) => channel,
            Err(error) => return format!("channel creation failed: {}", error),
        };
        if let Err(error) = channel
            .queue_declare(
                &self.queue,
                QueueDeclareOptions::default(),
                FieldTable::default(),
            )
            .await
        {
            return format!("queue declaration failed: {}", error);
        }
        let mut consumer: Consumer = match channel
            .basic_consume(
                &self.queue,
                "rabbit-sse-integrator",
                BasicConsumeOptions::default(),
                FieldTable::default(),
            )
            .await
        {
            Ok(consumer) => consumer,
            Err(error) => return format!("consumer creation failed: {}", error),
        };

        self.set_running(true);
        println!("RabbitMQ subscriber listening on '{}'", self.queue);
        while let Some(result) = consumer.next().await {
            match result {
                Ok(delivery) => match serde_json::from_slice::<PushNotification>(&delivery.data) {
                    Ok(notification) => {
                        handler(notification);
                        if let Err(error) = delivery.ack(BasicAckOptions::default()).await {
                            eprintln!("Failed to ACK RabbitMQ message: {}", error);
                        }
                    }
                    Err(error) => {
                        eprintln!("Failed to deserialize RabbitMQ message: {}", error);
                        if let Err(nack_error) = delivery
                            .nack(BasicNackOptions {
                                requeue: false,
                                ..BasicNackOptions::default()
                            })
                            .await
                        {
                            eprintln!("Failed to NACK RabbitMQ message: {}", nack_error);
                        }
                    }
                },
                Err(error) => return format!("consumer error: {}", error),
            }
        }
        "consumer stream ended".to_string()
    }
}

#[async_trait::async_trait]
impl NotificationSubscriberPort for RabbitMqSubscriber {
    async fn subscribe<F>(&self, handler: F)
    where
        F: Fn(PushNotification) + Send + Sync + 'static,
    {
        let mut retry_delay = Duration::from_secs(1);
        loop {
            self.set_running(false);
            let result = self.consume_once(&handler).await;
            eprintln!("RabbitMQ subscriber disconnected: {}", result);
            tokio::time::sleep(retry_delay).await;
            retry_delay = (retry_delay * 2).min(Duration::from_secs(30));
        }
    }
}
