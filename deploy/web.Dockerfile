# The SvelteKit web app (adapter-node). Build context: the repository root.
# syntax=docker/dockerfile:1

FROM node:24-bookworm-slim AS build
WORKDIR /app
COPY web/package.json web/package-lock.json ./
RUN npm ci
COPY web ./
RUN npm run build

FROM node:24-bookworm-slim AS runtime
WORKDIR /app
ENV NODE_ENV=production
# adapter-node bundles what it needs; only the build output and `type: module` are required.
COPY --from=build /app/build ./build
COPY --from=build /app/package.json ./package.json
# Never run as root (the official image ships an unprivileged `node` user).
USER node
ENV PORT=3000
EXPOSE 3000
CMD ["node", "build"]
