# Codebase Optimization & Simplification Design

## Overview
This document outlines an aggressive, full-stack overhaul to optimize and simplify the Dioxus-based Veilid application. The goal is to reduce complexity, eliminate unnecessary state, fix outstanding borrow checker errors, and minimize repetitive Veilid sync boilerplate, adhering to the project's strict guidelines.

## 1. UI State & CSS-First Simplification
The project guidelines mandate "Native CSS & HTML First". Currently, components rely heavily on Dioxus `use_signal` and `use_memo` for visual toggles.

*   **Action**: Audit `post_register.rs`, `pairing.rs`, and `nav_layout.rs`.
*   **Strategy**: Replace boolean `use_signal` visual toggles (e.g., `show_modal`, `is_expanded`) with HTML `<details>`/`<summary>`, hidden checkboxes (`peer-checked`), and CSS `:has()` or `:checked` selectors.
*   **Text Sizing**: Enforce the `text-xs` wrapper inheritance pattern across all full-page components (like `post_register.rs` and `pairing.rs`). Eliminate local DaisyUI `card-title` usage which breaks inheritance.

## 2. Component Decomposition
Large files increase cognitive load and merge conflict frequency.

*   **`post_register.rs` (421 lines)**:
    *   Currently a monolithic wizard.
    *   **Action**: Extract the individual steps (`ProfileStep`, `SecurityStep`, `DictionaryStep`) into separate component functions/files within `src/components/overlays/`.
    *   Maintain the parent `active_step` signal but delegate rendering logic to children.
*   **`pairing.rs` (367 lines)**:
    *   Currently mixes QR generation, QR scanning, form validation, and Veilid pairing logic.
    *   **Action**: Extract the QR Share UI and the QR Scanner UI into smaller helper widgets inside `src/components/auth/`.

## 3. Veilid Sync & Boilerplate Consolidation
Updating DHT subkeys currently requires repetitive boilerplate (fetching, decrypting, applying automerge operations, encrypting, storing).

*   **`dht_sync.rs`**:
    *   **Action**: Create a unified, generic helper function (e.g., `with_record_mut<T, F>`) that abstracts the fetch -> decrypt -> mutate -> encrypt -> store pipeline.
    *   Apply this helper across all sync functions (`update_onboarding`, `update_security`, etc.) to drastically reduce line count and potential points of failure.
*   **Error Handling**:
    *   Ensure all secondary operations use `warn!("... failed: {e}")` instead of swallowing errors, confirming zero `let _ =` usages remain for non-fatal ops (already mostly compliant, but enforcing moving forward).

## 4. Immediate Bugfixes & Warnings
*   **`pairing.rs`**: Fix the E0505 (borrow checker `USER.read()`) and E0382 (moved value `pw`) errors.
    *   *Fix*: Clone `pw` and securely drop the `USER.read()` guard explicitly *before* the `.await` point inside the `spawn` closure.
*   **Clippy Warnings**: Remove unused variables (`dht_key`, `keypair`) in `pairing.rs` to ensure a completely clean build.

## 5. Clone Avoidance & Memory Optimization
*   **Action**: Audit the codebase for unnecessary `.to_string()` or `.clone()` calls on high-frequency data (like usernames or IDs).
*   **Strategy**: Replace with `Arc<str>` or `&str` references wherever ownership transfer isn't strictly necessary, adhering to the "Clone Avoidance Guidelines".

## 6. Visual Consistency Standardization
*   **Action**: Unify the UI and layout for QR code sharing and scanning across the application.
*   **Strategy**: Currently, `add_contact.rs`, `totp.rs`, and `pairing.rs` have divergent UI implementations for showing QR codes and initiating scans.
    *   Create a single, reusable `QrShareCard` or `QrDisplay` component (if not already fully leveraged) that guarantees the same look and feel (padding, styling, copy actions) across Device Pairing and Contact Sharing.
    *   Unify the layout of the `AddContact` page and the `AddTotp` page so they use the same structural pattern (e.g., an identical `CenteredPage` card layout, input placements, and action buttons).

## Verification
Following implementation, the system must pass:
1. `cargo clippy -- -D warnings`
2. `dotenvx run -- ~/.cargo/bin/dx build --platform desktop`