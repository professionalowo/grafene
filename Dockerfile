# syntax=docker/dockerfile:1
FROM --platform=$BUILDPLATFORM rust:1.101-slim AS base
WORKDIR /src

# Must be exactly the wasm-bindgen version from the lockfile
FROM base AS wasm-bindgen-version
COPY Cargo.lock .
RUN grep -A1 'name = "wasm-bindgen"' Cargo.lock | sed -n 's/version = "\(.*\)"/\1/p' > /version

FROM base AS tools
COPY --from=wasm-bindgen-version /version /version
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    cargo install wasm-bindgen-cli --version "$(cat /version)" --locked --root /tools

# Cargo needs a target in every workspace member, even in those a stage does not build
FROM base AS workspace
COPY Cargo.toml Cargo.lock ./
COPY shared shared
COPY server/Cargo.toml server/
COPY web/Cargo.toml web/
COPY minify/Cargo.toml minify/
RUN mkdir server/src web/src minify/src && touch server/src/main.rs web/src/main.rs minify/src/main.rs

FROM base AS web
RUN apt-get update && apt-get install -y --no-install-recommends binaryen brotli && rustup target add wasm32-unknown-unknown
COPY --from=tools /tools/bin/wasm-bindgen /usr/local/bin/
COPY --from=workspace /src .
COPY minify minify
COPY web web
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target,id=grafene-web \
    cargo build --locked -p grafene-web --profile wasm --target wasm32-unknown-unknown && \
    cp -r web/static /www && \
    wasm-bindgen --target web --no-typescript --out-name grafene_web --out-dir /www \
        target/wasm32-unknown-unknown/wasm/grafene-web.wasm && \
    cat web/start.js >> /www/grafene_web.js
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target,id=grafene-web \
    cargo run --locked -q -p grafene-minify -- /www && \
    wasm-opt -Oz --strip-debug --strip-producers -o /www/opt.wasm /www/grafene_web_bg.wasm && \
    mv /www/opt.wasm /www/grafene_web_bg.wasm && \
    set -- /www/* && gzip -9k "$@" && brotli -Zk "$@"

FROM base AS server
ARG TARGETARCH
RUN case "$TARGETARCH" in arm64) arch=aarch64 ;; amd64) arch=x86_64 ;; *) exit 1 ;; esac && \
    echo "$arch-unknown-linux-musl" > /target && rustup target add "$(cat /target)"
COPY --from=workspace /src .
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
HEALTHCHECK --interval=30s --timeout=4s --start-period=5s CMD ["/grafene", "healthcheck"]
ENTRYPOINT ["/grafene"]
