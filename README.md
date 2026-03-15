# Development

Your new bare-bones project includes minimal organization with a single `main.rs` file and a few assets.

```
project/
├─ assets/ # Any assets that are used by the app should be placed here
├─ src/
│  ├─ main.rs # main.rs is the entry point to your application and currently contains all components for the app
├─ Cargo.toml # The Cargo.toml file defines the dependencies and feature flags for your project
```

### Prerequisites

Install `dotenvx` (required to provide `OO_APP_PEPPER` during build/serve):

```bash
brew install dotenvx/brew/dotenvx
```

Install Dioxus CLI (`dx`) from source:

```bash
cargo install --git https://github.com/DioxusLabs/dioxus dioxus-cli
```

If you also have Deno installed, use the Cargo-installed binary explicitly to avoid `dx` name conflicts:

```bash
~/.cargo/bin/dx --version
```

Verify both tools are available:

```bash
~/.cargo/bin/dx --version
dotenvx --version
```

### Serving Your App

Run the following command in the root of your project to start developing with the default platform:

```bash
dotenvx run -- ~/.cargo/bin/dx serve
```

To run for a different platform, use the `--platform platform` flag. E.g.
```bash
dotenvx run -- ~/.cargo/bin/dx serve --platform desktop
```

### App Pepper (`OO_APP_PEPPER`)

Authentication key derivation uses an app pepper.

- `OO_APP_PEPPER` is required at build time.
- The pepper is compiled into the binary/web bundle via `option_env!("OO_APP_PEPPER")`.
- If it is missing or empty, auth operations fail.

Set it when compiling (all targets, including wasm):

```bash
dotenvx run -- cargo build --release
```

Create a local env file from the example before running commands:

```bash
cp .env.example .env
```

# Development Environment

* `dx serve` is always running in the background. **Never** run `dx serve`, `dx build`, or any Dioxus CLI serve/build commands directly.
* Use `cargo check` / `cargo clippy` for build verification.
* Use `swift build` in `native/apple/` to verify Swift changes.
* Run `cargo build --features desktop` for desktop development
* Run `cargo build --features web` for web development
* Run `cargo build --features mobile` for mobile development
