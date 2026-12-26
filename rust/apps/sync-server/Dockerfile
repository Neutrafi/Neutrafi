# Build from the folder rust/:
#   docker build -f apps/sync-server/Dockerfile -t neutrafi-sync .
FROM rust:1-slim-trixie AS build
WORKDIR /src
COPY . .
RUN cargo build --release --locked -p neutrafi-sync

FROM debian:trixie-slim
# The system's certificates, for the OpenID provider.
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --system --uid 10001 --home-dir /data neutrafi \
    && install -d -o neutrafi -m 700 /data
COPY --from=build /src/target/release/neutrafi-sync /usr/local/bin/
USER neutrafi
ENV DATA_DIR=/data LISTEN=0.0.0.0:8080
VOLUME /data
EXPOSE 8080
HEALTHCHECK --interval=30s --timeout=6s --start-period=10s CMD ["neutrafi-sync", "health"]
ENTRYPOINT ["neutrafi-sync"]
CMD ["serve"]
