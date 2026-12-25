#[derive(Debug, Clone)]
pub struct AppConfig {
    pub address: String,
    pub port: u16,
    pub subscriber_protocol: String,
}

impl AppConfig {
    pub fn validate_protocol(protocol: &str) -> Result<String, String> {
        let protocol = protocol.to_lowercase();
        if matches!(protocol.as_str(), "rabbitmq" | "mqtt" | "kafka" | "coap") {
            Ok(protocol)
        } else {
            Err(format!(
                "Unsupported SUBSCRIBER_PROTOCOL '{}'; expected rabbitmq, mqtt, kafka, or coap",
                protocol
            ))
        }
    }

    pub fn from_env() -> Result<Self, String> {
        let address = std::env::var("HOST").unwrap_or_else(|_| "0.0.0.0".to_string());
        let port = std::env::var("PORT")
            .unwrap_or_else(|_| "8761".to_string())
            .parse::<u16>()
            .map_err(|_| "PORT must be a valid TCP port".to_string())?;
        let subscriber_protocol = Self::validate_protocol(
            &std::env::var("SUBSCRIBER_PROTOCOL").unwrap_or_else(|_| "rabbitmq".to_string()),
        )?;
        Ok(Self {
            address,
            port,
            subscriber_protocol,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_supported_protocols_case_insensitively() {
        assert_eq!(
            AppConfig::validate_protocol("RabbitMQ").unwrap(),
            "rabbitmq"
        );
        assert_eq!(AppConfig::validate_protocol("MQTT").unwrap(), "mqtt");
        assert_eq!(AppConfig::validate_protocol("Kafka").unwrap(), "kafka");
        assert_eq!(AppConfig::validate_protocol("CoAP").unwrap(), "coap");
    }

    #[test]
    fn rejects_unknown_protocol() {
        assert!(AppConfig::validate_protocol("websocket").is_err());
    }
}
