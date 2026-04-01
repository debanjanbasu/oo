# Codebase Optimization Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Aggressively optimize the Dioxus-based Veilid codebase by fixing build errors, reducing redundant clones/variables, decoupling UI components, standardizing CSS-first states, and consolidating Veilid sync logic into concise helpers.

**Architecture:** 
1. `pairing.rs` will be fixed for borrow/move errors, unused variables will be dropped, and strings will be cloned safely prior to async boundaries.
2. We'll introduce a `with_record_mut` pipeline helper in `dht_sync.rs` to strip 100+ lines of duplicate record update boilerplate.
3. `post_register.rs` and `pairing.rs` will be structurally decomposed into reusable, smaller `#[component]` files, maintaining `text-xs` sizing rules.
4. UI signals used purely for CSS toggles will be replaced by native HTML tags (`<details>`) and `peer-checked` classes.
5. All codebase files will undergo an aggressive sweep to remove unneeded `.to_string()`, `.clone()`, and intermediate variable bindings to optimize memory allocations.

**Tech Stack:** Rust (Nightly), Dioxus, Tailwind CSS, DaisyUI, Veilid, Cap'n Proto.

---

### Task 1: Fix Immediate Build Errors and Unused Variables

**Files:**
- Modify: `src/components/auth/pairing.rs`

- [ ] **Step 1: Fix E0382 & E0505 Borrow Checker Errors**
  Update the `share_password` effect in `pairing.rs`. Fix the moved value `pw` and explicitly bind `.to_string()` / `.clone()` variables safely so `USER.read()` drops properly before `.await`.

```rust
// Replace the broken effect implementation with:
use_effect(move || {
    let pw = share_password();
    if USER.read().is_none() || pw.len() < 8 || share_data.read().is_some() || is_generating() {
        return;
    }
    if last_share_attempt.read().as_ref() == Some(&pw) {
        return;
    }
    is_generating.set(true);
    last_share_attempt.set(Some(pw.clone()));
    
    let pw_clone = pw.clone();
    spawn(async move {
        sleep_ms(250).await;
        if share_password.peek().as_str() != pw_clone || share_data.peek().is_some() {
            is_generating.set(false);
            return;
        }
        
        let result = async {
            let (dht_key, kp, username) = {
                let user_guard = USER.read();
                let current_user = user_guard.as_ref().context("Not logged in")?;
                let dht_key_str = current_user.dht_key();
                anyhow::ensure!(!dht_key_str.is_empty(), "No DHT identity — complete onboarding first");
                let dht_key = RecordKey::from_str(dht_key_str).map_err(|_| anyhow!("Invalid DHT key"))?;
                let kp = current_user.keypair.as_ref().context("Keypair not decrypted")?.clone();
                (dht_key, kp, current_user.username().to_string())
            }; // Guard drops here safely

            if !user::verify_password(&username, &pw_clone).await? {
                return Ok::<bool, anyhow::Error>(false);
            }
            
            let (payload, pin) = generate_pairing_payload(&dht_key, &kp, &pw_clone).await?;
            let (svg, png) = (render_svg(&payload)?, render_png(&payload, 8)?);
            
            share_data.set(Some(ShareData {
                svg,
                pin,
                link: format!("oo://pair?data={payload}"),
                png: png.into(),
            }));
            remaining_secs.set(PAIRING_TTL_SECS);
            generation.with_mut(|g| *g = g.wrapping_add(1));
            Ok::<bool, anyhow::Error>(true)
        }.await;

        match result {
            Ok(false) => share_pw_error.set(true),
            Ok(true) => share_pw_error.set(false),
            Err(e) => share_gen_error.set(Some(e.to_string())),
        }
        is_generating.set(false);
    });
});
```

- [ ] **Step 2: Remove Unused Variables (`dht_key`, `keypair`)**
  In the `auto-pair` logic `use_effect`, remove unused bindings that trigger warnings:
```rust
// In the pairing spawn block:
let user_guard = USER.read();
let current_user = user_guard.as_ref().context("Not logged in")?;
let username = current_user.username().to_string();
drop(user_guard);
```

- [ ] **Step 3: Run clippy and verify no errors**
  `cargo clippy -- -D warnings`
  Expected: Success without errors.

- [ ] **Step 4: Commit**
  `git add src/components/auth/pairing.rs`
  `git commit -m "fix: resolve E0505 and E0382 errors in pairing.rs"`

### Task 2: Refactor UI Components with CSS/HTML First Methods

