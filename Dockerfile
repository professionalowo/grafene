# syntax=docker/dockerfile:1
# Gebaut wird immer auf der eigenen Architektur, nur das Ergebnis ist fuer --platform
FROM --platform=$BUILDPLATFORM rust:1.100-alpine AS base
RUN apk add --no-cache musl-dev
WORKDIR /src

# Muss exakt zur wasm-bindgen-Version im Lockfile passen, wird deshalb dort ausgelesen
FROM base AS tools
COPY Cargo.lock .
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    version=$(grep -A1 'name = "wasm-bindgen"' Cargo.lock | sed -n 's/version = "\(.*\)"/\1/p') && \
    cargo install wasm-bindgen-cli --version "$version" --locked --root /tools

FROM base AS web
RUN apk add --no-cache binaryen && rustup target add wasm32-unknown-unknown
COPY --from=tools /tools/bin/wasm-bindgen /usr/local/bin/
COPY . .
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target,id=grafene-web \
    cargo build --locked -p grafene-web --profile wasm --target wasm32-unknown-unknown && \
    cp -r web/static /www && \
    wasm-bindgen --target web --no-typescript --out-name grafene_web --out-dir /www \
        target/wasm32-unknown-unknown/wasm/grafene-web.wasm
RUN wasm-opt -Oz --strip-debug --strip-producers -o /www/opt.wasm /www/grafene_web_bg.wasm && \
    mv /www/opt.wasm /www/grafene_web_bg.wasm && \
    gzip -9k /www/*

FROM base AS server
ARG TARGETARCH
RUN case "$TARGETARCH" in arm64) arch=aarch64 ;; amd64) arch=x86_64 ;; *) exit 1 ;; esac && \
    echo "$arch-unknown-linux-musl" > /target && rustup target add "$(cat /target)"
COPY . .
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target,id=grafene-server \
    target=$(cat /target) && \
    # Fuer die fremde Architektur reicht der Linker von Rust, ohne eigenen Cross-Compiler
    if [ "$(rustc -vV | sed -n 's/host: //p')" != "$target" ]; then \
        export "CARGO_TARGET_$(echo "$target" | tr a-z- A-Z_)_LINKER=rust-lld"; \
    fi && \
    cargo build --locked --release -p grafene --target "$target" && \
    cp "target/$target/release/grafene" /grafene

# Nur das statisch gelinkte Programm und die Webseite, keine Shell
FROM scratch
COPY --from=server /grafene /grafene
COPY --from=web /www /www
ENV GRAFENE_CONFIG=/config/grafene.toml
USER 1000:1000
EXPOSE 3000
HEALTHCHECK --interval=30s --timeout=4s --start-period=5s CMD ["/grafene", "healthcheck"]
ENTRYPOINT ["/grafene"]
