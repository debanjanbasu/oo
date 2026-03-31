# Codebase Simplification & Unification Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Consolidate repeated UI, parsing, and data-flow patterns into shared primitives so behavior stays consistent across auth/features/Veilid integration while reducing maintenance overhead.

**Architecture:** Introduce a small set of shared components/helpers at clear boundaries: UI shell primitives (modal and field patterns), deep-link codec helpers, and common user-context extraction utilities. Migrate high-traffic call sites first (pairing, chat add-contact, totp, auth pages), then normalize backend helper patterns in Veilid/helpers/models. Keep behavior-compatible and incrementally verifiable after each task.

**Tech Stack:** Rust nightly, Dioxus, Tailwind/DaisyUI, Veilid (`with_record`/DHT sync), recapn/Cap'n Proto, cargo check/clippy.

---

## Scope Decomposition

This request spans multiple independent subsystems. Execute as 4 focused tracks (each shippable on its own):

1. **UI modal + form unification** (auth/features components)
2. **Deep-link/QR payload codec unification** (helpers + call sites)
3. **State/context helper unification** (`USER.read()` extraction and repeated patterns)
4. **Veilid/DHT helper normalization**

## File Structure Map

- Create: `src/components/shared/modal_shell.rs` — shared fullscreen modal shell with safe-area + scroll semantics.
- Create: `src/components/shared/form_field.rs` — shared hint/error block and common compact field wrapper.
- Create: `src/helpers/link_codec.rs` — shared codec for `oo://pair?data=...` and `oo://chat?data=...` (encode/decode + normalization).
- Create: `src/helpers/user_context.rs` — helper accessors that safely extract user-derived values without holding guards across awaits.
- Modify: `src/components/shared/mod.rs` — export new shared components.
- Modify: `src/components/features/chat/add_contact.rs` — consume modal shell + field primitives + link codec.
- Modify: `src/components/auth/pairing.rs` — consume field primitives + link codec where possible.
- Modify: `src/components/features/totp.rs` — consume field primitives for QR acquisition row consistency.
- Modify: `src/components/auth/login_signup.rs` — consume shared field hint/error wrappers.
- Modify: `src/helpers/chat.rs` — move chat-link parsing/decoding into link codec.
- Modify: `src/helpers/crypto/pairing.rs` — move pair-link parsing into link codec.
- Modify: `src/components/settings/security/mod.rs` — use `user_context` helper.
- Modify: `src/components/settings/profile.rs` — use `user_context` helper.
- Modify: `src/components/overlays/post_register.rs` — use `user_context` helper.

---

### Task 1: Modal Shell Unification (small-screen safe scrolling)

**Files:**
- Create: `src/components/shared/modal_shell.rs`
- Modify: `src/components/shared/mod.rs`
- Modify: `src/components/features/chat/add_contact.rs`
- Test: `manual` (Chrome mobile emulation iPhone SE portrait/landscape)

- [ ] **Step 1: Reproduce current small-screen modal behavior**

Run: `dotenvx run -- ~/.cargo/bin/dx serve`, open `/chat`, trigger Add Contact modal in iPhone SE emulation.
Expected: in portrait and landscape, note whether content below fold is reachable by scroll (fail = cannot reach footer actions).

- [ ] **Step 2: Implement shared `ModalShell`**

Implement a component with:
- backdrop: `fixed inset-0 z-50 bg-black/50`
- viewport scroll: `overflow-y-auto p-4`
- card wrapper: `my-auto max-h-[calc(100dvh-2rem)] overflow-y-auto`
- close-on-backdrop click and stop propagation in card.

- [ ] **Step 3: Migrate Add Contact modal to `ModalShell`**

Replace ad-hoc wrapper classes in `add_contact.rs` with the shared shell; keep content unchanged.

- [ ] **Step 4: Verify on iPhone SE portrait + landscape**

Run manual check in browser emulation and ensure card body scrolls when content exceeds height.
Pass criteria:
- Portrait: Add Contact footer buttons reachable via vertical scroll.
- Landscape: QR card and input section both reachable via scroll.
- Backdrop tap still closes modal; card tap does not close modal.

- [ ] **Step 5: Commit**

```bash
git add src/components/shared/modal_shell.rs src/components/shared/mod.rs src/components/features/chat/add_contact.rs
git commit -m "refactor: unify modal shell behavior for small-screen overlays"
```

---

### Task 2: Form Field & Hint/Error Unification

