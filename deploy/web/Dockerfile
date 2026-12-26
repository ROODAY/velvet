# Build from the repository root:
#   docker build -f deploy/web/Dockerfile -t velvet-web .
# Add `--build-arg VELVET_COMMIT=$(git rev-parse --short=7 HEAD)` to show the commit in Settings > About.

# ---- Stage 1: build the wasm package and the Vite app ----
FROM rust:1-bookworm AS build

RUN apt-get update \
    && apt-get install -y --no-install-recommends clang llvm ca-certificates curl \
    && curl -fsSL https://deb.nodesource.com/setup_22.x | bash - \
    && apt-get install -y --no-install-recommends nodejs \
    && rm -rf /var/lib/apt/lists/*

RUN rustup target add wasm32-unknown-unknown \
    && cargo install wasm-pack --version 0.13.1 --locked

# Same compiler overrides as the CI wasm and web jobs.
ENV CC_wasm32_unknown_unknown=clang \
    AR_wasm32_unknown_unknown=llvm-ar
# The wasm without its debug names, so the download is smaller. Set here, not in Cargo.toml: the server's and the
# CLI's crash traces stay readable.
ENV CARGO_PROFILE_RELEASE_STRIP=true

WORKDIR /src
# Workspace manifest members: velvet-core, velvet-cli, velvet-wasm, velvet-strength, velvet-server and the mobile bridge crate.
COPY Cargo.toml Cargo.lock rust-toolchain.toml ./
COPY crates ./crates
COPY apps/mobile/rust ./apps/mobile/rust

WORKDIR /src/apps/web
COPY apps/web/package.json apps/web/package-lock.json ./
RUN npm ci
COPY apps/web ./
# The short commit shown in Settings > About; without it (no .git in the image build) the app says "dev".
ARG VELVET_COMMIT=
ENV VELVET_COMMIT=${VELVET_COMMIT}
# `npm run build` runs wasm-pack, tsc -b and vite build.
RUN npm run build

# ---- Stage 2: serve dist/ ----
FROM nginxinc/nginx-unprivileged:1.27-alpine

LABEL org.opencontainers.image.source="https://github.com/porplehq/velvet" \
      org.opencontainers.image.title="velvet-web" \
      org.opencontainers.image.description="Velvet web app, static files served by nginx" \
      org.opencontainers.image.licenses="AGPL-3.0-only"

COPY deploy/web/nginx.conf /etc/nginx/conf.d/default.conf
COPY deploy/web/security-headers.conf /etc/nginx/snippets/security-headers.conf
COPY --from=build /src/apps/web/dist /usr/share/nginx/html

EXPOSE 8080
