# syntax=docker/dockerfile:1
# (The syntax directive only works as the very first line.)
#
# The SvelteKit web app (adapter-node). Build context: the repository root.
# The Node image is pinned to a minor version (bump it deliberately).

# node:24.22-bookworm-slim
FROM node:24.22-bookworm-slim@sha256:873f586f3794f52281bd039bf02c048a0be08fde619338f9941bad1eb6b34530 AS build
WORKDIR /app
COPY web/package.json web/package-lock.json ./
RUN npm ci
COPY web ./
# Plan 8 H4: the correction-path page renders this document, at the same relative place as in
# the repository (/app/src/... -> /docs/...).
COPY docs/operations/correcting-recorded-decisions.md /docs/operations/correcting-recorded-decisions.md
RUN npm run build

FROM node:24.22-bookworm-slim@sha256:873f586f3794f52281bd039bf02c048a0be08fde619338f9941bad1eb6b34530 AS deps
WORKDIR /app
COPY web/package.json web/package-lock.json ./
RUN npm ci --omit=dev --ignore-scripts --no-audit --no-fund

FROM node:24.22-bookworm-slim@sha256:873f586f3794f52281bd039bf02c048a0be08fde619338f9941bad1eb6b34530 AS runtime
WORKDIR /app
ENV NODE_ENV=production
# adapter-node bundles devDependencies only: the packages of "dependencies" stay imports.
COPY --from=build /app/build ./build
COPY --from=build /app/package.json ./package.json
COPY --from=deps /app/node_modules ./node_modules
COPY deploy/web-healthcheck.mjs ./healthcheck.mjs
COPY deploy/web-check-packages.mjs /tmp/check/web-check-packages.mjs
RUN cp /tmp/check/web-check-packages.mjs ./web-check-packages.mjs && node web-check-packages.mjs && rm ./web-check-packages.mjs
# STORAGE_ORIGINS (the media origins added to the Content-Security-Policy, D22) is read at
# runtime from the container environment (deploy/docker-compose.yml), not baked in here, so one
# build serves every environment. There is deliberately no default.
# Never run as root (the official image ships an unprivileged `node` user).
USER node
ENV PORT=3000
EXPOSE 3000
HEALTHCHECK --interval=10s --timeout=6s --start-period=15s --retries=3 CMD ["node", "healthcheck.mjs"]
CMD ["node", "build"]
