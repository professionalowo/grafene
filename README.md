# grafene

Kleines Dashboard für Prometheus, komplett in Rust: axum im Server, Leptos (WebAssembly) im Browser.

- `dashboards.toml`: alle Dashboards. Das Format steht oben in der Datei, Änderungen gelten ohne Neustart.
- `grafene.toml`: Passwort und Adressen, Vorlage ist `grafene.example.toml`.
- `shared/`, `server/`, `web/`: gemeinsame Typen, Server, Oberfläche.

## Docker

    docker build -t grafene .

Für einen ARM64-Server auf dem PC bauen und übertragen (dauert etwa eine Minute):

    docker build --platform linux/arm64 -t grafene .
    docker save grafene | gzip | ssh server "docker load && cd ~/www/grafene && docker compose up -d"

Beispiele für Compose und nginx liegen in `deploy/`.

## Lokal entwickeln

Einmalig `rustup target add wasm32-unknown-unknown` und `cargo install wasm-bindgen-cli --version 0.2.131`
(muss zur Version in `Cargo.lock` passen). In `grafene.toml` `web_dir = "dist"` setzen.

    cargo build -p grafene-web --profile wasm --target wasm32-unknown-unknown
    mkdir -p dist && cp web/static/* dist/
    wasm-bindgen --target web --no-typescript --out-name grafene_web --out-dir dist target/wasm32-unknown-unknown/wasm/grafene-web.wasm
    cat web/start.js >> dist/grafene_web.js
    cargo run
