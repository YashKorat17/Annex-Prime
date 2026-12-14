FROM rust:alpine AS builder
RUN apk add --no-cache musl-dev
WORKDIR /src/stats
COPY stats/.cargo ./.cargo
COPY stats/Cargo.toml stats/Cargo.lock ./
RUN mkdir src && echo "fn main() {}" > src/main.rs && cargo build --release && rm -rf src
COPY stats/src ./src
COPY VERSION /src/VERSION
RUN touch src/main.rs && cargo build --release && mkdir -p /data/uploads && chown -R 65532:65532 /data

FROM mwader/static-ffmpeg:7.1 AS ffmpeg

FROM gcr.io/distroless/static-debian13:nonroot
COPY --from=builder /src/stats/target/release/annexprime-stats /app/annexprime-stats
COPY --from=ffmpeg /ffmpeg /usr/local/bin/ffmpeg
COPY --from=builder --chown=65532:65532 /data /data
COPY VERSION /app/VERSION
ENV APP_ENV=production STATS_ADDR=0.0.0.0:8081 UPLOAD_DIR=/data/uploads
WORKDIR /app
EXPOSE 8081
USER nonroot
ENTRYPOINT ["/app/annexprime-stats"]
