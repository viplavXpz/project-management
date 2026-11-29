# syntax=docker/dockerfile:1
# (The syntax directive only works as the very first line.)
#
# The SvelteKit web app (adapter-node). Build context: the repository root.
# The Node image is pinned to a minor version (bump it deliberately).

FROM node:24.22-bookworm-slim AS build
WORKDIR /app
COPY web/package.json web/package-lock.json ./
RUN npm ci
COPY web ./
RUN npm run build

FROM node:24.22-bookworm-slim AS runtime
WORKDIR /app
ENV NODE_ENV=production
# adapter-node bundles what it needs; only the build output and `type: module` are required.
COPY --from=build /app/build ./build
COPY --from=build /app/package.json ./package.json
COPY deploy/web-healthcheck.mjs ./healthcheck.mjs
# Never run as root (the official image ships an unprivileged `node` user).
USER node
ENV PORT=3000
EXPOSE 3000
HEALTHCHECK --interval=10s --timeout=6s --start-period=15s --retries=3 CMD ["node", "healthcheck.mjs"]
CMD ["node", "build"]
