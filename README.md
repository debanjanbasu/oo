# oo

A local-first, decentralized, peer-to-peer, distributed, agentic, reactive, AI platform.

Built with [GPUI](https://github.com/zed-industries/gpui) (Zed's UI framework), tracked directly from `main` — not a crate release. Rust edition 2024.

## Current state

Minimal GPUI window: opens one window rendering the text "oo" in the bundled IBM 3270 font. This is the skeleton everything else builds on.

## Prerequisites & tooling

- **Rust nightly** (floating, per `rust-toolchain.toml` — no version pin). A future nightly may break unstable `-Z` flags; the policy is fix-forward, not pinning. `rust-toolchain.toml` auto-installs nightly + clippy, rustfmt, rust-src; `rust-src` is required for `-Zbuild-std` (std rebuilt per profile so `panic = "immediate-abort"` strips panic formatting from std too).

  ```sh
  rustup show
  ```

- **[Trunk](https://trunkrs.dev)** + **[mkcert](https://github.com/FiloSottile/mkcert)** — web target only; HTTPS-only serving, see [docs/platforms.md](docs/platforms.md#web-wasm).

- Per-platform system deps (Linux fontconfig/X11/Xcb/Wayland libs, Windows MSVC + SDK, Xcode/xtool for iOS) — [docs/platforms.md](docs/platforms.md).

## Build & run

```sh
cargo run                    # native (host target), one command
cargo clippy --no-deps       # clippy is the quality gate — the whole lint stack is deny
```

Per-device instructions (macOS, Linux, Windows, iOS, Web) and the supported target list: [docs/platforms.md](docs/platforms.md). Lint policy details: [docs/lints.md](docs/lints.md).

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
docs/                 # platforms.md (per-target setup), lints.md (lint policy)
```

## Dependencies

GPUI tracks `main` as a floating git rev; `Cargo.lock` pins the resolved rev. Refresh with `cargo update`.

A weekly GitHub Actions workflow (`update-deps`) runs `cargo update`, re-syncs the duplicate-crate allowlist via `scripts/sync-duplicates.ts`, gates on `cargo clippy --no-deps`, and opens + squash-merges a PR automatically.

The IBM 3270 font (`assets/fonts/3270/`, OFL licence) is bundled via `include_bytes!` and registered at startup — text renders identically on every platform without system-font lookups.

## License

MIT — see [LICENSE-MIT](LICENSE-MIT).