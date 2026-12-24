# Minimal Dockerfile for Glama.ai MCP listing
# The container starts the MCP server in stdio mode.
FROM rust:1.82-slim AS builder

WORKDIR /app
COPY . .
RUN cargo build --release -p cli

FROM debian:bookworm-slim

RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates curl && rm -rf /var/lib/apt/lists/*

COPY --from=builder /app/target/release/vix /usr/local/bin/vix

# Default profile directory inside the container
RUN mkdir -p /data/profile
VOLUME /data/profile

# MCP stdio mode (Glama introspection uses stdio)
ENTRYPOINT ["vix", "--profile", "/data/profile", "mcp"]
