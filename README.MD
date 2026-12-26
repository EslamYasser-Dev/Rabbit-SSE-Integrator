# Rabbit-SSE-Integrator

[![CI](https://github.com/EslamYasser-Dev/Rabbit-SSE-Integrator/actions/workflows/ci.yml/badge.svg)](https://github.com/EslamYasser-Dev/Rabbit-SSE-Integrator/actions/workflows/ci.yml)
[![Docker Image CI](https://github.com/EslamYasser-Dev/Rabbit-SSE-Integrator/actions/workflows/docker-image.yml/badge.svg)](https://github.com/EslamYasser-Dev/Rabbit-SSE-Integrator/actions/workflows/docker-image.yml)

## Overview

Rabbit-SSE-Integrator is a lightweight Rust integration service that consumes push notifications from RabbitMQ, MQTT, Kafka, or CoAP and broadcasts them to web clients through Server-Sent Events (SSE).

It uses a hexagonal architecture: protocol-specific adapters subscribe to external systems, while a shared application service converts received messages into notifications published to the SSE adapter.

## Features

- **Multiple inbound subscribers**
  - RabbitMQ queue consumer
  - MQTT topic subscriber
  - Kafka topic consumer
  - CoAP UDP listener
- **Real-time SSE delivery** through `GET /events/sse`
- **Shared notification contract** for every supported protocol
- **Broadcast fan-out** for multiple concurrent SSE clients
- **Automatic reconnection and retry** for RabbitMQ and MQTT
- **Exponential retry backoff**, capped at 30 seconds
- **Subscriber health reporting** through `/health` and `/ready`
- **SSE keep-alive comments** every 15 seconds
- **Slow-client lag notifications** in the SSE stream
- **Message acknowledgements**
  - RabbitMQ ACK on success and NACK without requeue on invalid JSON
  - Kafka offsets committed after successful processing
  - CoAP acknowledgements for Confirmable datagrams
- **Duplicate CoAP datagram suppression** for retries within 30 seconds
- **Docker and GitHub Actions support**

## Architecture

```text
RabbitMQ / MQTT / Kafka / CoAP
                |
                v
      Protocol subscriber adapter
                |
                v
      NotificationService
                |
                v
       SSE broadcast publisher
                |
                v
          /events/sse clients
```

| Component | Responsibility |
|---|---|
| `src/app/domain.rs` | Defines the notification data model |
| `src/app/ports.rs` | Defines publisher and subscriber interfaces |
| `src/app/service.rs` | Processes notifications and broadcasts them |
| `src/app/health.rs` | Tracks subscriber connection health |
| `src/adapters/inbound/sse.rs` | Exposes SSE and health HTTP endpoints |
| `src/adapters/outbound/rabbitmq.rs` | RabbitMQ subscriber |
| `src/adapters/outbound/mqtt.rs` | MQTT subscriber and optional publisher |
| `src/adapters/outbound/kafka.rs` | Kafka subscriber and optional publisher |
| `src/adapters/outbound/coap.rs` | CoAP subscriber and optional publisher |
| `src/configuration/config.rs` | Reads and validates HTTP and protocol configuration |

## Notification Payload

All supported subscribers must provide JSON with this shape:

```json
{
  "user_id": "user-123",
  "title": "New message",
  "body": {
    "message": "Hello",
    "metadata": {
      "source": "chat"
    }
  },
  "timestamp": 1700000000
}
```

| Field | Type | Required | Description |
|---|---|---:|---|
| `user_id` | string | Yes | Recipient or subject identifier |
| `title` | string | Yes | Human-readable notification title |
| `body` | JSON value | Yes | Arbitrary JSON object, array, string, number, boolean, or null |
| `timestamp` | unsigned 64-bit integer | Yes | Notification timestamp |

The service serializes the notification as JSON and sends it as SSE event data:

```text
data:{"user_id":"user-123","title":"New message","body":{"message":"Hello"},"timestamp":1700000000}

```

Malformed JSON is logged and rejected by the selected subscriber. RabbitMQ rejects invalid deliveries with NACK without requeue.

## Requirements

- Rust stable with edition 2024 support
- Cargo
- Docker, if using the containerized deployment
- One of the supported broker or transport endpoints:
  - RabbitMQ
  - MQTT broker on TCP port `1883`
  - Kafka broker
  - CoAP/UDP endpoint

## Running Locally

### 1. Clone the repository

```bash
git clone https://github.com/EslamYasser-Dev/Rabbit-SSE-Integrator.git
cd Rabbit-SSE-Integrator
```

### 2. Configure and run

The default configuration starts the RabbitMQ subscriber and the SSE server on `0.0.0.0:8761`.

```bash
cargo run
```

### 3. Connect an SSE client

```bash
curl --no-buffer \
  -H "Accept: text/event-stream" \
  http://localhost:8761/events/sse
```

For a browser client:

```javascript
const events = new EventSource("http://localhost:8761/events/sse");

events.onmessage = ({ data }) => {
  const notification = JSON.parse(data);
  console.log(notification);
};
```

## HTTP Endpoints

| Endpoint | Method | Success status | Description |
|---|---|---|---|
| `/events/sse` | `GET` | `200` | Streams notifications as `text/event-stream` |
| `/health` | `GET` | `200` | Process liveness probe |
| `/ready` | `GET` | `200` when subscribed, `503` otherwise | Subscriber readiness probe |

The `/ready` endpoint reports unavailable while the subscriber is disconnected or retrying.

Example health checks:

```bash
curl http://localhost:8761/health
curl --fail-with-body http://localhost:8761/ready
```

## Configuration

Configuration is read from environment variables.

| Variable | Description | Default |
|---|---|---|
| `HOST` | HTTP bind address | `0.0.0.0` |
| `PORT` | HTTP/SSE bind port | `8761` |
| `SUBSCRIBER_PROTOCOL` | Subscriber: `rabbitmq`, `mqtt`, `kafka`, or `coap` | `rabbitmq` |
| `RABBITMQ_URL` | RabbitMQ AMQP URI | `amqp://guest:guest@localhost:5672/%2f` |
| `RABBITMQ_QUEUE` | RabbitMQ source queue | `push_queue` |
| `MQTT_HOST` | MQTT broker host | `127.0.0.1` |
| `MQTT_TOPIC` | MQTT source topic | `push_notifications` |
| `MQTT_CLIENT_ID` | MQTT client identifier | `rabbit-sse-integrator` |
| `MQTT_USERNAME` | Optional MQTT username | unset |
| `MQTT_PASSWORD` | Optional MQTT password | unset |
| `MQTT_KEEP_ALIVE` | MQTT keep-alive interval in seconds | `30` |
| `MQTT_QOS` | MQTT subscription QoS: `0`, `1`, or `2` | `1` |
| `KAFKA_BROKERS` | Kafka bootstrap brokers | `127.0.0.1:9092` |
| `KAFKA_TOPIC` | Kafka source topic | `push_notifications` |
| `KAFKA_GROUP_ID` | Kafka consumer group | `rabbit-sse-integrator` |
| `COAP_BIND` | Local CoAP UDP bind address | `0.0.0.0:5683` |

Unknown `SUBSCRIBER_PROTOCOL` values stop startup with an error. `PORT` must be a valid unsigned 16-bit TCP port.

The MQTT implementation currently connects to TCP port `1883`; it does not support a separate MQTT port environment variable.

## Protocol Examples

### RabbitMQ

```bash
RABBITMQ_URL='amqp://guest:guest@localhost:5672/%2f' \
RABBITMQ_QUEUE='push_queue' \
SUBSCRIBER_PROTOCOL='rabbitmq' \
cargo run
```

Publish a notification with `amqp-publish` or your RabbitMQ client:

```bash
amqp-publish \
  -u 'amqp://guest:guest@localhost:5672/%2f' \
  -r 'push_queue' \
  -p '{"user_id":"user-123","title":"Hello","body":{"message":"RabbitMQ works"},"timestamp":1700000000}'
```

The subscriber declares the queue if it does not exist and reconnects indefinitely if the connection is lost.

### MQTT

```bash
MQTT_HOST='127.0.0.1' \
MQTT_TOPIC='push_notifications' \
MQTT_CLIENT_ID='rabbit-sse-integrator' \
MQTT_USERNAME='' \
MQTT_PASSWORD='' \
MQTT_KEEP_ALIVE='30' \
MQTT_QOS='1' \
SUBSCRIBER_PROTOCOL='mqtt' \
cargo run
```

Example publisher using Mosquitto:

```bash
mosquitto_pub \
  -h 127.0.0.1 \
  -t push_notifications \
  -m '{"user_id":"user-123","title":"Hello","body":{"message":"MQTT works"},"timestamp":1700000000}'
```

Credentials are sent only when `MQTT_USERNAME` is non-empty.

### Kafka

```bash
KAFKA_BROKERS='127.0.0.1:9092' \
KAFKA_TOPIC='push_notifications' \
KAFKA_GROUP_ID='rabbit-sse-integrator' \
SUBSCRIBER_PROTOCOL='kafka' \
cargo run
```

Example publisher:

```bash
echo '{"user_id":"user-123","title":"Hello","body":{"message":"Kafka works"},"timestamp":1700000000}' \
  | kafka-console-producer \
      --bootstrap-server 127.0.0.1:9092 \
      --topic push_notifications
```

Kafka auto-commit is disabled. The service commits each message offset asynchronously after successful deserialization and dispatch.

### CoAP

```bash
COAP_BIND='0.0.0.0:5683' \
SUBSCRIBER_PROTOCOL='coap' \
cargo run
```

The CoAP listener is a minimal UDP transport rather than a complete CoAP library implementation. Incoming datagrams use this layout:

```text
CoAP header (4+ bytes) | 0xFF marker | notification JSON
```

Confirmable datagrams receive an acknowledgment and duplicate Confirmable messages with the same peer and message ID are ignored for 30 seconds.

## Docker

Build the image:

```bash
docker build -t rabbit-sse-integrator .
```

Run with RabbitMQ:

```bash
docker run --rm -p 8080:8080 \
  -e RABBITMQ_URL='amqp://guest:guest@host.docker.internal:5672/%2f' \
  -e RABBITMQ_QUEUE='push_queue' \
  -e SUBSCRIBER_PROTOCOL='rabbitmq' \
  rabbit-sse-integrator
```

The image exposes port `8080` and sets `HOST=0.0.0.0`, `PORT=8080`, and `SUBSCRIBER_PROTOCOL=rabbitmq` by default. Override `PORT` and republish the container port consistently if a different port is required.

For MQTT, Kafka, or CoAP, pass the appropriate environment variables and expose required ports. CoAP additionally requires UDP publication, for example:

```bash
docker run --rm -p 8080:8080 -p 5683:5683/udp \
  -e PORT=8080 \
  -e SUBSCRIBER_PROTOCOL=coap \
  -e COAP_BIND=0.0.0.0:5683 \
  rabbit-sse-integrator
```

## SSE Reliability

- The SSE broadcaster has a capacity of 100 notifications.
- If a client does not consume notifications quickly enough, it may receive lag comments such as `: lagged:<count>`.
- A comment `keep-alive` is emitted every 15 seconds when no notification arrives.
- SSE subscriptions end when the Rocket server shuts down or the broadcast channel closes.
- The service does not persist notifications or replay messages delivered before a client connected.

## Development

Build the release binary:

```bash
cargo build --release
```

Run tests:

```bash
cargo test
```

The test suite covers protocol validation, subscriber health, SSE health behavior, MQTT QoS mapping, and CoAP datagram parsing and duplicate handling.

## CI/CD

GitHub Actions runs on pushes and pull requests to `master`.

- `ci.yml` builds with Cargo, runs tests, and builds/pushes a GHCR image.
- `docker-image.yml` verifies that the Docker image builds.

On pushes to `master`, `ci.yml` logs in to GHCR and pushes:

```text
ghcr.io/<repository>:latest
```

## Project Structure

```text
.
├── src/
│   ├── adapters/
│   │   ├── inbound/sse.rs
│   │   └── outbound/
│   │       ├── rabbitmq.rs
│   │       ├── mqtt.rs
│   │       ├── kafka.rs
│   │       └── coap.rs
│   ├── app/
│   │   ├── domain.rs
│   │   ├── ports.rs
│   │   ├── service.rs
│   │   └── health.rs
│   ├── configuration/config.rs
│   └── main.rs
├── .github/workflows/
├── config.yaml
├── rocket.toml
├── Dockerfile
├── Cargo.toml
└── README.MD
```

## Contributing

Contributions are welcome. Open an issue for bugs or feature proposals, and submit a pull request with focused changes and tests.

## License

MIT is listed as the intended project license in the repository's project metadata. A dedicated `LICENSE` file is not currently present.
