# syntax=docker/dockerfile:1

FROM rust:1.100.1-slim-trixie AS chef
# Outranks backend/rust-toolchain.toml, whose `components` list would otherwise make rustup
# download clippy and rustfmt inside the image build.
ENV RUSTUP_TOOLCHAIN=1.100.1 SQLX_OFFLINE=true
RUN cargo install cargo-chef --version 0.1.79 --locked
WORKDIR /src

FROM chef AS planner
COPY backend/ ./
RUN cargo chef prepare --recipe-path recipe.json

FROM chef AS builder
COPY --from=planner /src/recipe.json recipe.json
RUN cargo chef cook --profile dist --locked -p axon --no-default-features --features server --recipe-path recipe.json
COPY backend/ ./
RUN cargo build --profile dist --locked -p axon --no-default-features --features server

FROM debian:trixie-slim AS runtime
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/* \
    && groupadd --gid 10001 axon \
    && useradd --uid 10001 --gid 10001 --no-create-home --shell /usr/sbin/nologin axon

# Create /etc/axon explicitly: COPY --chmod=644 would otherwise create it without +x.
RUN install -d -m 755 /etc/axon

COPY --from=builder /src/target/dist/axon /usr/local/bin/axon
COPY --chmod=644 backend/config/default.toml /etc/axon/default.toml
COPY --chmod=644 backend/config/development.toml /etc/axon/development.toml
COPY --chmod=644 backend/config/qa.toml /etc/axon/qa.toml
COPY --chmod=644 backend/config/production.toml /etc/axon/production.toml

ENV AXON_CONFIG_DIR=/etc/axon
USER 10001:10001
EXPOSE 8080 8081
HEALTHCHECK --interval=5s --timeout=6s --start-period=30s --retries=5 CMD ["axon", "healthcheck"]
ENTRYPOINT ["axon"]
CMD ["serve"]
