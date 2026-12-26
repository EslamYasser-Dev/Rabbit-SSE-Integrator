# Stage 1: Build
FROM rust:latest as builder

WORKDIR /usr/src/app

# Cache dependencies
COPY Cargo.toml Cargo.lock ./
RUN mkdir src && echo "fn main() {}" > src/main.rs
RUN cargo build --release
RUN rm -rf src

# Copy source and build
COPY . .
RUN cargo build --release

# Stage 2: Runtime (minimal image)
FROM debian:bookworm-slim

# Install runtime dependencies
RUN apt-get update && apt-get install -y --no-install-recommends \
    ca-certificates \
 && rm -rf /var/lib/apt/lists/*

WORKDIR /app

# Copy compiled binary
COPY --from=builder /usr/src/app/target/release/push_notifications /app/push_notifications

# Expose port
EXPOSE 8080
ENV HOST=0.0.0.0
ENV PORT=8080
ENV SUBSCRIBER_PROTOCOL=rabbitmq

# Run the binary
CMD ["./push_notifications"]
