use crate::app::health::SubscriberHealth;
use crate::app::{
    domain::PushNotification,
    ports::{NotificationPublisherPort, NotificationSubscriberPort},
};
use rdkafka::{
    ClientConfig,
    consumer::{Consumer, StreamConsumer},
    message::Message,
    producer::{FutureProducer, FutureRecord},
};
use std::sync::Arc;
use std::time::Duration;

pub struct KafkaSubscriber {
    brokers: String,
    topic: String,
    group_id: String,
    health: Option<Arc<SubscriberHealth>>,
}

impl KafkaSubscriber {
    pub fn new(brokers: &str, topic: &str, group_id: &str) -> Self {
        Self {
            brokers: brokers.to_string(),
            topic: topic.to_string(),
            group_id: group_id.to_string(),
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
}

#[async_trait::async_trait]
impl NotificationSubscriberPort for KafkaSubscriber {
    async fn subscribe<F>(&self, handler: F)
    where
        F: Fn(PushNotification) + Send + Sync + 'static,
    {
        self.set_running(false);
        let consumer: StreamConsumer = match ClientConfig::new()
            .set("bootstrap.servers", &self.brokers)
            .set("group.id", &self.group_id)
            .set("enable.partition.eof", "false")
            .set("session.timeout.ms", "6000")
            .set("enable.auto.commit", "false")
            .create()
        {
            Ok(consumer) => consumer,
            Err(error) => {
                eprintln!("Failed to create Kafka consumer: {}", error);
                return;
            }
        };

        if let Err(error) = consumer.subscribe(&[&self.topic]) {
            eprintln!(
                "Failed to subscribe to Kafka topic '{}': {}",
                self.topic, error
            );
            return;
        }
        self.set_running(true);

        loop {
            match consumer.recv().await {
                Ok(message) => {
                    self.set_running(true);
                    if let Some(payload) = message.payload() {
                        match serde_json::from_slice::<PushNotification>(payload) {
                            Ok(notification) => {
                                handler(notification);
                                if let Err(error) = consumer
                                    .commit_message(&message, rdkafka::consumer::CommitMode::Async)
                                {
                                    eprintln!("Failed to commit Kafka offset: {}", error);
                                }
                            }
                            Err(error) => {
                                eprintln!("Failed to deserialize Kafka message: {}", error)
                            }
                        }
                    }
                }
                Err(error) => {
                    eprintln!("Kafka consumer error: {}", error);
                    self.set_running(false);
                    tokio::time::sleep(Duration::from_secs(1)).await;
                }
            }
        }
    }
}

pub struct KafkaPublisher {
    producer: FutureProducer,
    topic: String,
}

impl KafkaPublisher {
    pub fn new(brokers: &str, topic: &str) -> Result<Self, rdkafka::error::KafkaError> {
        let producer = ClientConfig::new()
            .set("bootstrap.servers", brokers)
            .set("message.timeout.ms", "5000")
            .create()?;
        Ok(Self {
            producer,
            topic: topic.to_string(),
        })
    }
}

#[async_trait::async_trait]
impl NotificationPublisherPort for KafkaPublisher {
    async fn publish(&self, notification: PushNotification) {
        if let Ok(payload) = serde_json::to_vec(&notification) {
            let record = FutureRecord::to(&self.topic)
                .payload(payload.as_slice())
                .key(notification.user_id.as_bytes());
            if let Err((error, _)) = self.producer.send(record, Duration::from_secs(5)).await {
                eprintln!("Failed to publish Kafka notification: {}", error);
            }
        }
    }
}
