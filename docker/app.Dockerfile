# From VisualCI (Apache-2.0), changed: Fleetlayer cloud's names, no renderer or skills.
# Fleetlayer cloud on Laravel Rust (app/): one image for every process. `serve` is the web server (port 5150),
# `queue:work` a worker, `schedule:work` the scheduler, `migrate --force` the migrations (the deploy's hook). The
# React frontend's build is the image's public/, next to the binary's base path, so the web server serves it and its
# Content-Security-Policy hashes the very page it serves (app/src/http/security.rs refuses to boot without it).

FROM node:24-trixie-slim@sha256:83079001d4ca6bf276035aa1c7b819b9542fc87a858a4fdc52ccc014bbf92143 AS frontend
WORKDIR /src/frontend
COPY frontend/package.json frontend/package-lock.json* frontend/pnpm-lock.yaml* ./
RUN corepack enable && (if [ -f pnpm-lock.yaml ]; then pnpm install --frozen-lockfile; else npm ci; fi)
COPY frontend/ ./
# 1 in CI's production image: the app's Plausible snippet (frontend/analytics.ts).
ARG FLEETLAYER_ANALYTICS=0
ENV FLEETLAYER_ANALYTICS=${FLEETLAYER_ANALYTICS}
RUN if [ -f pnpm-lock.yaml ]; then pnpm build; else npm run build; fi

# cargo-chef: the dependencies build in a layer of their own, rebuilt only when a Cargo.toml or Cargo.lock changes.
FROM rust:1.99.1-trixie@sha256:8a4e90c7946b74626488b1446f712c0fe0ed1a596cbd3d871684bc9c5433ae07 AS chef
RUN cargo install cargo-chef --locked
WORKDIR /src

# The root workspace: the app and the settings crates it uses by path (envschema)
FROM chef AS planner
COPY Cargo.toml Cargo.lock ./
COPY crates/ crates/
COPY app/ app/
RUN cargo chef prepare --recipe-path /recipe.json

FROM chef AS build
COPY --from=planner /recipe.json /recipe.json
RUN cargo chef cook --release --locked -p fleetlayer-cloud --recipe-path /recipe.json
COPY Cargo.toml Cargo.lock ./
COPY crates/ crates/
COPY app/ app/
ARG BUILD_SHA=dev
ENV BUILD_SHA=${BUILD_SHA}
RUN cargo build --release --locked -p fleetlayer-cloud --bin fleetlayer-cloud

FROM debian:trixie-slim@sha256:8aa5a7bf5a1955bddbe7d74fcdd0b91ab30e74362a8b73af672b0481b35b44a0
# Debian's security fixes land before the base image is rebuilt, so upgrade at build time (Trivy scans the result).
# APT_DAY changes daily (CI passes the date), so the build cache can't keep an upgrade from an earlier day.
ARG APT_DAY=unset
RUN echo "apt upgrade for $APT_DAY" && apt-get update && apt-get upgrade -y --no-install-recommends \
 && apt-get install -y --no-install-recommends ca-certificates && rm -rf /var/lib/apt/lists/* \
 && useradd --uid 10001 --create-home fleetlayer
WORKDIR /app
COPY --from=build /src/target/release/fleetlayer-cloud /usr/local/bin/fleetlayer-cloud
COPY --from=frontend /src/frontend/dist ./public
# Laravel's storage directory (framework files). The pods' root filesystem is read-only, so the deployment mounts an
# emptyDir here; caches, sessions and the queue are in Postgres (CACHE_STORE, SESSION_DRIVER, QUEUE_CONNECTION).
RUN mkdir -p storage/app storage/framework storage/logs && chown -R fleetlayer:fleetlayer storage
USER fleetlayer
ENV APP_ENV=production APP_BASE_PATH=/app SERVER_HOST=0.0.0.0 SERVER_PORT=5150 LOG_CHANNEL=stderr
EXPOSE 5150
ENTRYPOINT ["/usr/local/bin/fleetlayer-cloud"]
CMD ["serve"]
