# AnnexOne for a real server: one small image with the API (one Rust binary) and the built app it serves.
# compose.production.yaml builds and runs it with MongoDB, Redis and Caddy (HTTPS).
FROM node:26-alpine AS web
WORKDIR /src/frontend
COPY frontend/package.json frontend/package-lock.json ./
RUN npm ci
COPY frontend/ ./
# The app's version, at the project's root, as vite.config.ts reads it.
COPY VERSION /src/VERSION
# The app's own address, and the master console's (master.DOMAIN when it is blank); .env is not copied in, so compose passes both.
ARG DOMAIN=
ARG MASTER_HOST=
RUN npm run build

FROM rust:alpine AS api
# linux-headers: the MongoDB driver's TLS library (aws-lc, in C) includes the kernel's random.h.
RUN apk add --no-cache musl-dev linux-headers
WORKDIR /src/backend
COPY backend/.cargo ./.cargo
COPY backend/Cargo.toml backend/Cargo.lock ./
# The dependencies build first, in a layer of their own, so a change to the API's code rebuilds only the API.
# The empty program uses none of them, which cargo would warn of one by one; the API's own build below still warns.
RUN mkdir src && echo "fn main() {}" > src/main.rs && CARGO_BUILD_WARNINGS=allow cargo build --release --locked && rm -rf src
COPY backend/src ./src
COPY VERSION /src/VERSION
RUN touch src/main.rs && cargo build --release --locked && mkdir -p /out/data/uploads /out/data/downloads /out/data/backups /out/data/logs && cp target/release/annexprime /out/annexprime

FROM gcr.io/distroless/static-debian13:nonroot
COPY --from=mwader/static-ffmpeg:9.1-1 /ffmpeg /usr/local/bin/ffmpeg
COPY --from=api /out/annexprime /app/annexprime
# Uploaded files and backups live in the /data volume, owned by the image's non-root user.
COPY --from=api --chown=65532:65532 /out/data /data
COPY --from=web /src/frontend/dist /app/dist
# The API reads its version from VERSION beside it (WORKDIR /app).
COPY VERSION /app/VERSION
ENV APP_ENV=production API_ADDR=0.0.0.0:8080 STATIC_DIR=/app/dist UPLOAD_DIR=/data/uploads DOWNLOAD_DIR=/data/downloads BACKUP_DIR=/data/backups LOG_DIR=/data/logs COOKIE_SECURE=true
# The server's allocator (mimalloc) asks Linux for transparent huge pages by default, and then every 2 MB block it
# touches stays fully in RAM: about 120 MB of the server's 160 MB at rest. Without them it holds only what it uses.
ENV MIMALLOC_ALLOW_THP=0
WORKDIR /app
EXPOSE 8080
USER nonroot
ENTRYPOINT ["/app/annexprime"]
