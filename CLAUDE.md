# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

grafene is a small Prometheus dashboard, all in Rust: axum on the server, Leptos (client-side WebAssembly) in the browser.

## Rules

- Code files are English only: names, comments, doc comments, test names and log output.
  This covers Rust, WGSL, JavaScript, HTML, CSS, TOML, the Dockerfile and scripts.
- Exception: text shown to the user in the web interface stays German. This includes the messages of
  `EditError`, `PrometheusError`, `NotFinite` and `web/src/error.rs` and the config errors from `boards`, which the
  browser displays.
- Write a comment only when the code cannot be understood correctly without it. Never explain what the code
  already shows; prefer a better name or type.
- Never use a comment to justify a quick fix or workaround, because it invites copying. Solve the problem
  properly, or raise it with the user instead of leaving it in the code.
- Errors are always strongly typed: an enum or struct of their own, never `String`, `&str` or `Box<dyn Error>`.
  If the web interface can show an error, derive it with `thiserror`.
- `README.md` and commit messages are German.

## Commands

`server` is the only default member, so plain `cargo test` or `cargo clippy` skips `shared`, `web` and `bundle`.

    cargo fmt
    cargo clippy -p grafene -p grafene-shared -p grafene-bundle --all-targets -- -D warnings
    cargo clippy -p grafene-web --target wasm32-unknown-unknown -- -D warnings
    cargo clippy -p grafene-web --tests -- -D warnings
    cargo test -p grafene -p grafene-shared -p grafene-bundle
    cargo test -p grafene-web                # runs natively, no browser needed
    cargo test -p grafene-web geometry       # only tests whose path contains "geometry"

Set `CARGO_TARGET_DIR=target/web` for the `web` commands to run them in parallel with the others.

Run locally: `README.md` has the steps. `grafene.toml` (copied from `grafene.example.toml`, gitignored because it holds
the password) needs `web_dir = "dist"`. `GRAFENE_CONFIG` points the server at another config file.

Image: `docker build -t grafene .`, with `--platform linux/arm64` to cross-build for an ARM server.

## Architecture

`shared` holds the types both sides serialize (`Board`, `Panel`, `Series`, `Color`, `Rename`, ...) plus number
and axis formatting. Changing a type there changes the JSON API for both sides at once.

**Request flow.** The browser requests `/api/board/{uid}?range=`, or `/api/board` for the first one. The server looks up the definition in
`boards::Store`, `prom` runs all PromQL queries of that board concurrently (a semaphore limits the total) and
returns one `Board` with all values. The browser never sends PromQL. Every series of a board shares one `Grid`
(start, step, length), so `Series.points` is a plain array with `None` for gaps. Its values are `Finite`, which keeps `Option` at 4 bytes
and rounds to 5 significant digits when serialized. `prom/answer.rs` reads an answer in one
pass, and `prom/points.rs` places the samples on that grid while deserializing.

**Loading.** `/api/boards` also carries the layout of every board without data (`Data::Pending`). The browser shows it with
skeletons until the values arrive. A refresh keeps the old values instead.

**Dashboards are data.** `dashboards.toml` defines them, and its header documents the format. `boards/raw.rs` holds the
file as written and checks it, all other code only sees the finished `Boards`. The file is also
compiled in as the fallback when the config names no other, which is read-only. `Store::get` checks the file's
modification time and length on each request and reloads it when they change. If the new file is broken, the last
valid state stays active and the error is sent along as `config_error`.

**Editing from the UI** (renaming, colors) rewrites that same file through `toml_edit`, so comments and
formatting survive. Edits carry the old title and are rejected with 409 if the file has changed since. The status
codes for `EditError` are set in `api.rs`. `Store` has two locks: `editing` serializes writes, `state` guards the
loaded boards. Keep them separate, otherwise requests wait for the disk.

**One thread.** The server uses tokio's `current_thread` runtime to save memory. Anything that blocks holds up
every request, so writes go through `spawn_blocking`.

**Auth.** `auth::require` wraps everything in `api::routes()`; only the paths in `auth::PUBLIC` are open. Add new
API routes inside `routes()`, because routes added in `router()` are not protected. Static files are public.
Sessions live in memory only.

**Bundling.** `bundle` is a build tool: it compiles `web`, runs `wasm-bindgen` and collects the files, for development
and for the Dockerfile alike. It uses `wasm-bindgen` as a library, so `Cargo.lock` keeps both halves at the same version.
With `--release` it also minifies the JavaScript and CSS. The Dockerfile then runs `wasm-opt` and compresses the files.

**Drawing.** `web/src/plot` draws curves with WebGPU and falls back to SVG if it is unavailable or the device is
lost. `plot/mod.rs` alone decides which; `plot/webgpu` and `svg.rs` only share `geometry.rs` and `motion.rs`. Both must
produce the same picture. Axes, legend and tooltip are HTML in `web/src/chart`. With WebGPU each
curve is one triangle over the whole canvas, and the shader finds the points near each pixel itself. The structs in
`webgpu/scene.rs` and `webgpu/plot.wgsl` must match. A test checks that and validates the shader with naga.

**Motion.** A refresh keeps the elements, the canvas and the GPU buffers of a panel and only replaces the values, so
panels must read their data through signals. When time moves on, `plot/motion.rs` lets the new points of a curve rise or
fall from the last known value. Each point carries both heights and the renderers mix them by `progress`. Bars and gauges
use the CSS variable `--glide`, which has the same duration and curve.

**Font.** `web/static/geist-mono.woff2` is Geist Mono reduced to Latin characters, its ligatures (`->`, `>=`, ...) and
the weights 400 to 700. Symbols are SVG outlines in `web/src/icons.rs`, because the font does not contain them.
The original gives every ligature the width of one character, so the reduced copy widens them to cover all of theirs.

**Colors** are slots, not values: `Color` maps to `--c0` to `--c8` in `web/static/style.css`, which defines them
for light and dark. The variant order in `shared` is that slot number.

**Starting.** `bundle` appends `web/start.js` to the generated `grafene_web.js`, so the module imports itself and calls
`init`. This saves a request.

**CSP.** `api.rs` sends a strict policy. The only inline script is the one in `index.html` that sets the saved theme
before the first paint. The policy allows it by its SHA-256 hash, so changing the script means changing the hash. A
test in `api.rs` compares both and prints the expected value.
