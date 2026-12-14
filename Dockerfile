# AnnexOne pure-Rust production image: built frontend (pre-compressed .gz) + stripped fat-LTO Rust server.
FROM node:26-alpine AS web
WORKDIR /src/frontend
COPY frontend/package.json frontend/package-lock.json ./
RUN npm ci
COPY frontend/ ./
COPY VERSION /src/VERSION
ARG DOMAIN=
RUN npm run build && find dist -type f \( -name '*.js' -o -name '*.css' -o -name '*.html' -o -name '*.svg' -o -name '*.json' -o -name '*.webmanifest' \) -size +512c -exec gzip -9 -k {} \;

FROM rust:alpine AS api
RUN apk add --no-cache musl-dev
WORKDIR /src/stats
COPY stats/.cargo ./.cargo
COPY stats/Cargo.toml stats/Cargo.lock ./
RUN mkdir src && echo "fn main() {}" > src/main.rs && cargo build --release && rm -rf src
COPY stats/src ./src
COPY VERSION /src/VERSION
RUN touch src/main.rs && cargo build --release && mkdir -p /out/data/uploads /out/data/downloads /out/data/backups /out/data/logs

FROM mwader/static-ffmpeg:7.1 AS ffmpeg

FROM gcr.io/distroless/static-debian13:nonroot
COPY --from=ffmpeg /ffmpeg /usr/local/bin/ffmpeg
COPY --from=api /src/stats/target/release/annexprime-stats /app/annexone
COPY --from=api --chown=65532:65532 /out/data /data
COPY --from=web /src/frontend/dist /app/dist
COPY VERSION /app/VERSION
ENV APP_ENV=production STATS_ADDR=0.0.0.0:8080 STATIC_DIR=/app/dist UPLOAD_DIR=/data/uploads DOWNLOAD_DIR=/data/downloads BACKUP_DIR=/data/backups LOG_DIR=/data/logs COOKIE_SECURE=true
WORKDIR /app
EXPOSE 8080
USER nonroot
ENTRYPOINT ["/app/annexone"]
