FROM rust:1.93-bookworm AS builder
RUN cargo install --locked --features server --version '=1.7.0' iroh-relay

FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates && rm -rf /var/lib/apt/lists/*
COPY --from=builder /usr/local/cargo/bin/iroh-relay /usr/local/bin/
ENTRYPOINT ["iroh-relay"]
