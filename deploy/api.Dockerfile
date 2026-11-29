# The API plus its one-shot commands (`migrate`, `bootstrap`). Build context: the repository root.
# syntax=docker/dockerfile:1

FROM rust:1.97-bookworm AS build
WORKDIR /src
COPY Cargo.toml Cargo.lock rust-toolchain.toml ./
COPY crates ./crates
# The migrations are embedded in the binary at compile time (crates/db/migrations).
RUN cargo build --release -p api --bins

FROM debian:bookworm-slim AS runtime
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --system --uid 10001 --no-create-home --shell /usr/sbin/nologin xperienz
COPY --from=build /src/target/release/api /src/target/release/migrate /src/target/release/bootstrap /usr/local/bin/
# Never run as root.
USER 10001
ENV BIND_ADDR=0.0.0.0:8080
EXPOSE 8080
CMD ["api"]
