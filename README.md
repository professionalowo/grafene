# grafene

Kleines Dashboard für Prometheus, komplett in Rust: axum im Server, Leptos (WebAssembly) im Browser.

- `dashboards.toml`: alle Dashboards. Das Format steht oben in der Datei, Änderungen gelten ohne Neustart.
- `grafene.toml`: Passwort und Adressen, Vorlage ist `grafene.example.toml`.
- `shared/`, `server/`, `web/`: gemeinsame Typen, Server, Oberfläche.
- `bundle/`: baut die Oberfläche samt `wasm-bindgen`.

## Docker

    docker build -t grafene .

Für einen ARM64-Server auf dem PC bauen und übertragen (dauert etwa eine Minute):

    docker build --platform linux/arm64 -t grafene .
    docker save grafene | gzip | ssh server "docker load && cd ~/www/grafene && docker compose up -d"

Beispiele für Compose und nginx liegen in `deploy/`.

## Lokal entwickeln

Einmalig `rustup target add wasm32-unknown-unknown`. In `grafene.toml` `web_dir = "dist"` setzen.

    cargo run -p grafene-bundle -- dist
    cargo run
