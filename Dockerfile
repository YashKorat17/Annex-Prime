# AnnexOne for a real server: one small image with the API and the built app it serves.
# compose.production.yaml builds and runs it with MongoDB, Redis, Qdrant and Caddy (HTTPS).
FROM node:26-alpine AS web
WORKDIR /src/frontend
COPY frontend/package.json frontend/package-lock.json ./
RUN npm ci
COPY frontend/ ./
# The app's version, at the project's root, as vite.config.ts reads it.
COPY VERSION /src/VERSION
# A shop with its own web address opens at <slug>.DOMAIN; .env is not copied in, so compose passes DOMAIN here.
ARG DOMAIN=
# AnnexMart's own address (annexmart.<the domain's parent> unless set): its pages know they are on it.
ARG DOMAIN_MART=
RUN npm run build

FROM golang:1.27-alpine AS api
WORKDIR /src/backend
COPY backend/go.mod backend/go.sum ./
RUN go mod download
COPY backend/ ./
RUN CGO_ENABLED=0 go build -trimpath -ldflags "-s -w" -o /out/annexprime ./cmd/server && mkdir -p /out/data/uploads /out/data/backups /out/data/logs

FROM gcr.io/distroless/static-debian13:nonroot
COPY --from=api /out/annexprime /app/annexprime
# Uploaded files and backups live in the /data volume, owned by the image's non-root user.
COPY --from=api --chown=65532:65532 /out/data /data
COPY --from=web /src/frontend/dist /app/dist
# The API reads its version from VERSION beside it (WORKDIR /app).
COPY VERSION /app/VERSION
ENV APP_ENV=production API_ADDR=0.0.0.0:8080 STATIC_DIR=/app/dist UPLOAD_DIR=/data/uploads DOWNLOAD_DIR=/data/downloads BACKUP_DIR=/data/backups LOG_DIR=/data/logs COOKIE_SECURE=true
WORKDIR /app
EXPOSE 8080
USER nonroot
ENTRYPOINT ["/app/annexprime"]