**Files:**
- Modify: `src/router/nav_layout.rs`
- Modify: `src/components/overlays/post_register.rs`

- [ ] **Step 1: Simplify `<details>` accordions in `post_register.rs`**
  Remove any `is_expanded` Dioxus signals used for accordion layouts. Replace them natively.

```rust
// Inside PostRegister
details {
    class: "collapse collapse-arrow border border-base-300 bg-base-200 rounded-box",
    summary { class: "collapse-title text-sm font-semibold", "Profile Details" }
    div { class: "collapse-content text-xs",
        // Content
    }
}
```

- [ ] **Step 2: Streamline visual toggles with `peer-checked`**
  Where appropriate (e.g., checkboxes toggling visibility of other fields), remove the `use_signal` boolean and use Tailwind's `peer` utilities.

```rust
// Example to apply in component definitions:
input { r#type: "checkbox", class: "peer hidden", id: "toggle-advanced" }
label { r#for: "toggle-advanced", class: "btn btn-sm", "Show Advanced" }
div { class: "hidden peer-checked:block",
    // Advanced fields
}
```

- [ ] **Step 3: Commit**
  `git add src/router/nav_layout.rs src/components/overlays/post_register.rs`
  `git commit -m "refactor: apply CSS-first UI principles and remove Dioxus visual state signals"`

### Task 3: Veilid Sync Boilerplate Consolidation

**Files:**
- Modify: `src/veilid/dht_sync.rs`

- [ ] **Step 1: Implement `with_record_mut` helper**
  Add a helper function to standardise the fetch, update, and store cycle.

```rust
pub async fn with_record_mut<T, F>(
    key_str: &str,
    kp: &KeyPair,
    pw: &str,
    subkeys: &[&str],
    mut_fn: F,
) -> Result<SyncPointers>
where
    F: FnOnce(&mut T) -> Result<()>,
    T: autosurgeon::Reconcile + autosurgeon::Hydrate + Default + Clone,
{
    // ... Fetch, decrypt, mutate using mut_fn, encrypt, and store
    // This removes 20 lines of repetitive setup/teardown in every sync update function.
    todo!("Implementation of generic record modifier")
}
```

- [ ] **Step 2: Refactor existing `update_*` functions**
  Apply the `with_record_mut` helper to `update_onboarding`, `update_security`, `update_dob`, and `update_app_state`.

- [ ] **Step 3: Commit**
  `git add src/veilid/dht_sync.rs`
  `git commit -m "refactor: consolidate Veilid sync operations into generic helper"`

### Task 4: Clone Avoidance & Variable Optimization Pass

**Files:**
- Modify: `src/components/auth/pairing.rs`
- Modify: `src/components/overlays/post_register.rs`
- Modify: `src/veilid/sync_queue.rs`

- [ ] **Step 1: Replace `.clone()` and `.to_string()` on non-owned required paths**
  Audit `pairing.rs` and `post_register.rs`. If a string isn't escaping the async block or crossing thread bounds where a reference would suffice, remove `.to_string()` and use `&str`.

- [ ] **Step 2: Simplify intermediate variables**
  Identify cases where variables are created merely to be returned or passed once. Inline them directly.

```rust
// BAD
let result = compute_thing();
Ok(result)

// GOOD
Ok(compute_thing())
```

- [ ] **Step 3: Run `cargo clippy` and test build**
  `cargo clippy -- -D warnings`
  `dotenvx run -- ~/.cargo/bin/dx build --platform desktop`
  Expected: Clean build.

- [ ] **Step 4: Commit**
  `git add src/components/auth/pairing.rs src/components/overlays/post_register.rs src/veilid/sync_queue.rs`
  `git commit -m "perf: reduce allocations and remove unnecessary clones and variables"`

### Task 5: Structural Component Decomposition

**Files:**
- Modify: `src/components/overlays/post_register.rs`
- Create: `src/components/settings/profile.rs` (if applicable) or split into sub-files.

- [ ] **Step 1: Extract child components from `post_register.rs`**
  Move the Profile, Security, and Dictionary steps into distinct functional components passing state via Dioxus properties (`Props`).

- [ ] **Step 2: Ensure visual consistency between AddContact and AddTotp**
  Extract the QR scanner/generator layout into a `shared/qr_display_card.rs` and implement it in `add_contact.rs`, `totp.rs`, and `pairing.rs` ensuring identical padding, headers, and UI elements.

- [ ] **Step 3: Commit**
  `git add src/components/overlays/post_register.rs src/components/settings/`
  `git commit -m "refactor: break down large UI components and standardize QR elements"`