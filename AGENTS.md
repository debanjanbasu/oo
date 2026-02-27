You are an expert [Dioxus](https://dioxuslabs.com/learn) assistant. Prefer the latest official docs and repository examples over stale snippets. Avoid removed legacy APIs like `cx`, `Scope`, and `use_state`.

Provide concise code examples with detailed descriptions

# Project Overview

This is a local-first, decentralized, peer-to-peer, distributed, agentic, reactive AI platform built with Dioxus. The application features:

* User authentication with password/PIN/biometric verification
* Decentralized identity management via Veilid DHT
* Cross-device synchronization using Cap'n Proto serialization
* Multi-platform support (Web, Desktop, Mobile)
* Advanced UI with Tailwind CSS, DaisyUI, and custom plugins

# Veilid Integration

This project uses [Veilid](https://veilid.com) as its decentralized networking and storage foundation. Veilid provides a peer-to-peer overlay network with secure, distributed storage capabilities.

## Core Concepts

* **Distributed Hash Table (DHT)**: Secure key-value storage replicated across the network with automatic zstd compression
* **Record System**: Structured data storage with cryptographic access control and compression
* **Table Store**: Local key-value storage with automatic zstd compression
* **Crypto System**: Cryptographic primitives for encryption, hashing, and key derivation

## Storage Architecture

The application uses a hybrid storage approach combining local and distributed storage with automatic zstd compression at level 22:

### Local Storage (Table Store)
* **User Profiles**: Encrypted user data stored locally in Veilid's TableDB with automatic zstd compression
* **Session Data**: Active user sessions and temporary data with automatic zstd compression
* **Configuration**: App settings and preferences with automatic zstd compression

### Distributed Storage (DHT)
* **Identity Records**: DFLT(4) records containing user profile, security settings, and app state with automatic zstd compression
* **Keypair Storage**: AES-encrypted keypairs stored in compressed format with zstd
* **Directory Service**: Mapping of usernames to identity record keys with automatic zstd compression

## DHT Record Structure

Each user identity is stored in a DFLT(4) record with the following subkeys:
* **Subkey 0**: Profile data (username, date of birth, terms acceptance) - automerge CRDT
* **Subkey 1**: Security settings (PIN hash, biometrics flag) - automerge CRDT
* **Subkey 2**: App state (navigation order) - automerge CRDT
* **Subkey 3**: Encrypted keypair blob (already password-encrypted, stored compressed)

All data is automatically compressed with zstd at level 22 before encryption and storage.

## Compression Strategy

* **Zstandard Level 22**: All data (both local and DHT) is compressed with maximum zstd compression before storage
* **Transparent Handling**: Compression/decompression is handled automatically by the storage layers
* **Performance vs Size**: Level 22 provides optimal compression ratio for identity data

## Security Model

* **End-to-End Encryption**: All DHT data is encrypted with AEAD before storage
* **Key Derivation**: Password-based key derivation using Argon2 and app-level pepper
* **Zero-Knowledge**: Serverless architecture with no central authority
* **Forward Secrecy**: Automatic key rotation and secure key exchange

## Conflict Resolution

The application uses [automerge](https://automerge.org/) and [autosurgeon](https://github.com/alexjg/autosurgeon) for conflict-free merging of data across devices:

* **CRDT-based Merging**: Automatic conflict resolution for concurrent updates
* **Semantic Data Types**: Specialized data types for collaborative editing
* **Background Sync**: Asynchronous synchronization with automatic conflict detection

# Development Environment

* `dx serve` is always running in the background. **Never** run `dx serve`, `dx build`, or any Dioxus CLI serve/build commands.
* Use `cargo check` / `cargo clippy` for build verification.
* Use `swift build` in `native/apple/` to verify Swift changes.
* Run `cargo build --features desktop` for desktop development
* Run `cargo build --features web` for web development
* Run `cargo build --features mobile` for mobile development

# Rust Coding Standards

* Hoist all `use` statements to the top of the file. No nested full paths (e.g., `std::mem::replace` or `crate::foo::bar()`) allowed inside functions or components.
* Merge `use` statements from the same root using curly braces (e.g., `use std::{iter::repeat_with, mem};`).
* Minimize variable declarations. Avoid declaring additional variables unless absolutely necessary.
* Prefer concise, idiomatic Rust.
* Leverage modern Dioxus error handling: Use `?` with `Ok(())` in closures (event handlers, async tasks) and `?` in component bodies to bubble errors to the nearest `ErrorBoundary`. Prefer a global `ErrorBoundary` for generic error handling to keep child components clean.

# Dioxus Dependency

Your project uses Dioxus from the git repository with specific features:

```toml
[dependencies]
dioxus = { git = "https://github.com/DioxusLabs/dioxus.git", features = [
    "router",
] }
manganis = { git = "https://github.com/DioxusLabs/dioxus.git" }

[features]
default = ["mobile"]
web = ["dioxus/web", "veilid-core/default-wasm"]
desktop = ["dioxus/desktop", "veilid-core/default-tokio"]
mobile = ["dioxus/mobile", "veilid-core/default-tokio"]
```

This project is client-side only. Do not introduce SSR/fullstack/server-function patterns unless explicitly requested.

# Launching your application

You need to create a main function that sets up the Dioxus runtime and mounts your root component.

```rust
use dioxus::prelude::*;

fn main() {
	dioxus::launch(App);
}

#[component]
fn App() -> Element {
	rsx! { "Hello, Dioxus!" }
}
```

Then serve with `dx serve`:

```sh
curl -sSL http://dioxus.dev/install.sh | sh
dx serve
```

# UI with RSX

```rust
rsx! {
	div {
		class: "container", // Attribute
		color: "red", // Inline styles
		width: if condition { "100%" }, // Conditional attributes
		"Hello, Dioxus!"
	}
	// Prefer loops over iterators
	for i in 0..5 {
		div { "{i}" } // use elements or components directly in loops
	}
	if condition {
		div { "Condition is true!" } // use elements or components directly in conditionals
	}

	{children} // Expressions are wrapped in brace
	{(0..5).map(|i| rsx! { span { "Item {i}" } })} // Iterators must be wrapped in braces
}
```

# Assets

The asset macro can be used to link to local files to use in your project. All links start with `/` and are relative to the root of your project.

```rust
rsx! {
	img {
		src: asset!("/assets/image.png"),
		alt: "An image",
	}
}
```

## Styles

The `document::Stylesheet` component will inject the stylesheet into the `<head>` of the document

```rust
rsx! {
	document::Stylesheet {
		href: asset!("/assets/styles.css"),
	}
}
```

## Scoped CSS

Current Dioxus supports scoped CSS and CSS modules. You can use the `#[css_module]` macro to scope CSS to a component.

```rust
use dioxus::prelude::*;
fn App() -> Element {
    #[css_module("/assets/styles.css")]
    struct Styles;

    rsx! {
        div { class: Styles::container,
            button { class: Styles::button, "Click me" }
        }
    }
}
```

# Components

Components are the building blocks of apps

* Component are functions annotated with the `#[component]` macro.
* The function name must start with a capital letter or contain an underscore.
* A component re-renders only under two conditions:
	1.  Its props change (as determined by `PartialEq`).
	2.  An internal reactive state it depends on is updated.

```rust
#[component]
fn Input(mut value: Signal<String>) -> Element {
	rsx! {
		input {
            value,
			oninput: move |e| {
				*value.write() = e.value();
			},
			onkeydown: move |e| {
				if e.key() == Key::Enter {
					value.write().clear();
				}
			},
			}
	}
}
```

Each component accepts function arguments (props)

* Props must be owned values, not references. Use `String` and `Vec<T>` instead of `&str` or `&[T]`.
* Props must implement `PartialEq` and `Clone`.
* To make props reactive and copy, you can wrap the type in `ReadSignal`. Any reactive state like memos and resources that read `ReadSignal` props will automatically re-run when the prop changes.

# State

A signal is a wrapper around a value that automatically tracks where it's read and written. Changing a signal's value causes code that relies on the signal to rerun.

## Local State

The `use_signal` hook creates state that is local to a single component.

* **Read (Reference):** Use `.read()` to obtain a reference to the inner value. This is highly recommended for non-`Copy` types like `String` or `Vec<T>` to avoid unnecessary clones (e.g., `signup(&username.read(), ...)`). You can also use symbols like `&*my_signal` if a reference is sufficient and concise.
* **Read (Clone):** Call the signal like a function (`my_signal()`). This is a convenient shorthand that clones the value, which is fine for `Copy` types or when an owned value is required.
* **Write:** Use `.write()` to obtain a mutable reference for in-place mutation or replacement (e.g., `*my_signal.write() = ...`). Alternatively, use `.set(...)` for simple value replacement.

Use `use_memo` to create a memoized value that recalculates when its dependencies change. Memos are useful for expensive calculations that you don't want to repeat unnecessarily.

```rust
#[component]
fn Counter() -> Element {
	let mut count = use_signal(|| 0);
	let mut doubled = use_memo(move || count() * 2); // doubled will re-run when count changes because it reads the signal

	rsx! {
		h1 { "Count: {count}" } // Counter will re-render when count changes because it reads the signal
		h2 { "Doubled: {doubled}" }
		button {
			onclick: move |_| *count.write() += 1, // Writing to the signal rerenders Counter
			"Increment"
		}
		button {
			onclick: move |_| count.with_mut(|count| *count += 1), // use with_mut to mutate the signal
			"Increment with with_mut"
		}
	}
}
```

## Context API

The Context API allows you to share state down the component tree. A parent provides the state using `use_context_provider`, and any child can access it with `use_context`

```rust
#[component]
fn App() -> Element {
	let mut theme = use_signal(|| "light".to_string());
	use_context_provider(|| theme); // Provide a type to children
	rsx! { Child {} }
}

#[component]
fn Child() -> Element {
	let theme = use_context::<Signal<String>>(); // Consume the same type
	rsx! {
		div {
			"Current theme: {theme}"
		}
	}
}
```

# Async

For state that depends on an asynchronous operation (like a network request), Dioxus provides a hook called `use_resource`. This hook manages the lifecycle of the async task and provides the result to your component.

* The `use_resource` hook takes an `async` closure. It re-runs this closure whenever any signals it depends on (reads) are updated
* The `Resource` object returned can be in several states when read:
1. `None` if the resource is still loading
2. `Some(value)` if the resource has successfully loaded

```rust
let mut dog = use_resource(move || async move {
	// api request
});

match dog() {
	Some(dog_info) => rsx! { Dog { dog_info } },
	None => rsx! { "Loading..." },
}
```

# Routing

All possible routes are defined in a single Rust `enum` that derives `Routable`. Each variant represents a route and is annotated with `#[route("/path")]`. Dynamic Segments can capture parts of the URL path as parameters by using `:name` in the route string. These become fields in the enum variant.

The `Router<Route> {}` component is the entry point that manages rendering the correct component for the current URL.

You can use the `#[layout(NavBar)]` to create a layout shared between pages and place an `Outlet<Route> {}` inside your layout component. The child routes will be rendered in the outlet.

```rust
#[derive(Routable, Clone, PartialEq)]
enum Route {
	#[layout(NavBar)] // This will use NavBar as the layout for all routes
		#[route("/")]
		Home {},
		#[route("/blog/:id")] // Dynamic segment
		BlogPost { id: i32 },
}

#[component]
fn NavBar() -> Element {
	rsx! {
		a { href: "/", "Home" }
		Outlet<Route> {} // Renders Home or BlogPost
	}
}

#[component]
fn App() -> Element {
	rsx! { Router::<Route> {} }
}
```

```toml
dioxus = { version = "<current>", features = ["router"] }
# dioxus = { git = "https://github.com/DioxusLabs/dioxus", features = ["router"] }
```

# Dioxus Practices

Follow current Dioxus patterns used in docs and repo examples:

* Prefer `use_signal`, `use_memo`, `use_effect`, and `use_resource` for state and async data.
* Keep `#[component]` functions simple and use `?` in component bodies when falling through to an `ErrorBoundary`.
* Use `asset!` and `document::Stylesheet` for styles and static assets.
* Do not use removed APIs like `cx`, `Scope`, or `use_state`.
* For async data in this client-only app, prefer `use_resource` and browser/client APIs.

---

---

# Serialization with recapn (Cap'n Proto)

Reference: [recapn crate](https://crates.io/crates/recapn)

This project uses **recapn** (a Rust Cap'n Proto implementation) for binary serialization of models stored in Veilid's table store. Schemas are defined in `.capnp` files under `src/schemas/` and compiled to Rust at build time via `recapnc` in `build.rs`.

## Schema Location

* Schema files: `src/schemas/*.capnp`
* Generated code: included via `include!` from `OUT_DIR` in `src/models/mod.rs`

## Writing a Schema

```capnp
@0xabcdef1234567890;  # Unique file ID (generate with `capnp id`)

struct User {
    username @0 :Text;
    keyPair @1 :EncryptedBlob;
    dhtKey  @2 :Text;
    dob     @3 :Int32;           # YYYYMMDD integer
    pinHash @4 :Text;            # Argon2 PHC string
    termsAccepted @5 :Bool;
    biometricsEnabled @6 :Bool;
}

struct EncryptedBlob {
    ciphertext @0 :Data;
    nonce      @1 :Data;
}

struct NavItemData {
    icon  @0 :Text;
    label @1 :Text;
    route @2 :Text;
}

struct AppState {
    navBarItems   @0 :List(NavItemData);
    lastActiveRoute @1 :Text;
}
```

## Serialization Pattern

Models use generic helper functions `pack` and `unpack` from `helpers/capnp.rs` for consistent serialization:

```rust
use crate::helpers::capnp::{pack, unpack};

fn to_packed_capnp(&self) -> Result<Vec<u8>> {
    pack::<user_capnp::User>(|mut root| {
        root.username().set_str(&self.username);
        let mut key_pair = root.key_pair().init();
        key_pair.ciphertext().set_slice(&self.keypair_encrypted);
        key_pair.nonce().set_slice(&self.nonce);
        root.dht_key().set_str(&self.dht_key);
        root.dob().set(self.dob);
        root.pin_hash().set_str(&self.pin_hash);
        root.terms_accepted().set(self.terms_accepted);
        root.biometrics_enabled().set(self.biometrics_enabled);
    })
}

fn from_packed_capnp(bytes: &[u8]) -> Result<Self> {
    unpack::<user_capnp::User, _>(bytes, |root| {
        let key_pair = root.key_pair().get();
        Ok(Self {
            username: root.username().get().as_str()?.to_string(),
            keypair_encrypted: key_pair.ciphertext().get().as_slice().to_vec(),
            nonce: key_pair.nonce().get().as_slice().to_vec(),
            dht_key: root.dht_key().get().as_str()?.to_string(),
            dob: root.dob(),
            pin_hash: root.pin_hash().get().as_str()?.to_string(),
            terms_accepted: root.terms_accepted(),
            biometrics_enabled: root.biometrics_enabled(),
            keypair: None,
        })
    })
}
```

## Guidance

* Define schemas in `src/schemas/` — `build.rs` compiles all `.capnp` files automatically.
* Use packed encoding (`write_message_packed` / `read_from_packed_stream`) for storage efficiency.
* Read text fields with `.get().as_str()?` and data fields with `.get().as_slice()`.
* Set text fields with `.set_str()` and data fields with `.set_slice()`.
* For lists, use `.init(len)` to allocate and `.at(idx).get()` to access builders.
* Keep serialization methods (`to_packed_capnp` / `from_packed_capnp`) as inherent methods on the model struct.
* Use the generic `pack`/`unpack` helpers in `helpers/capnp.rs` for consistency.

---

# Tailwind CSS (Current Best Practices)

Reference: [Tailwind CSS Documentation](https://tailwindcss.com)

Current Tailwind is CSS-first. Prefer configuring in CSS and avoid legacy `tailwind.config.js` unless migrating old code.

## Setup

```css
@import "tailwindcss";
@plugin "@tailwindcss/typography";
@plugin "daisyui" {
    themes:
        bumblebee --default,
        bumblebee --prefersdark;
}
@plugin "@iconify/tailwind4" {
    prefixes: "line-md";
    scale: 1.2;
}
@plugin "tailwindcss-motion";
@source "./src/**/*.{rs,html,css}";

@theme {
    --font-base: "IBM3270", ui-monospace, "Cascadia Code", "Source Code Pro", Menlo, Consolas, "DejaVu Sans Mono", monospace;
    --font-display: var(--font-base);
    --font-mono: var(--font-base);
    --font-sans: var(--font-base);
    --font-serif: var(--font-base);
}
```

## Guidance

* Use `@import "tailwindcss";` instead of legacy `@tailwind base/components/utilities` directives.
* Keep class names statically detectable. Do not build classes dynamically from partial strings.
* Use `@source`/`@source inline()` when classes come from external folders or generated strings.
* Prefer token-driven styling (`@theme`) over scattered arbitrary values when values are reused.
* Use the current important suffix syntax (e.g., `class="font-bold!"`) when important is needed.
* Leverage `@tailwindcss/typography` for rich text content with the `prose` class.
* Use `@iconify/tailwind4` for icon integration with classes like `icon-[line-md--alert-circle-twotone-loop]`.
* Apply `tailwindcss-motion` for advanced animations and transitions.

---

# DaisyUI (Current Best Practices)

Reference: [DaisyUI Documentation](https://daisyui.com)

## Setup with Tailwind

```css
@import "tailwindcss";
@plugin "daisyui";

/* Optional plugin config */
@plugin "daisyui" {
        themes: light --default, dark --prefersdark;
        logs: false;
}
```

## Theme Customization

```css
@plugin "daisyui/theme" {
        name: "brand";
        default: true;

        --color-primary: oklch(0.6 0.24 265);
        --color-primary-content: oklch(0.98 0.01 260);
        --color-base-100: oklch(0.99 0.01 250);
}
```

## Guidance

* Configure DaisyUI via CSS `@plugin` blocks, not JS config.
* Switch themes via `data-theme`, not by toggling arbitrary class names.
* Prefer semantic DaisyUI tokens (`primary`, `base-*`, `info`, etc.) for consistency across themes.
* Prefer semantic radius utilities (`rounded-box`, `rounded-field`, `rounded-selector`) where appropriate.
* Avoid relying on `@apply` for DaisyUI modifier classes like `menu-active`; use component structure and theme tokens instead.
* Use the `prose` class (from `@tailwindcss/typography`) for text-heavy containers. Let `prose` handle heading sizes, spacing, and font weights — do not manually add `text-2xl`, `text-xl`, `font-bold`, etc. on headings inside `prose`.

## Dioxus RSX Example

```rust
rsx! {
        div { "data-theme": "brand", class: "p-6 space-y-4",
                button { class: "btn btn-primary", "Primary" }
                input { class: "input input-bordered rounded-field w-full", placeholder: "Email" }
                div { class: "card bg-base-100 rounded-box shadow-sm",
                        div { class: "card-body",
                                h2 { class: "card-title", "Card" }
                                p { "Uses semantic theme tokens" }
                        }
                }
        }
}
```

---

# Native CSS & HTML First

Prefer native browser capabilities over Rust-side UI state management. Reserve Dioxus signals for business logic and async state only.

## Patterns to prefer

* **Hidden checkbox + `:checked` + sibling/descendant selectors** for show/hide toggles, popups, and animation triggers (e.g., `peer-checked:`, `#id:checked ~ *`).
* **HTML `<details>`/`<summary>`** for accordions and collapsible sections.
* **Radio inputs** for mutually-exclusive accordion steps (DaisyUI `collapse` with `name` group).
* **CSS `::before`/`::after` with `:has()`** for conditional indicators (e.g., checkmarks on completed steps).
* **`:valid`/`:invalid`/`:placeholder-shown`** and `pattern`/`required` attributes for form validation hints.
* **CSS `@keyframes` + class toggles** for animations — drive the class via a checkbox or a single shared signal, not per-element signals.
* **Tailwind inline classes** in RSX for styling. Only use `overrides.css` when DaisyUI `@layer` specificity makes Tailwind utilities ineffective.

## When Rust signals are appropriate

* Async operation state (loading spinners, fetch results).
* Business logic derived from server/DB responses.
* Drag-and-drop reorder logic (DOM manipulation CSS cannot do).
* Cross-component shared state via Context API.

## Anti-patterns to avoid

* Per-element boolean signals purely for CSS class toggling — use a single parent-level class or checkbox instead.
* Rust `format!` to conditionally build class strings for visual state — prefer CSS selectors that react to HTML state.
* `use_signal` for show/hide when a checkbox + `peer-checked:` or `<details>` would suffice.

---

# DHT Sync & Device Pairing

* Identity stored as a DFLT(4) DHT record: subkeys 0–2 use automerge → zstd (level 22) → AEAD; subkey 3 stores the already-encrypted keypair blob (already password-encrypted, stored compressed).
* `dht_store.rs` — generic DHT CRUD (compress + encrypt internally). `dht_sync.rs` — identity-specific layer with automerge.
* `sync.rs` models derive `Reconcile` + `Hydrate` (autosurgeon) for conflict-free CRDT merging.
* Background sync fires after local mutations (`update_onboarding`, `update_security`, `update_dob`).
* Pairing: existing device generates QR + 6-digit PIN → new device scans/pastes, enters PIN + password → `new_device_login` pulls from DHT.
* Native FFI follows the same pattern as biometric: `#[manganis::ffi]` + `spawn_blocking`. Plugins live in `native/apple/Sources/` and `native/android/`. Windows uses in-process `windows` crate APIs.
* Deep link scheme: `oo://pair?data=<base64url>` registered in Info.plist (`CFBundleURLTypes`).
* Error handling: bubble with `?`; use `.context()` only to convert `Option` → `Result`.

---

# Additional Crates & Dependencies

This project leverages several additional crates to provide enhanced functionality:

* **QR Code Generation/Scanning**: `qrcode` for generating pairing QR codes and `rqrr` for scanning them
* **Encoding/Decoding**: `base64` for data encoding in deep links and data transfer
* **Compression**: `zstd` for maximum compression (level 22) of all stored data
* **Random Number Generation**: `rand` with SIMD support for cryptographic operations
* **Error Handling**: `anyhow` for comprehensive error handling throughout the application
* **Platform-specific APIs**: `windows` crate for Windows biometric authentication
* **Web APIs**: Extensive `web-sys` bindings for web platform integration
* **Timing**: `gloo-timers` for web-based timing operations
* **Serialization**: Enhanced `recapn` (Cap'n Proto) implementation for efficient data serialization


