# syntax=docker/dockerfile:1
# The production database image: the official Postgres plus WAL-G (continuous WAL archiving and
# point-in-time restore, Plan 8 H8 / D20), the logging settings of H5 and the archive settings.
# Build context: deploy/.
#
#   docker build -f deploy/postgres.Dockerfile -t xperienz-postgres deploy
#   docker run --rm xperienz-postgres wal-g --version
#
# Pinned (O-8/W-14): the base image by digest (tag in the comment), the WAL-G release binary by
# SHA-256 (the .sha256 files published next to each release asset). To bump WAL-G, change
# WALG_VERSION and both hashes together, then run the local rehearsal in deploy/backup/README.md.

# postgres:18.7
ARG POSTGRES_IMAGE=postgres:18.7@sha256:64c8b0d31e4ab6ea665e8426ea406a94bf52de3c05b3a4a8bf713704eefa9328

FROM ${POSTGRES_IMAGE}
ARG TARGETARCH
ARG WALG_VERSION=v3.0.10
ARG WALG_SHA256_AMD64=03ead332e08282be8e57dc10762fd2c418ba6a38262f6e3d096252ef45339fd5
ARG WALG_SHA256_ARM64=b472c96cf4b34377bf45a7c2cc3bc7a60e8eef369c7e956786143bebd378ed0c

# curl only to fetch the one release file; removed again. The binary is the PostgreSQL build of
# WAL-G for Ubuntu 24.04 (glibc, libsodium for the encryption built in).
RUN set -eux; \
    case "${TARGETARCH:-amd64}" in \
      amd64) arch=amd64; sha="$WALG_SHA256_AMD64" ;; \
      arm64) arch=aarch64; sha="$WALG_SHA256_ARM64" ;; \
      *) echo "unsupported architecture ${TARGETARCH}" >&2; exit 1 ;; \
    esac; \
    apt-get update; \
    apt-get install -y --no-install-recommends ca-certificates curl; \
    curl -fsSL -o /tmp/wal-g.tar.gz \
      "https://github.com/wal-g/wal-g/releases/download/${WALG_VERSION}/wal-g-pg-24.04-${arch}.tar.gz"; \
    echo "${sha}  /tmp/wal-g.tar.gz" | sha256sum -c -; \
    tar -xzf /tmp/wal-g.tar.gz -C /usr/local/bin; \
    mv "/usr/local/bin/wal-g-pg-24.04-${arch}" /usr/local/bin/wal-g; \
    chmod 0755 /usr/local/bin/wal-g; \
    rm -f /tmp/wal-g.tar.gz; \
    apt-get purge -y --auto-remove curl; \
    rm -rf /var/lib/apt/lists/*; \
    wal-g --version

COPY postgres/walg-env.sh /usr/local/bin/xp-walg
COPY postgres/postgresql.conf /etc/postgresql/postgresql.conf
COPY postgres/conf.d/ /etc/postgresql/conf.d/
RUN chmod 0755 /usr/local/bin/xp-walg

# The entrypoint (docker-entrypoint.sh) is the official one. The configuration file is ours: it
# includes the cluster's own postgresql.conf, then everything in conf.d.
CMD ["postgres", "-c", "config_file=/etc/postgresql/postgresql.conf"]
