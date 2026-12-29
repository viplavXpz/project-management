# syntax=docker/dockerfile:1
# (The syntax directive only works as the very first line.)
#
# The API plus its one-shot commands (`migrate`, `bootstrap`, `phones-tidy`, `unreachable-tidy`) and the notification service
# (`xp-notifier`, Plan 7: compose service `notifier`) and the watchdog (`watchdog`, Plan 8 H7:
# compose service `watchdog`). Build context: the repository root.
# Base images are pinned to a minor version (bump them deliberately); the Rust version matches
# rust-toolchain.toml.

# rust:1.97.0-bookworm
FROM rust:1.97.0-bookworm@sha256:8fa55b2f3ddf97471ab6a767bfa3f37e6bad0986ba823e75fea57e2a2a5c3073 AS build
WORKDIR /src
COPY Cargo.toml Cargo.lock rust-toolchain.toml ./
COPY crates ./crates
# The migrations are embedded in the binary at compile time (crates/db/migrations).
# --locked: build exactly the dependency versions in Cargo.lock, never newer ones.
RUN cargo build --release --locked -p api -p notify --bins

# debian:12.13-slim
FROM debian:12.13-slim@sha256:67b30a61dc87758f0caf819646104f29ecbda97d920aaf5edc834128ac8493d3 AS runtime
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --system --uid 10001 --no-create-home --shell /usr/sbin/nologin xperienz
COPY --from=build /src/target/release/api /src/target/release/migrate /src/target/release/bootstrap \
     /src/target/release/phones-tidy /src/target/release/unreachable-tidy \
     /src/target/release/xp-notifier /src/target/release/watchdog \
     /usr/local/bin/
# Never run as root.
USER 10001
ENV BIND_ADDR=0.0.0.0:8080
EXPOSE 8080
# `api healthcheck` calls GET /api/health on the local server (the image has no curl).
HEALTHCHECK --interval=10s --timeout=6s --start-period=20s --retries=3 CMD ["api", "healthcheck"]
CMD ["api"]
