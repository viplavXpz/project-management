# syntax=docker/dockerfile:1
# (The syntax directive only works as the very first line.)
#
# The media worker (`xp-worker`, crates/worker) with its pinned media tools. Build context: the
# repository root.
#
#   docker build -f deploy/worker.Dockerfile -t xperienz-worker .                 # runtime image
#   docker build -f deploy/worker.Dockerfile --target test -t xperienz-worker-test .   # tests
#
# Stages:
#   build    compiles the worker (Rust version = rust-toolchain.toml, same Debian as the runtime)
#   fetch    downloads Node and KTX-Software and verifies their SHA-256, installs the Node tools
#   tools    Debian + every media tool; shared by `runtime` and `test`, so tests use exactly the
#            tool versions production uses
#   test     tools + the Rust toolchain (deploy/docker-compose.dev.yml `worker-test`)
#   runtime  tools + the binary, non-root (the default target)
#
# Every version is pinned. The apt pins are Debian 13.8's current versions: when Debian ships a
# security update the old version leaves the mirror and the build fails at apt-get, which is the
# signal to bump the pin here deliberately (apt-cache policy <package> in debian:13.8-slim).

ARG DEBIAN_IMAGE=debian:13.8-slim

FROM rust:1.97.0-trixie AS build
WORKDIR /src
COPY Cargo.toml Cargo.lock rust-toolchain.toml ./
COPY crates ./crates
# --locked: exactly the dependency versions in Cargo.lock.
RUN cargo build --release --locked -p worker --bin xp-worker

