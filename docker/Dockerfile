# Multi-arch image: linux/amd64, linux/arm64, linux/arm/v7
# Build from repo root:  docker buildx build -f docker/Dockerfile --platform linux/amd64,linux/arm64 .
FROM node:22-alpine AS web
WORKDIR /web
RUN corepack enable
COPY web/package.json web/pnpm-lock.yaml web/pnpm-workspace.yaml ./
RUN pnpm install --frozen-lockfile
COPY web/ ./
RUN pnpm exec vite build

FROM rust:1-alpine AS build
RUN apk add --no-cache musl-dev
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY migrations migrations
COPY src src
COPY --from=web /web/dist web/dist
RUN cargo build --release && strip target/release/reshub

FROM alpine:3.21
# aria2: download engine; ffmpeg: thumbnails + transcoding; samba: optional SMB share
RUN apk add --no-cache aria2 ffmpeg samba-server ca-certificates tzdata tini \
 && mkdir -p /config /library /downloads
COPY --from=build /src/target/release/reshub /usr/local/bin/reshub
ENV RESHUB_CONFIG=/config/reshub.toml \
    RESHUB_DATA_DIR=/config/data \
    RESHUB_LIBRARY_ROOT=/library \
    RESHUB_INCOMING=/downloads \
    TZ=Asia/Shanghai
VOLUME ["/config", "/library", "/downloads"]
# web, ftp, ftp passive, bittorrent
EXPOSE 8080 2121 50000-50100 51413 51413/udp
ENTRYPOINT ["/sbin/tini", "--"]
CMD ["reshub"]
