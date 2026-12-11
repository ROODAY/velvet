# Build from the repository root:
#   docker build -f deploy/server/Dockerfile -t prio-server .

# ---- Stage 1: build the binary ----
FROM rust:1-bookworm AS build

WORKDIR /src
# The whole workspace: Cargo needs every member's manifest to resolve it.
# rust-toolchain.toml is left out: it would make rustup download a second
# toolchain (with the wasm target) on top of the image's.
COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
COPY apps/mobile/rust ./apps/mobile/rust

RUN cargo build --release --locked -p prio-server \
    && mkdir -p /out/data \
    && cp target/release/prio-server /out/prio-server

# ---- Stage 2: the binary on distroless (glibc, no shell) ----
FROM gcr.io/distroless/cc-debian12:nonroot

LABEL org.opencontainers.image.source="https://github.com/ROODAY/prio" \
      org.opencontainers.image.title="prio-server" \
      org.opencontainers.image.description="Prio server: accounts, sync and instant-sync pushes" \
      org.opencontainers.image.licenses="AGPL-3.0-only"

COPY --from=build /out/prio-server /usr/local/bin/prio-server
COPY --from=build --chown=nonroot:nonroot /out/data /data

# /data holds both databases: the sync data (taskchampion-sync-server.sqlite3)
# and accounts (prio-server.sqlite3).
ENV LISTEN=0.0.0.0:8080 \
    DATA_DIR=/data

VOLUME /data
EXPOSE 8080
USER nonroot
ENTRYPOINT ["/usr/local/bin/prio-server"]