FROM ${DEBIAN_IMAGE} AS fetch
ARG NODE_VERSION=24.22.3
ARG NODE_SHA256=4f2b175a6d53a5c617a80dba2676238a0688cef28c6da4eba35c7d844e66fcfb
ARG KTX_VERSION=4.4.2
ARG KTX_SHA256=ca635ed489d8bf54fac8d7687056c651193de0740830a7738cc034adc63e3027
ARG OCIO_CG_RELEASE=v2.1.0-v2.2.0
ARG OCIO_CG_FILE=cg-config-v2.1.0_aces-v1.3_ocio-v2.1.ocio
ARG OCIO_CG_SHA256=a739152e0eab9d0a5c64399d97b9a9b7fe6c1e7303e3b5f47f332a10fee604e4
RUN apt-get update \
    && apt-get install -y --no-install-recommends \
        ca-certificates=20250419+deb13u1 curl=8.14.1-2+deb13u7 xz-utils=5.8.1-1+deb13u2 \
    && rm -rf /var/lib/apt/lists/*
WORKDIR /fetch
# Node: the official x64 tarball, checked against the SHA-256 from nodejs.org's SHASUMS256.txt.
RUN curl -fsSLo node.tar.xz "https://nodejs.org/dist/v${NODE_VERSION}/node-v${NODE_VERSION}-linux-x64.tar.xz" \
    && echo "${NODE_SHA256}  node.tar.xz" | sha256sum -c - \
    && mkdir -p /opt/node \
    && tar -xJf node.tar.xz -C /opt/node --strip-components=1 --no-same-owner \
    && rm node.tar.xz \
    && rm -rf /opt/node/include /opt/node/share/doc /opt/node/share/man
# KTX-Software (`ktx create` for KTX2/Basis textures): the release .deb, checksum from GitHub.
RUN curl -fsSLo ktx.deb "https://github.com/KhronosGroup/KTX-Software/releases/download/v${KTX_VERSION}/KTX-Software-${KTX_VERSION}-Linux-x86_64.deb" \
    && echo "${KTX_SHA256}  ktx.deb" | sha256sum -c -
# The ACES CG config for OpenColorIO (D16). Debian's OpenImageIO links OCIO 2.1, which has no
# built-in configs (`ocio://...` needs 2.2+), so the config file is shipped instead: the
# release built for OCIO 2.1. It is self-contained (no LUT files).
RUN mkdir -p /opt/ocio     && curl -fsSLo /opt/ocio/cg-config.ocio "https://github.com/AcademySoftwareFoundation/OpenColorIO-Config-ACES/releases/download/${OCIO_CG_RELEASE}/${OCIO_CG_FILE}"     && echo "${OCIO_CG_SHA256}  /opt/ocio/cg-config.ocio" | sha256sum -c -
# glTF-Transform and the Khronos validator, exactly as in the committed lockfile.
ENV PATH=/opt/node/bin:$PATH
WORKDIR /opt/worker-tools
COPY deploy/worker-tools/package.json deploy/worker-tools/package-lock.json ./
RUN npm ci --omit=dev --no-audit --no-fund \
    && npm cache clean --force
COPY deploy/worker-tools/gltf-validator.mjs ./gltf-validator.mjs

FROM ${DEBIAN_IMAGE} AS tools
RUN apt-get update \
    && apt-get install -y --no-install-recommends \
        ca-certificates=20250419+deb13u1 \
        tini=0.19.0-3+b8 \
        ffmpeg=7:7.1.5-0+deb13u1 \
        libvips-tools=8.16.1-1+deb13u2 \
        openimageio-tools=2.5.18.0+dfsg-1+b1 \
    && rm -rf /var/lib/apt/lists/*
COPY --from=fetch /fetch/ktx.deb /tmp/ktx.deb
RUN apt-get update \
    && apt-get install -y --no-install-recommends /tmp/ktx.deb \
    && rm -rf /var/lib/apt/lists/* /tmp/ktx.deb \
    && ldconfig
COPY --from=fetch /opt/node /opt/node
COPY --from=fetch /opt/ocio /opt/ocio
COPY --from=fetch /opt/worker-tools /opt/worker-tools
RUN ln -s /opt/worker-tools/node_modules/.bin/gltf-transform /usr/local/bin/gltf-transform \
    && printf '#!/bin/sh\nexec /opt/node/bin/node /opt/worker-tools/gltf-validator.mjs "$@"\n' > /usr/local/bin/gltf-validator \
    && chmod 0755 /usr/local/bin/gltf-validator
ENV PATH=/opt/node/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin \
    # The root filesystem is read-only in production; HOME points at the /tmp tmpfs so tools that
    # touch a cache directory do not fail. Large temporaries belong in the job's scratch dir.
    HOME=/tmp \
    # The ACES CG config (D16); tools.rs passes OCIO through to the tools.
    OCIO=/opt/ocio/cg-config.ocio
# Smoke test: every tool runs and reports its version; ffmpeg has libx264.
RUN ffmpeg -hide_banner -encoders | grep -q libx264 && ffmpeg -hide_banner -version | head -1 \
    && vips --version \
    && oiiotool --version     && oiiotool --colorconfiginfo | grep -q "ACEScg" \
    && gltf-transform --version \
    && gltf-validator --version \
    && ktx --version
# The worker's unprivileged user; /scratch is owned by it so a fresh named volume inherits that.
RUN useradd --system --uid 10001 --no-create-home --shell /usr/sbin/nologin xperienz \
    && mkdir -p /scratch \
    && chown 10001:10001 /scratch

FROM tools AS test
# The Rust toolchain from the official image (same version as rust-toolchain.toml) plus a C
# toolchain for crates with build scripts. Dev only: never shipped.
COPY --from=rust:1.97.0-trixie /usr/local/rustup /usr/local/rustup
COPY --from=rust:1.97.0-trixie /usr/local/cargo /usr/local/cargo
RUN apt-get update \
    && apt-get install -y --no-install-recommends \
        gcc=4:14.2.0-1 g++=4:14.2.0-1 libc6-dev=2.41-12+deb13u5 make=4.4.1-2 cmake=3.31.6-2 \
        pkg-config=1.8.1-4 \
    && rm -rf /var/lib/apt/lists/*
ENV RUSTUP_HOME=/usr/local/rustup \
    CARGO_HOME=/usr/local/cargo \
    PATH=/usr/local/cargo/bin:/opt/node/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin \
    HOME=/root
WORKDIR /src
# Install the components rust-toolchain.toml asks for now, not on every test run.
COPY rust-toolchain.toml ./
RUN cargo --version && cargo clippy --version
CMD ["cargo", "test", "--locked", "-p", "worker", "--features", "media-tools"]

FROM tools AS runtime
COPY --from=build /src/target/release/xp-worker /usr/local/bin/xp-worker
# Never run as root.
USER 10001
WORKDIR /scratch
ENV SCRATCH_DIR=/scratch
# `xp-worker healthcheck`: database ping plus a heartbeat file younger than 90 s.
HEALTHCHECK --interval=30s --timeout=10s --start-period=30s --retries=3 CMD ["xp-worker", "healthcheck"]
ENTRYPOINT ["tini", "--", "xp-worker"]