**Files:**
- Create: `src/components/shared/form_field.rs`
- Modify: `src/components/shared/mod.rs`
- Modify: `src/components/auth/login_signup.rs`
- Modify: `src/components/auth/pairing.rs`
- Modify: `src/components/features/totp.rs`
- Modify: `src/components/features/chat/add_contact.rs`
- Test: `manual + cargo check`

- [ ] **Step 1: Add shared `FieldHintOrError` primitive**

Provide one component with props:
- `hint: &'static str`
- `error: Option<String>` (or `Option<Cow<'static, str>>` variant wrapper)
- `aria_live: &'static str` default `"polite"`

- [ ] **Step 2: Add shared compact join-row wrapper**

Encapsulate repeated class shape:
- row: `join w-full`
- input: `input input-sm join-item w-full`

Keep it simple; do not over-abstract event handlers.

- [ ] **Step 3: Migrate auth/features call sites**

Replace repeated hint/error markup in target files while preserving page-specific copy.

- [ ] **Step 4: Verify visual parity + accessibility**

Check helper text, error rendering, and `aria-live` behavior on pairing/login/add-contact.

- [ ] **Step 5: Commit**

```bash
git add src/components/shared/form_field.rs src/components/shared/mod.rs src/components/auth/login_signup.rs src/components/auth/pairing.rs src/components/features/totp.rs src/components/features/chat/add_contact.rs
git commit -m "refactor: centralize compact field hint and error rendering"
```

---

### Task 3: Deep-Link Codec Unification

**Files:**
- Create: `src/helpers/link_codec.rs`
- Modify: `src/helpers/mod.rs`
- Modify: `src/helpers/chat.rs`
- Modify: `src/helpers/crypto/pairing.rs`
- Modify: `src/components/auth/pairing.rs`
- Modify: `src/components/features/chat/add_contact.rs`
- Test: unit tests in `src/helpers/link_codec.rs` + cargo checks

- [ ] **Step 1: Write failing unit tests for link normalization**

Cover:
- `oo://pair?data=...` and `oo://pair/?data=...`
- `oo://chat?data=...` and `oo://chat/?data=...`
- invalid/empty payloads
- legacy `oo://chat?dht=...&user=...`

- [ ] **Step 2: Implement codec helpers**

Provide explicit functions:
- `parse_pair_data(url: &str) -> Option<&str>`
- `build_pair_link(data: &str) -> String`
- `parse_chat_payload(input: &str) -> Result<(String, String), String>`
- `build_chat_link(payload: &str) -> String`

Behavior contract (must be documented in rustdoc + tests):
- Pair parser accepts only `oo://pair?data=` and `oo://pair/?data=`.
- Chat parser accepts:
  - `oo://chat?data=` / `oo://chat/?data=` (base64url payload)
  - legacy `oo://chat?dht=...&user=...` (normalized to `(user, dht)`)
  - raw payload `user|dht`
- Missing/invalid payload yields explicit error strings (no silent fallback).

- [ ] **Step 3: Migrate chat/pairing call sites**

Replace inline `strip_prefix` and `format!("oo://...")` calls with helper API.

- [ ] **Step 4: Run tests and linters**

Run: `cargo test link_codec -- --nocapture` (or targeted module tests), `cargo check`, `cargo clippy`.
Pass criteria:
- Parser tests cover both canonical and legacy formats.
- Existing pairing and add-contact flows still accept links produced by UI share buttons.

- [ ] **Step 5: Commit**

```bash
git add src/helpers/link_codec.rs src/helpers/mod.rs src/helpers/chat.rs src/helpers/crypto/pairing.rs src/components/auth/pairing.rs src/components/features/chat/add_contact.rs
git commit -m "refactor: unify oo:// deep-link encoding and parsing"
```

---

### Task 4: User Context Extraction Helper

**Files:**
- Create: `src/helpers/user_context.rs`
- Modify: `src/helpers/mod.rs`
- Modify: `src/components/settings/security/mod.rs`
- Modify: `src/components/settings/profile.rs`
- Modify: `src/components/overlays/post_register.rs`
- Modify: `src/components/auth/pairing.rs`
- Modify: `src/components/features/chat/add_contact.rs`
- Test: `cargo check`, targeted page smoke run

- [ ] **Step 1: Implement helper accessors**

Add functions that return extracted owned values and drop guard immediately, e.g.:
- `current_username_arc() -> Option<Arc<str>>`
- `current_user_dht_key_arc() -> Option<Arc<str>>`
- `current_user_keypair() -> Option<KeyPair>`

Rule: prefer `Arc<str>` at helper boundary and convert to `String` only where APIs require owned UTF-8 buffers.

