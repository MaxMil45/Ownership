# The ownership engine in one image: the `oe` command and the built web app.
# Built and started by docker/compose.yaml (profile "app"):
#   docker compose -f docker/compose.yaml --profile app up -d --build
# See docs/how-to-run.md, "With Docker only".

# 1. The web app (static files in web/dist).
FROM node:22-bookworm-slim AS web
WORKDIR /src/web
COPY web/package.json web/package-lock.json ./
RUN npm ci --no-audit --no-fund
COPY web/ ./
RUN npm run build

# 2. The oe command. Migrations, study and model specs are compiled in.
FROM rust:1-bookworm AS oe
WORKDIR /src
COPY Cargo.toml Cargo.lock rust-toolchain.toml ./
COPY crates crates
COPY migrations migrations
COPY studies studies
COPY models models
RUN cargo build --release --locked -p oe-cli

# 3. What runs: oe, the web app, certificates for the SEC's https. Not root.
FROM debian:bookworm-slim
RUN apt-get update \
 && apt-get install -y --no-install-recommends ca-certificates \
 && rm -rf /var/lib/apt/lists/* \
 && useradd --create-home --uid 10001 oe \
 && mkdir -p /app/data \
 && chown oe:oe /app/data
WORKDIR /app
COPY --from=oe /src/target/release/oe /usr/local/bin/oe
COPY --from=web /src/web/dist /app/web/dist
COPY registry /app/registry
USER oe
# Downloads land in /app/data (a volume); `oe` reads web/dist and registry/
# relative to /app, as it does from the repository root.
CMD ["oe", "serve", "--container"]
