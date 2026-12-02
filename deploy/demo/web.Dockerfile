# syntax=docker/dockerfile:1
# The product's web image (deploy/web.Dockerfile, tagged xperienz-demo-web-product) plus the packages
# its server code imports at run time. The product's image does not ship them yet, so pages that use
# them answer 500 there: demo/product-findings.md, number 1. Context: the repository root.
FROM node:24.22-bookworm-slim@sha256:873f586f3794f52281bd039bf02c048a0be08fde619338f9941bad1eb6b34530 AS deps
WORKDIR /app
COPY web/package.json web/package-lock.json ./
RUN npm ci --omit=dev --ignore-scripts --no-audit --no-fund

FROM xperienz-demo-web-product
COPY --from=deps /app/node_modules ./node_modules
