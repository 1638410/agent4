# ── Build stage ───────────────────────────────────────────────
FROM rust:1.78-slim-bookworm AS builder
WORKDIR /app
COPY Cargo.toml Cargo.lock* ./
COPY src/ src/
COPY config/ config/
RUN cargo build --release

# ── Runtime stage ────────────────────────────────────────────
FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y ca-certificates && rm -rf /var/lib/apt/lists/*
COPY --from=builder /app/target/release/agent4 /usr/local/bin/
COPY config/ /etc/agent4/config/
EXPOSE 8080
ENV AGENT4_CONFIG=/etc/agent4/config/app.json
ENV RUST_LOG=info
CMD ["agent4", "serve"]
