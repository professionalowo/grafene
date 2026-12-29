# syntax=docker/dockerfile:1
FROM rust:1.100-alpine AS base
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
COPY . .
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target,id=grafene-server \
    cargo build --locked --release -p grafene && cp target/release/grafene /grafene

# Nur das statisch gelinkte Programm und die Webseite, keine Shell
FROM scratch
COPY --from=server /grafene /grafene
COPY --from=web /www /www
ENV GRAFENE_CONFIG=/config/grafene.toml
USER 1000:1000
EXPOSE 3000
HEALTHCHECK --interval=30s --timeout=4s --start-period=5s CMD ["/grafene", "healthcheck"]
ENTRYPOINT ["/grafene"]
