# oo

A local-first, decentralized, peer-to-peer, distributed, agentic, reactive, AI platform.

Built with [GPUI](https://github.com/zed-industries/gpui) (Zed's UI framework), tracked directly from `main` — not a crate release. Rust edition 2024.

## Current state

Minimal GPUI window: opens one window rendering the text "oo" in the bundled IBM 3270 font. This is the skeleton everything else builds on.

## Toolchain

Requires **nightly** Rust (floating, per `rust-toolchain.toml` — no version pin). A future nightly may break unstable `-Z` flags; the policy is fix-forward, not pinning.

```sh
# rust-toolchain.toml auto-installs nightly + clippy, rustfmt, rust-src
rustup show
```

`rust-src` is required for `-Zbuild-std` (std rebuilt per profile so `panic = "immediate-abort"` strips panic formatting from std too).

## Build & run

```sh
# Native (host target)
cargo run

# Clippy is the quality gate — the whole lint stack is deny
cargo clippy --no-deps
```

### Targets

GPUI-supported desktop, mobile, and web targets (Android is not supported upstream):

| Target | Notes |
|---|---|
| `aarch64-apple-darwin` | Apple Silicon macOS |
| `x86_64-apple-darwin` | Intel macOS |
| `aarch64-apple-ios`, `aarch64-apple-ios-sim` | iOS, Apple Silicon simulator |
| `x86_64-pc-windows-msvc`, `aarch64-pc-windows-msvc` | Windows |
| `x86_64-unknown-linux-gnu`, `aarch64-unknown-linux-gnu` | Linux (needs fontconfig, X11/Xcb, Wayland dev libs) |
| `wasm32-unknown-unknown` | Web via Trunk + wasm-bindgen |

Shipping baselines are fixed in `.cargo/config.toml`: x86-64-v3 (AVX2) for x64; generic ARMv8.1 with `+lse,+crc,+rdm` for ARM64. Never a vendor microarch or `-C target-cpu=native` (SIGILL risk).

## Running on each device

`cargo run` builds the host target and opens the window. For other devices, build for that target (already listed in `rust-toolchain.toml`, so `rustup` fetches the std automatically) and run the result where that device lives.

### macOS (Apple Silicon / Intel)

```sh
cargo run                                  # host, one command
cargo build --release --target aarch64-apple-darwin   # or x86_64-apple-darwin
./target/aarch64-apple-darwin/release/oo   # plain binary; gpui does not bundle a .app
```

### Linux

System deps first (the weekly CI installs exactly these):

```sh
sudo apt-get install -y --no-install-recommends \
  build-essential pkg-config \
  libfontconfig-dev libwayland-dev libx11-xcb-dev \
  libxcb-randr0-dev libxcb-xfixes0-dev \
  libxkbcommon-dev libxkbcommon-x11-dev
cargo run
```

### Windows (x64 / ARM64)

MSVC toolchain + Windows SDK required. On the host:

```sh
cargo run
```

Cross-compiling from macOS/Linux to Windows is not set up; build on a Windows machine.

### iOS (simulator + device via xtool)

The iOS backend is pure Rust (objc2) — no Swift involved. `scripts/ios.sh` bundles the app (executable + `Info.plist` + `codesign`) and deploys it:

```sh
./scripts/ios.sh            # simulator: build, bundle, boot, install, launch
./scripts/ios.sh device     # connected iPhone: build, bundle, sign, xtool install+launch
```

Simulator runs need nothing but Xcode (ad-hoc signed). Device installs go through `xtool` (Homebrew), which handles Apple auth, provisioning profiles, and deployment — it re-signs the bundle with its own provisioned identifier (`XTL-<team>.<bundle_id>`) at install time, so no manual profile handling is needed:

```sh
xtool setup                 # one-time: Apple auth + Darwin SDK
xtool devices               # list connected iPhones
```

The repo's `rust-toolchain.toml` already lists `aarch64-apple-ios` and `aarch64-apple-ios-sim` as targets, so `rustup` fetches std automatically. Note: gpui's iOS support is experimental — the app launches and runs, but rendering on the simulator was observed to be a black screen (Metal shaders compile; the window never presents). Device rendering untested.

### Web (wasm)

Uses [Trunk](https://trunkrs.dev) to build and serve the wasm app with the
cross-origin isolation headers that multithreaded wasm (SharedArrayBuffer)
requires:

```sh
cargo install --locked trunk
trunk serve --release        # builds + serves at http://127.0.0.1:8080/
```

`trunk serve` sets `Cross-Origin-Opener-Policy: same-origin` and
`Cross-Origin-Embedder-Policy: require-corp` so `window.crossOriginIsolated`
is `true` and gpui's worker threads can share memory. For production, serve
`dist/` over HTTPS with those same headers yourself.

**Local HTTPS** (for testing SharedArrayBuffer without a reverse proxy):

```sh
mkcert -install                      # one-time: install local CA
mkcert localhost 127.0.0.1           # generate certs
trunk serve --release \
  --tls-key-path localhost+1-key.pem \
  --tls-cert-path localhost+1.pem    # serves at https://127.0.0.1:8080/
```

The `*.pem` files are gitignored — never commit them.

Build details: wasm uses multithreaded atomics (`+atomics,+bulk-memory,+mutable-globals`, `--shared-memory`, `--import-memory`) with 1 GiB max memory, matching GPUI's `hello_web` example. The `wasm-release` profile exists because wasm needs `panic = "abort"` (not `immediate-abort`) so GPUI's console panic hook runs.

**wasm-opt**: `index.html` sets `data-wasm-opt="z"` (max size optimisation) plus
`data-wasm-opt-params="--enable-threads --enable-bulk-memory --enable-mutable-globals --enable-nontrapping-float-to-int"` —
wasm-opt rejects the shared-memory binary without these flags. This shrinks
`oo_bg.wasm` from 9.23 MB to 8.66 MB (~6%).

## Layout

```
src/
  main.rs    # binary entry point (native + wasm)
  lib.rs     # GPUI app: run() + app_setup()
assets/
  fonts/3270/  # bundled IBM 3270 font (OFL) + license
Trunk.toml   # wasm build/serve config (COOP/COEP headers)
index.html   # wasm entry page
scripts/
  sync-duplicates.ts  # regenerates clippy.toml duplicate-crate allowlist from Cargo.lock
.cargo/config.toml    # -Zbuild-std, per-target rustflags
clippy.toml           # lint config + auto-generated duplicate-crate allowlist
rust-toolchain.toml   # floating nightly, components, targets
```

## Lints

The full stack is `deny` (rustc lints, clippy `all`/`pedantic`/`nursery`/`cargo`, plus `unwrap_used`, `expect_used`, `panic`, `print_*`, `todo`, `unimplemented`, etc. — see `Cargo.toml [lints]`). Tests are exempted via `clippy.toml` `allow-*-in-tests`. No `unsafe`, ever (`unsafe_code = "forbid"`).

Duplicate crates are allowed only through the auto-generated `allowed-duplicate-crates` list in `clippy.toml`; do not hand-edit it.

## Dependencies

GPUI tracks `main` as a floating git rev; `Cargo.lock` pins the resolved rev. Refresh with `cargo update`.

A weekly GitHub Actions workflow (`update-deps`) runs `cargo update`, re-syncs the duplicate-crate allowlist via `scripts/sync-duplicates.ts`, gates on `cargo clippy --no-deps`, and opens + squash-merges a PR automatically.

The IBM 3270 font (`assets/fonts/3270/`, OFL licence) is bundled via `include_bytes!` and registered at startup — text renders identically on every platform without system-font lookups.

## License

MIT — see [LICENSE-MIT](LICENSE-MIT).
