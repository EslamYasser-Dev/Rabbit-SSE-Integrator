use crate::app::health::SubscriberHealth;
use crate::app::{
    domain::PushNotification,
    ports::{NotificationPublisherPort, NotificationSubscriberPort},
};
use serde_json;
use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::net::UdpSocket;
use tokio::time::timeout;

pub struct CoapSubscriber {
    bind_addr: String,
    health: Option<Arc<SubscriberHealth>>,
}

impl CoapSubscriber {
    pub fn new(bind_addr: &str) -> Self {
        Self {
            bind_addr: bind_addr.to_string(),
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

// Minimal CoAP payload transport: a notification is sent as an ASCII
// two-byte Confirmable/PUT datagram followed by the JSON payload.
fn notification_from_datagram(data: &[u8]) -> Option<PushNotification> {
    if data.len() < 5 || data[0] >> 6 != 1 {
        return None;
    }
    let token_length = (data[0] & 0x0f) as usize;
    if data.len() < 4 + token_length + 1 {
        return None;
    }
    let marker_index = data
        .iter()
        .skip(4 + token_length)
        .position(|byte| *byte == 0xff)
        .map(|offset| 4 + token_length + offset)?;
    let payload = data.get(marker_index + 1..)?;
    serde_json::from_slice(payload).ok()
}

#[async_trait::async_trait]
impl NotificationSubscriberPort for CoapSubscriber {
    async fn subscribe<F>(&self, handler: F)
    where
        F: Fn(PushNotification) + Send + Sync + 'static,
    {
        self.set_running(false);
        let socket = match UdpSocket::bind(&self.bind_addr).await {
            Ok(socket) => socket,
            Err(error) => {
                eprintln!("Failed to bind CoAP socket '{}': {}", self.bind_addr, error);
                return;
            }
        };
        self.set_running(true);
        let mut buffer = vec![0u8; 64 * 1024];
        let mut seen: HashMap<(SocketAddr, u16), Instant> = HashMap::new();
        loop {
            match socket.recv_from(&mut buffer).await {
                Ok((size, peer)) => {
                    let message_id = u16::from_be_bytes([buffer[2], buffer[3]]);
                    let confirmable = size >= 4 && buffer[0] >> 6 == 1;
                    let now = Instant::now();
                    if let Some(notification) = notification_from_datagram(&buffer[..size]) {
                        let duplicate =
                            is_duplicate_confirmable(&mut seen, peer, message_id, confirmable, now);
                        if !duplicate {
                            handler(notification);
                        }
                        if confirmable {
                            let token_len = (buffer[0] & 0x0f) as usize;
                            let mut ack = vec![0x60, 0x44, buffer[2], buffer[3]];
                            ack.extend_from_slice(&buffer[4..4 + token_len]);
                            let _ = socket.send_to(&ack, peer).await;
                        }
                    } else {
                        eprintln!("Ignoring invalid CoAP payload from {}", peer);
                    }
                }
                Err(error) => {
                    eprintln!("CoAP receive error: {}", error);
                    self.set_running(false);
                    break;
                }
            }
        }
    }
}

pub struct CoapPublisher {
    destination: SocketAddr,
}

impl CoapPublisher {
    pub fn new(host: &str, port: u16) -> Result<Self, std::net::AddrParseError> {
        let ip = host.parse()?;
        Ok(Self {
            destination: SocketAddr::new(ip, port),
        })
    }

    pub fn with_address(destination: SocketAddr) -> Self {
        Self { destination }
    }
}

#[async_trait::async_trait]
impl NotificationPublisherPort for CoapPublisher {
    async fn publish(&self, notification: PushNotification) {
        let Ok(payload) = serde_json::to_vec(&notification) else {
            return;
        };
        let message_id = rand_u16();
        let mut datagram = vec![0x40, 0x03, (message_id >> 8) as u8, message_id as u8];
        datagram.extend_from_slice(b"\xff");
        datagram.extend_from_slice(&payload);
        let Ok(socket) = UdpSocket::bind("0.0.0.0:0").await else {
            return;
        };

        for attempt in 0..3 {
            if let Err(error) = socket.send_to(&datagram, self.destination).await {
                eprintln!("Failed to publish CoAP notification: {}", error);
                return;
            }
            let mut ack = [0u8; 64 * 1024];
            match timeout(Duration::from_secs(2), socket.recv_from(&mut ack)).await {
                Ok(Ok((size, peer))) if peer == self.destination => {
                    if is_ack_for(&ack[..size], message_id) {
                        return;
                    }
                }
                Ok(Ok(_)) => {}
                Ok(Err(error)) => {
                    eprintln!("Failed to receive CoAP ACK: {}", error);
                    return;
                }
                Err(_) if attempt < 2 => continue,
                Err(_) => eprintln!("CoAP notification timed out waiting for ACK"),
            }
        }
    }
}

fn rand_u16() -> u16 {
    use std::time::{SystemTime, UNIX_EPOCH};
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.subsec_nanos())
        .unwrap_or(0);
    ((nanos as u64).wrapping_mul(1103515245).wrapping_add(12345) & 0xffff) as u16
}

fn is_ack_for(datagram: &[u8], message_id: u16) -> bool {
    datagram.len() >= 4
        && ((datagram[0] >> 4) & 0x03) == 2
        && datagram[2..4] == message_id.to_be_bytes()
}

fn is_duplicate_confirmable(
    seen: &mut HashMap<(SocketAddr, u16), Instant>,
    peer: SocketAddr,
    message_id: u16,
    confirmable: bool,
    now: Instant,
) -> bool {
    if !confirmable {
        return false;
    }
    seen.retain(|_, received| now.duration_since(*received) < Duration::from_secs(30));
    seen.insert((peer, message_id), now).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_notification_datagram() {
        let notification = PushNotification {
            user_id: "user-1".to_string(),
            title: "Hello".to_string(),
            body: json!({"message": "world"}),
            timestamp: 123,
        };
        let mut datagram = vec![0x40, 0x03, 0x00, 0x01, 0xff];
        datagram.extend_from_slice(&serde_json::to_vec(&notification).unwrap());

        let parsed = notification_from_datagram(&datagram).unwrap();
        assert_eq!(parsed.user_id, "user-1");
        assert_eq!(parsed.title, "Hello");
        assert_eq!(parsed.timestamp, 123);
    }

    #[test]
    fn rejects_payload_without_payload_marker() {
        assert!(notification_from_datagram(&[0x40, 0x01, 0, 1]).is_none());
    }

    #[test]
    fn matches_coap_ack_by_message_id() {
        assert!(is_ack_for(&[0x60, 0x44, 0x12, 0x34], 0x1234));
        assert!(!is_ack_for(&[0x60, 0x44, 0x12, 0x35], 0x1234));
        assert!(!is_ack_for(&[0x50, 0x44, 0x12, 0x34], 0x1234));
    }

    #[test]
    fn deduplicates_confirmable_retries_after_valid_payload() {
        let peer: SocketAddr = "127.0.0.1:5683".parse().unwrap();
        let mut seen = HashMap::new();
        let now = Instant::now();
        assert!(!is_duplicate_confirmable(
            &mut seen, peer, 0x1234, true, now
        ));
        assert!(is_duplicate_confirmable(&mut seen, peer, 0x1234, true, now));
        assert!(!is_duplicate_confirmable(
            &mut seen, peer, 0x1234, false, now
        ));
    }
}
