# syntax=docker/dockerfile:1
FROM --platform=$BUILDPLATFORM rust:1.101-slim AS base
WORKDIR /src

# Cargo needs a target in every workspace member, even in those a stage does not build
FROM base AS manifests
COPY Cargo.toml Cargo.lock ./
COPY shared/Cargo.toml shared/
COPY server/Cargo.toml server/
COPY web/Cargo.toml web/
COPY bundle/Cargo.toml bundle/
RUN mkdir shared/src server/src web/src bundle/src && \
    touch shared/src/lib.rs server/src/main.rs web/src/main.rs bundle/src/main.rs

FROM manifests AS tools
COPY bundle bundle
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target,id=grafene-tools \
    cargo build --locked -p grafene-bundle && cp target/debug/grafene-bundle /grafene-bundle

FROM base AS web
RUN apt-get update && apt-get install -y --no-install-recommends binaryen brotli && rustup target add wasm32-unknown-unknown
COPY --from=manifests /src .
COPY --from=tools /grafene-bundle /usr/local/bin/
COPY shared shared
COPY web web
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target,id=grafene-web \
    grafene-bundle --release /www && \
    wasm-opt -Oz --strip-debug --strip-producers -o /www/opt.wasm /www/grafene_web_bg.wasm && \
    mv /www/opt.wasm /www/grafene_web_bg.wasm && \
    set -- /www/* && gzip -9k "$@" && brotli -Zk "$@"

FROM base AS server
ARG TARGETARCH
RUN case "$TARGETARCH" in arm64) arch=aarch64 ;; amd64) arch=x86_64 ;; *) exit 1 ;; esac && \
    echo "$arch-unknown-linux-musl" > /target && rustup target add "$(cat /target)"
COPY --from=manifests /src .
COPY shared shared
COPY dashboards.toml .
COPY server server
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target,id=grafene-server \
    target=$(cat /target) && \
    export "CARGO_TARGET_$(echo "$target" | tr a-z- A-Z_)_LINKER=rust-lld" && \
    cargo build --locked --release -p grafene --target "$target" && \
    cp "target/$target/release/grafene" /grafene

FROM scratch
COPY --from=server /grafene /grafene
COPY --from=web /www /www
ENV GRAFENE_CONFIG=/config/grafene.toml
USER 1000:1000
EXPOSE 3000
HEALTHCHECK --interval=2m --timeout=4s --start-period=5s CMD ["/grafene", "healthcheck"]
ENTRYPOINT ["/grafene"]
