use crate::app::health::SubscriberHealth;
use crate::app::{domain::PushNotification, ports::NotificationPublisherPort};
use rocket::response::stream::{Event, EventStream};
// use rocket::serde::json::Json;
use rocket::http::Status;
use rocket::{Shutdown, State, get, routes};
use std::sync::Mutex;
use tokio::sync::broadcast::Sender;

pub struct SsePublisher {
    tx: Sender<PushNotification>,
}

impl SsePublisher {
    pub fn new(tx: Sender<PushNotification>) -> Self {
        Self { tx }
    }
}

#[async_trait::async_trait]
impl NotificationPublisherPort for SsePublisher {
    async fn publish(&self, notification: PushNotification) {
        let _ = self.tx.send(notification);
    }
}

#[get("/events/sse")]
pub async fn sse_endpoint(
    queue: &State<Mutex<Sender<PushNotification>>>,
    mut end: Shutdown,
) -> EventStream![] {
    let mut rx = queue.lock().unwrap().subscribe();
    EventStream! {
        loop {
            tokio::select! {
                msg = rx.recv() => {
                    match msg {
                        Ok(notification) => {
                            if let Ok(json) = serde_json::to_string(&notification) {
                                yield Event::data(json);
                            }
                        }
                        Err(tokio::sync::broadcast::error::RecvError::Lagged(skipped)) => {
                            yield Event::comment(format!("lagged:{skipped}"));
                        }
                        Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                    }
                }
                _ = &mut end => break,
                _ = tokio::time::sleep(std::time::Duration::from_secs(15)) => {
                    yield Event::comment("keep-alive");
                }
            }
        }
    }
}

pub fn rocket_routes() -> Vec<rocket::Route> {
    routes![sse_endpoint, health, ready]
}

#[get("/health")]
pub fn health() -> &'static str {
    "ok"
}

#[get("/ready")]
pub fn ready(health: &State<SubscriberHealth>) -> (Status, &'static str) {
    if health.is_running() {
        (Status::Ok, "ready")
    } else {
        (Status::ServiceUnavailable, "subscriber unavailable")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subscriber_health_tracks_readiness() {
        let health = SubscriberHealth::default();
        assert!(!health.is_running());
        health.set_running(true);
        assert!(health.is_running());
        health.set_running(false);
        assert!(!health.is_running());
    }
}
