# oo

A local-first, decentralized, peer-to-peer, distributed, agentic, reactive AI platform.

## Quick Start

### Prerequisites

- [Rust](https://rustup.rs) (nightly 1.96.0+)
- [dotenvx](https://dotenvx.com) for secure build-time pepper injection
- [LLVM](https://llvm.org) (web target only) — Apple clang cannot compile C to `wasm32-unknown-unknown`; Homebrew LLVM provides a clang that can.

```bash
brew install dotenvx/brew/dotenvx
brew install llvm                   # required for web builds (zstd-sys C → WASM)
cargo install --git https://github.com/DioxusLabs/dioxus dioxus-cli
```

Create the `.env` file from the example:

```bash
cp .env.example .env
```

### Development

Desktop (default):

```bash
dotenvx run -- ~/.cargo/bin/dx serve --platform desktop
```

Web — requires LLVM (see above):

```bash
dotenvx run -- ~/.cargo/bin/dx serve --platform web
```

### Build Verification

```bash
cargo check          # quick compilation check
cargo clippy         # strict lint (nursery + pedantic = deny)
```

Manual CSS generation (when `assets/tailwind.css` is missing):

```bash
npx @tailwindcss/cli@4 -i tailwind.css -o assets/tailwind.css
```

## App Pepper (`OO_APP_PEPPER`)

Auth key derivation uses an app pepper compiled into the binary via `option_env!("OO_APP_PEPPER")`.
The pepper is loaded from `.env` by `dotenvx` — never commit it.

```bash
dotenvx run -- cargo build --release
```

## Architecture

| Layer | Crate | Role |
|-------|-------|------|
| UI | Dioxus (git) | Cross-platform reactive framework with router |
| Styling | Tailwind CSS v4 + DaisyUI + `@iconify/tailwind4` | Design system with `bumblebee` theme |
| Network | Veilid | Decentralized P2P networking and DHT |
| Serialization | recapn (Cap'n Proto) | Binary encoding for TableDB and DHT |
| Conflict resolution | automerge + autosurgeon | CRDT-based cross-device sync |
| Encryption | Veilid crypto (AEAD + Argon2) | End-to-end encrypted storage |

## Project Structure

See [AGENTS.md](AGENTS.md) for detailed architecture docs, DHT record structure,
security model, and coding standards.
