# syntax=docker/dockerfile:1
#
# The demo stack's server image (API, notifier, migrations): deploy/api.Dockerfile with the
# `xp-demo` binary (deploy/demo/app) instead of the release binaries, because the demo needs the
# `test-endpoints` feature, which the product refuses in a release build. Build context: the
# repository root. Never deploy this image: it can sign in as anyone and wipe the database.

# rust:1.97.0-bookworm
FROM rust:1.97.0-bookworm@sha256:8fa55b2f3ddf97471ab6a767bfa3f37e6bad0986ba823e75fea57e2a2a5c3073 AS build
WORKDIR /src
COPY Cargo.toml Cargo.lock rust-toolchain.toml ./
COPY crates ./crates
# `db/testing` embeds the invariant checks.
COPY scripts/invariants.sql scripts/invariants.allow ./scripts/
COPY deploy/demo/app ./deploy/demo/app
# The product's own lock file: the same dependency versions (cargo only removes what it does not
# need and adds this package). Few jobs: the machine is shared. The cache mounts make a rebuild
# after a product change quick.
RUN --mount=type=cache,id=xp-demo-registry,target=/usr/local/cargo/registry     --mount=type=cache,id=xp-demo-target,target=/target     cp Cargo.lock deploy/demo/app/Cargo.lock     && cd deploy/demo/app     && CARGO_TARGET_DIR=/target CARGO_INCREMENTAL=0 cargo build --jobs 4     && cp /target/debug/xp-demo /xp-demo

# debian:12.13-slim
FROM debian:12.13-slim@sha256:67b30a61dc87758f0caf819646104f29ecbda97d920aaf5edc834128ac8493d3 AS runtime
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --system --uid 10001 --no-create-home --shell /usr/sbin/nologin xperienz \
    && mkdir -p /capture && chown 10001:10001 /capture
COPY --from=build /xp-demo /usr/local/bin/xp-demo
USER 10001
ENV BIND_ADDR=0.0.0.0:8080
EXPOSE 8080
HEALTHCHECK --interval=10s --timeout=6s --start-period=20s --retries=3 CMD ["xp-demo", "healthcheck"]
CMD ["xp-demo", "api"]