- [ ] **Step 2: Replace repeated guard/drop patterns**

Migrate call sites that currently do:
- `let user_guard = USER.read(); ... drop(user_guard);`

- [ ] **Step 3: Verify no guard crosses await points**

Run `cargo check` + `cargo clippy` and inspect changed async blocks for hold-across-await risks.
Pass criteria: no `USER.read()` guard is live across `.await` in touched files.

- [ ] **Step 4: Commit**

```bash
git add src/helpers/user_context.rs src/helpers/mod.rs src/components/settings/security/mod.rs src/components/settings/profile.rs src/components/overlays/post_register.rs src/components/auth/pairing.rs src/components/features/chat/add_contact.rs
git commit -m "refactor: centralize USER signal value extraction helpers"
```

---

### Task 5: Veilid/DHT Helper Normalization (targeted)

**Files:**
- Modify: `src/helpers/chat.rs`
- Modify: `src/helpers/sync/store_trait.rs`
- Modify: `src/veilid/sync_manager.rs`
- Modify: `src/veilid/dht_watcher.rs`
- Test: `cargo check`, `cargo clippy`, smoke sync flows

- [ ] **Step 1: Identify repeated non-fatal warn blocks**

Catalog repeated `if let Err(e) = ... { warn!(...) }` where wording or control flow can be standardized without hiding context.

- [ ] **Step 2: Add tiny helper where beneficial**

Only where repetition is high and semantics identical (avoid over-abstraction).

- [ ] **Step 3: Normalize call sites**

Migrate a narrow set first (chat + watcher paths).

- [ ] **Step 4: Verify sync behavior**

Run app and exercise contact add + background sync; ensure no regressions in queue processing.
Pass criteria:
- Contact add still succeeds from scanned/uploaded payload.
- No new warning spam loops in logs for sync queue processing.
- `SYNC_STATUS` transitions to idle after pending ops drain.

Verification commands:
- `cargo check`
- `cargo clippy`
- `dotenvx run -- ~/.cargo/bin/dx serve`

Manual sequence:
1. Open `/chat`, add one contact via pasted `oo://chat?data=...` payload.
2. Wait for sync queue to process; observe activity indicators return idle.
3. Restart app once; verify contact still present from local store.

Rollback rule (if regressions appear):
- Revert only helper-abstraction additions from this task (keep business-logic call sites intact), then re-run the same verification sequence.

- [ ] **Step 5: Commit**

```bash
git add src/helpers/chat.rs src/helpers/sync/store_trait.rs src/veilid/sync_manager.rs src/veilid/dht_watcher.rs
git commit -m "refactor: normalize repeated non-fatal sync warning patterns"
```

---

### Task 6: Final Verification & Integration

**Files:**
- Modify: `docs/superpowers/plans/2026-03-31-simplification-unification-roadmap.md` (checklist progress)

- [ ] **Step 1: Run full verification commands**

Run:
- `cargo check`
- `cargo clippy`
- `dotenvx run -- ~/.cargo/bin/dx build --platform web`
- `dotenvx run -- ~/.cargo/bin/dx build --platform desktop`

Expected:
- All commands exit 0.
- No new warnings/errors from changed modules.

- [ ] **Step 2: Manual route checks (critical paths)**

Verify:
- `/pair` (scan/upload + share card)
- `/totp` (scan/upload)
- `/chat` add-contact modal (share + scan/upload + small-screen scroll)

Per-track acceptance checklist:
- Task 1 accepted when small-screen modal content is fully reachable and backdrop-close behavior remains correct.
- Task 2 accepted when migrated pages render same copy/errors with shared components and no layout regression.
- Task 3 accepted when legacy + canonical links parse and generated links round-trip.
- Task 4 accepted when touched files have no `USER.read()` guard held across await.
- Task 5 accepted when sync queue behavior is unchanged and no warning loops are introduced.

- [ ] **Step 3: Commit by task track**

Create final commits only for the implemented tracks.

---

## Out-of-Scope Follow-up (separate plan)

- Repo hygiene and temporary-artifact cleanup (`node-compile-cache/`, `.tmp*`, `.gitignore` tuning) should be handled in a dedicated cleanup plan to keep this roadmap focused on simplification/unification behavior.
- `overrides.css` rule pruning should be scheduled only after modal-shell migration stabilizes, to avoid prematurely removing needed compatibility selectors.

---

## Execution Notes

- Prioritize Tasks 1-3 first (highest UX + maintainability impact).
- Keep Task 5 intentionally narrow to avoid accidental architecture churn.
- If any task balloons, split it into a new standalone plan.
