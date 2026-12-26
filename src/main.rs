extern crate rocket;
mod adapters;
mod app;
mod configuration;
use adapters::inbound::sse::{SsePublisher, rocket_routes};
use adapters::outbound::coap::CoapSubscriber;
use adapters::outbound::kafka::KafkaSubscriber;
use adapters::outbound::mqtt::MqttSubscriber;
use adapters::outbound::rabbitmq::RabbitMqSubscriber;
use app::domain::PushNotification;
use app::health::SubscriberHealth;
use app::ports::NotificationSubscriberPort;
use app::service::NotificationService;
use configuration::config::AppConfig;
use std::sync::{Arc, Mutex};
use tokio::sync::broadcast;

enum SubscriberAdapter {
    RabbitMq(RabbitMqSubscriber),
    Mqtt(MqttSubscriber),
    Kafka(KafkaSubscriber),
    Coap(CoapSubscriber),
}

#[async_trait::async_trait]
impl NotificationSubscriberPort for SubscriberAdapter {
    async fn subscribe<F>(&self, handler: F)
    where
        F: Fn(PushNotification) + Send + Sync + 'static,
    {
        match self {
            Self::RabbitMq(subscriber) => subscriber.subscribe(handler).await,
            Self::Mqtt(subscriber) => subscriber.subscribe(handler).await,
            Self::Kafka(subscriber) => subscriber.subscribe(handler).await,
            Self::Coap(subscriber) => subscriber.subscribe(handler).await,
        }
    }
}

#[rocket::main]
async fn main() {
    let app_config = AppConfig::from_env().unwrap_or_else(|error| {
        eprintln!("Configuration error: {}", error);
        std::process::exit(78);
    });
    let (tx, _rx) = broadcast::channel(100);
    let subscriber_health = Arc::new(SubscriberHealth::default());
    subscriber_health.set_running(false);
    let publisher = Arc::new(SsePublisher::new(tx.clone()));
    let service = Arc::new(NotificationService::new(publisher.clone()));

    let protocol = app_config.subscriber_protocol.clone();
    let subscriber = SubscriberAdapter::RabbitMq(
        RabbitMqSubscriber::new(
            &std::env::var("RABBITMQ_URL")
                .unwrap_or_else(|_| "amqp://guest:guest@localhost:5672/%2f".to_string()),
            &std::env::var("RABBITMQ_QUEUE").unwrap_or_else(|_| "push_queue".to_string()),
        )
        .with_health(subscriber_health.clone()),
    );
    let subscriber = match protocol.to_lowercase().as_str() {
        "mqtt" => SubscriberAdapter::Mqtt(
            MqttSubscriber::new(
                std::env::var("MQTT_HOST").unwrap_or_else(|_| "127.0.0.1".to_string()),
                std::env::var("MQTT_TOPIC").unwrap_or_else(|_| "push_notifications".to_string()),
                std::env::var("MQTT_CLIENT_ID")
                    .unwrap_or_else(|_| "rabbit-sse-integrator".to_string()),
                std::env::var("MQTT_USERNAME").unwrap_or_default(),
                std::env::var("MQTT_PASSWORD").unwrap_or_default(),
                std::env::var("MQTT_KEEP_ALIVE")
                    .ok()
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(30),
                std::env::var("MQTT_QOS")
                    .ok()
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(1),
            )
            .with_health(subscriber_health.clone()),
        ),
        "kafka" => SubscriberAdapter::Kafka(
            KafkaSubscriber::new(
                &std::env::var("KAFKA_BROKERS").unwrap_or_else(|_| "127.0.0.1:9092".to_string()),
                &std::env::var("KAFKA_TOPIC").unwrap_or_else(|_| "push_notifications".to_string()),
                &std::env::var("KAFKA_GROUP_ID")
                    .unwrap_or_else(|_| "rabbit-sse-integrator".to_string()),
            )
            .with_health(subscriber_health.clone()),
        ),
        "coap" => SubscriberAdapter::Coap(
            CoapSubscriber::new(
                &std::env::var("COAP_BIND").unwrap_or_else(|_| "0.0.0.0:5683".to_string()),
            )
            .with_health(subscriber_health.clone()),
        ),
        _ => subscriber,
    };

    println!("Starting '{}' subscriber", protocol);
    let svc_clone = service.clone();
    let subscriber = Arc::new(subscriber);
    let health_for_task = subscriber_health.clone();
    tokio::spawn(async move {
        svc_clone.run_subscriber(subscriber).await;
        health_for_task.set_running(false);
    });

    // Start Rocket server
    let rocket_config = rocket::Config::figment()
        .merge(("address", app_config.address.clone()))
        .merge(("port", app_config.port));
    println!(
        "Rocket SSE server is listening on {}:{}",
        app_config.address, app_config.port
    );
    rocket::custom(rocket_config)
        .manage(Mutex::new(tx))
        .manage(subscriber_health)
        .mount("/", rocket_routes())
        .launch()
        .await
        .expect("runtime error");
}
