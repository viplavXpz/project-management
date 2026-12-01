# syntax=docker/dockerfile:1
# (The syntax directive only works as the very first line.)
#
# The render service (Plan 4 Slice C, D30): 3D posters and pin snapshots, drawn by the viewer
# core in a pinned headless Chromium (`chrome-headless-shell`) with SwiftShader, so the pictures
# do not depend on a GPU. Build context: the repository root.
#
#   docker build -f deploy/render.Dockerfile -t xperienz-render .
#
# Stages:
#   viewer   builds web's viewer core (three.js and all) as one ES module (scripts/build-viewer-core.mjs)
#   browser  downloads the pinned chrome-headless-shell from Chrome for Testing
#   runtime  Node, the browser's system libraries, fonts for the badge numbers, the service
#
# The container has no ports published, runs as an unprivileged user with a read-only root and
# no capabilities, and reads only the scratch volume it shares with the workers (compose).
# Versions are pinned: the Node image to a minor, puppeteer-core in deploy/render/package.json,
# the browser below. Bump the browser and puppeteer-core together.

ARG NODE_IMAGE=node:24.22-bookworm-slim

FROM ${NODE_IMAGE} AS viewer
WORKDIR /app
COPY web/package.json web/package-lock.json ./
RUN npm ci
COPY web ./
RUN node scripts/build-viewer-core.mjs /out

FROM ${NODE_IMAGE} AS browser
ARG CHROME_VERSION=138.0.7204.94
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates unzip \
    && rm -rf /var/lib/apt/lists/*
WORKDIR /browser
RUN npx --yes @puppeteer/browsers@2.10.5 install chrome-headless-shell@${CHROME_VERSION} --path /browser \
    && ln -s /browser/chrome-headless-shell/linux-${CHROME_VERSION}/chrome-headless-shell-linux64/chrome-headless-shell /browser/chrome-headless-shell-bin

FROM ${NODE_IMAGE} AS runtime
# What chrome-headless-shell needs on Debian 12, and a font for the badge numbers.
RUN apt-get update \
    && apt-get install -y --no-install-recommends \
        fonts-liberation libasound2 libatk-bridge2.0-0 libatk1.0-0 libcairo2 libcups2 libdbus-1-3 \
        libdrm2 libexpat1 libgbm1 libglib2.0-0 libnspr4 libnss3 libpango-1.0-0 libx11-6 libxcb1 \
        libxcomposite1 libxdamage1 libxext6 libxfixes3 libxkbcommon0 libxrandr2 \
    && rm -rf /var/lib/apt/lists/*
WORKDIR /srv/render
COPY deploy/render/package.json ./package.json
RUN npm install --omit=dev --no-audit --no-fund
COPY deploy/render/render.mjs ./render.mjs
COPY --from=viewer /out ./dist
COPY --from=browser /browser /browser
ENV CHROME_PATH=/browser/chrome-headless-shell-bin \
    SCRATCH_ROOT=/scratch \
    PORT=8090 \
    NODE_ENV=production
# The workers' scratch volume is mounted at /scratch (read-only here).
USER node
EXPOSE 8090
HEALTHCHECK --interval=15s --timeout=20s --start-period=30s --retries=3 \
    CMD node -e "fetch('http://127.0.0.1:8090/healthz').then(r=>process.exit(r.ok?0:1)).catch(()=>process.exit(1))"
CMD ["node", "render.mjs"]
