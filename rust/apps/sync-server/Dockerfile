# Build from the folder rust/:
#   docker build -f apps/sync-server/Dockerfile -t neutrafi-sync .
FROM rust:1-slim-trixie AS build
WORKDIR /src
COPY . .
RUN cargo build --release --locked -p neutrafi-sync

FROM debian:trixie-slim
# The release workflow adds the version and revision labels.
LABEL org.opencontainers.image.title="Neutrafi Sync" \
      org.opencontainers.image.description="Neutrafi Sync server: accounts, computers and documents that it cannot read" \
      org.opencontainers.image.source="https://github.com/Neutrafi/Neutrafi" \
      org.opencontainers.image.licenses="AGPL-3.0-only"
# The system's certificates, for the OpenID provider.
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --system --uid 10001 --home-dir /data neutrafi \
    && install -d -o neutrafi -m 700 /data
COPY --from=build /src/target/release/neutrafi-sync /usr/local/bin/
COPY apps/sync-server/licences/ /usr/share/doc/neutrafi-sync/
USER neutrafi
ENV DATA_DIR=/data LISTEN=0.0.0.0:8080
VOLUME /data
EXPOSE 8080
HEALTHCHECK --interval=30s --timeout=6s --start-period=10s CMD ["neutrafi-sync", "health"]
ENTRYPOINT ["neutrafi-sync"]
CMD ["serve"]
