# Pairing + Contact Share Bundle Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Make Pairing and Add Contact copy/share behavior reliable and explicit: deep-link copy for pairing, image+bundle share with robust fallback, and shared bundle mechanics across both flows.

**Architecture:** Introduce a shared `ShareBundle` + share helper API in `helpers/platform/share.rs`, then wire `QrShareCard` to support explicit copy/share payload overrides. Pairing and Add Contact each provide their domain-specific bundle content while using the same platform share pipeline (image+text preferred, fallback to text, then clipboard). Align pairing URL parsing/validation so accepted pasted formats and normalization paths match.

**Tech Stack:** Rust, Dioxus components/signals, web_sys Web Share API + clipboard, existing QR rendering helpers, landing Astro redirect script.

---

## File map and responsibilities

- **Modify:** `src/helpers/platform/share.rs`
  - Add `ShareBundle` model + multiline formatter
  - Add `pairing_deep_link(...)` helper
  - Add shared web share function for image+text with fallback chain
- **Modify:** `src/components/shared/qr_share_card.rs`
  - Support explicit `copy_text` and `share_text`/`share_title` props
  - Route Copy/Share actions through new share helpers
- **Modify:** `src/components/auth/pairing.rs`
  - Build deep link + landing URL + share bundle from generated payload
  - Pass deep link as copy text and bundle as share text
- **Modify:** `src/components/features/chat/add_contact.rs`
  - Keep compact identity copy by explicitly setting `copy_text`
  - Add contact share bundle text through shared pipeline
- **Modify:** `src/helpers/crypto/pairing.rs`
  - Add normalization helper for pairing input formats (deep link, landing URL, raw payload)
- **Modify:** `src/helpers/validation/pairing.rs`
  - Use same normalization logic (or equivalent extraction) to avoid validator/parser mismatch
- **Modify (only if needed):** `landing/src/pages/index.astro`
  - Preserve payload losslessness for `#p/...` → `oo://pair?data=...` redirect
- **Modify docs:** `README.md`, `AGENTS.md`, `landing/README.md` (if behavior description changes are user-visible)

---

### Task 1: Add shared share bundle and helper APIs

**Files:**
- Modify: `src/helpers/platform/share.rs`

- [ ] **Step 1: Add `ShareBundle` type and formatter**

```rust
#[derive(Debug, Clone, Default)]
pub struct ShareBundle {
    pub title: Option<String>,
    pub deep_link: Option<String>,
    pub landing_url: Option<String>,
    pub raw_payload: Option<String>,
    pub pin: Option<String>,
    pub remaining_secs: Option<u64>,
    pub compact_identity: Option<String>,
    pub username: Option<String>,
}

impl ShareBundle {
    #[must_use]
    pub fn to_multiline_text(&self) -> String {
        let mut lines = Vec::<String>::new();
        if let Some(title) = &self.title {
            lines.push(title.clone());
        }
        if let Some(pin) = &self.pin {
            lines.push(format!("PIN: {pin}"));
        }
        if let Some(remaining) = self.remaining_secs {
            lines.push(format!("Time remaining: {remaining}s"));
        }
        if let Some(deep_link) = &self.deep_link {
            lines.push(format!("Deep link: {deep_link}"));
        }
        if let Some(landing_url) = &self.landing_url {
            lines.push(format!("Redirect link: {landing_url}"));
        }
        if let Some(raw_payload) = &self.raw_payload {
            lines.push(format!("Raw payload: {raw_payload}"));
        }
        if let Some(identity) = &self.compact_identity {
            lines.push(format!("Identity: {identity}"));
        }
        if let Some(username) = &self.username {
            lines.push(format!("Username: {username}"));
        }
        lines.join("\n")
    }
}
```

- [ ] **Step 2: Add deep-link helper for pairing**

```rust
#[must_use]
pub fn pairing_deep_link(payload: &str) -> String {
    format!("oo://pair?data={payload}")
}
```

- [ ] **Step 3: Add web share result enum and image+text helper**

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShareResult {
    ImageAndText,
    TextOnly,
    ClipboardFallback,
    Failed,
}
```

```rust
#[cfg(target_arch = "wasm32")]
pub async fn share_image_with_text(
    svg: &str,
    image_filename: &str,
    text: &str,
    title: &str,
) -> ShareResult {
    // 1) Try share with files + text + title
    // 2) Fallback to share_with_title(text, title)
    // 3) Fallback to copy_to_clipboard(text)
}
```

- [ ] **Step 4: Provide non-wasm stub**

```rust
#[cfg(not(target_arch = "wasm32"))]
#[allow(clippy::unused_async)]
pub async fn share_image_with_text(
    _svg: &str,
    _image_filename: &str,
    text: &str,
    _title: &str,
) -> ShareResult {
    copy_to_clipboard(text).await;
    ShareResult::ClipboardFallback
}
```

- [ ] **Step 5: Commit**

```bash
git add src/helpers/platform/share.rs
git commit -m "feat: add shared bundle and image+text share helper"
```

---

### Task 2: Update `QrShareCard` to decouple copy/share payloads

**Files:**
- Modify: `src/components/shared/qr_share_card.rs`

- [ ] **Step 1: Add props for explicit copy/share payloads**

```rust
#[component]
pub fn QrShareCard(
    // existing fields...
    #[props(default)] share_message: Option<String>,
    #[props(default)] copy_text: Option<String>,
    #[props(default)] share_text: Option<String>,
    #[props(default)] share_title: Option<String>,
) -> Element
```

- [ ] **Step 2: Compute effective copy/share strings with backward-compatible defaults**

```rust
let effective_copy: Arc<str> = Arc::from(
    copy_text
        .as_deref()
        .or(share_message.as_deref())
        .unwrap_or(link.as_str()),
);
let effective_share_text: Arc<str> = Arc::from(
    share_text
        .as_deref()
        .or(share_message.as_deref())
        .unwrap_or(link.as_str()),
);
let effective_share_title: Arc<str> =
    Arc::from(share_title.as_deref().unwrap_or(title));
```

- [ ] **Step 3: Wire Copy button to `effective_copy`**

```rust
onclick: move |_| {
    let text = Arc::clone(&effective_copy);
    async move {
        share::copy_to_clipboard(&text).await;
    }
},
```

- [ ] **Step 4: Wire Share button to image+text helper**

```rust
onclick: move |_| {
    let svg = Arc::clone(&share_svg);
    let text = Arc::clone(&effective_share_text);
    let title = Arc::clone(&effective_share_title);
    async move {
        let _ = share::share_image_with_text(
            &svg,
            image_filename,
            &text,
            &title,
        )
        .await;
    }
},
```

- [ ] **Step 5: Commit**

```bash
git add src/components/shared/qr_share_card.rs
git commit -m "feat: add explicit copy/share payload controls to qr share card"
```

---

### Task 3: Pairing flow wiring (deep-link copy + full share bundle)

**Files:**
- Modify: `src/components/auth/pairing.rs`
- Modify: `src/helpers/platform/share.rs` (if missing tiny helper imports)

- [ ] **Step 1: Expand `PairingShare` state with URLs/payload**

```rust
#[derive(Clone)]
struct PairingShare {
    qr: ShareableQrData,
    pin: String,
    payload: String,
    deep_link: String,
    landing_url: String,
}
```

- [ ] **Step 2: Build both URLs at generation time**

```rust
let (payload, pin) = generate_pairing_payload(&dht_key, &kp, &pw).await?;
let deep_link = share::pairing_deep_link(&payload);
let landing_url = pairing_share_url(&payload);
let qr = ShareableQrData::generate(&payload, landing_url.clone()).await?;
share_data.set(Some(PairingShare {
    qr,
    pin,
    payload,
    deep_link,
    landing_url,
}));
```

- [ ] **Step 3: Build share bundle text at render-time using remaining seconds**

```rust
let share_bundle = share::ShareBundle {
    title: Some("Pairing details".to_string()),
    pin: Some(sd.pin.clone()),
    deep_link: Some(sd.deep_link.clone()),
    landing_url: Some(sd.landing_url.clone()),
    raw_payload: Some(sd.payload.clone()),
    remaining_secs: Some(remaining_secs()),
    ..share::ShareBundle::default()
};
```

- [ ] **Step 4: Pass explicit card props**

```rust
QrShareCard {
    // existing props...
    link: sd.qr.link,
    copy_text: Some(sd.deep_link.clone()),
    share_text: Some(share_bundle.to_multiline_text()),
    share_title: Some("Pairing QR".to_string()),
}
```

- [ ] **Step 5: Commit**

```bash
git add src/components/auth/pairing.rs src/helpers/platform/share.rs
git commit -m "feat: make pairing copy deep-link only and share full bundle"
```

---

### Task 4: Add Contact flow wiring (preserve copy behavior, richer share)

**Files:**
- Modify: `src/components/features/chat/add_contact.rs`

- [ ] **Step 1: Build explicit share bundle text for contact**

```rust
let share_bundle = share::ShareBundle {
    title: Some("Add me on oo".to_string()),
    username: Some(username.clone()),
    compact_identity: Some(msg.clone()),
    landing_url: Some(qr.link.clone()),
    raw_payload: Some(payload.clone()),
    ..share::ShareBundle::default()
};
```

- [ ] **Step 2: Pass explicit copy/share props into `QrShareCard`**

```rust
QrShareCard {
    // existing props...
    share_message: None,
    copy_text: Some(msg.clone()), // keep compact identity copy behavior
    share_text: Some(share_bundle.to_multiline_text()),
    share_title: Some("Your Contact QR".to_string()),
}
```

- [ ] **Step 3: Commit**

```bash
git add src/components/features/chat/add_contact.rs
git commit -m "feat: align add-contact share flow with shared bundle API"
```

---

### Task 5: Parser/validator normalization alignment

**Files:**
- Modify: `src/helpers/crypto/pairing.rs`
- Modify: `src/helpers/validation/pairing.rs`
- Modify: `src/components/auth/pairing.rs` (small call-site normalization if needed)

- [ ] **Step 1: Add shared normalization utility in pairing crypto helper**

```rust
#[must_use]
pub fn extract_pairing_payload(input: &str) -> Option<&str> {
    input
        .strip_prefix("oo://pair?data=")
        .or_else(|| input.strip_prefix("oo://pair/?data="))
        .or_else(|| {
            let query = input.strip_prefix("oo://pair?")?;
            query.split('&').find_map(|p| p.strip_prefix("data="))
        })
        .or_else(|| {
            let (_, fragment) = input.split_once('#')?;
            fragment.strip_prefix("p/")
        })
        .or(Some(input))
}
```

- [ ] **Step 2: Use normalization in validator before base64 decode**

```rust
let payload_only = extract_pairing_payload(payload).unwrap_or(payload);
if payload_only.len() < MIN_PAYLOAD_LENGTH {
    return false;
}
URL_SAFE_NO_PAD.decode(payload_only).is_ok()
```

- [ ] **Step 3: Use the same extraction in pairing consume path**

```rust
let data = extract_pairing_payload(&payload).unwrap_or(&payload);
let (dht_key, keypair) = decrypt_pairing_payload(data, &pin, &password).await?;
```

- [ ] **Step 4: Commit**

```bash
git add src/helpers/crypto/pairing.rs src/helpers/validation/pairing.rs src/components/auth/pairing.rs
git commit -m "fix: align pairing parser and validator URL normalization"
```

---

### Task 6: Landing redirect compatibility check/update

**Files:**
- Modify (if needed): `landing/src/pages/index.astro`
- Modify (if needed): `landing/README.md`

- [ ] **Step 1: Verify no double-encoding for `#p/{payload}` redirect**

Code to inspect:

```ts
const deepLink = 'oo://pair?data=' + encodeURIComponent(data);
```

Decision rule:

- Keep `encodeURIComponent` only if payload may include characters unsafe for URL query in current generation path.
- If payload is already URL-safe base64url, use direct interpolation for consistent copy/paste readability.

- [ ] **Step 2: Apply change only if mismatch found**

```ts
const deepLink = 'oo://pair?data=' + data;
```

- [ ] **Step 3: Update landing docs only if behavior changed**

```md
`/#p/{payload}` redirects to `oo://pair?data={payload}` without additional encoding.
```

- [ ] **Step 4: Commit**

```bash
git add landing/src/pages/index.astro landing/README.md
git commit -m "fix: keep landing pairing redirect payload lossless"
```

---

### Task 7: Verification and docs sync

**Files:**
- Modify: `README.md` (if user-visible share behavior documented)
- Modify: `AGENTS.md` (if coding conventions/flow summary changed)
- Modify: `docs/peer-signaling.md` or related docs only if touched behavior is referenced there

- [ ] **Step 1: Run required verification commands**

Run:

```bash
cargo clippy -- -D warnings
cargo check
dotenvx run -- ~/.cargo/bin/dx build --platform desktop
dotenvx run -- ~/.cargo/bin/dx build --platform web
```

Expected:

- Commands complete without errors.
- Existing target-feature warnings may appear; no new compile/lint failures.

- [ ] **Step 2: Manual behavior checks**

1. Pairing page (logged in):
   - Copy button clipboard value starts with `oo://pair?data=`.
   - Share button in supported browser sends QR image + multiline text bundle.
2. Pairing page (receiver):
   - Paste deep link, landing URL, and raw payload in separate tries; each is accepted and pairs with valid PIN/password.
3. Add Contact:
   - Copy remains compact identity.
   - Share sends image+text where supported, fallback to text/clipboard otherwise.

- [ ] **Step 3: Update docs for changed user-visible share behavior**

Example content update targets:

```md
- Pairing Copy now copies deep link (`oo://pair?data=...`).
- Pairing Share includes QR image + bundle details (PIN, links, payload, remaining time) with fallback chain.
```

- [ ] **Step 4: Final commit**

```bash
git add README.md AGENTS.md src/helpers/platform/share.rs src/components/shared/qr_share_card.rs src/components/auth/pairing.rs src/components/features/chat/add_contact.rs src/helpers/crypto/pairing.rs src/helpers/validation/pairing.rs landing/src/pages/index.astro landing/README.md
git commit -m "feat: unify pairing/contact copy-share behavior with bundle sharing"
```

---

## Self-review checklist (completed)

- Spec coverage: All approved requirements mapped to tasks (pairing copy format, pairing share bundle content, add-contact shared fix, parser/validator alignment, landing compatibility check).
- Placeholder scan: No TODO/TBD placeholders; each task contains concrete files, code snippets, commands.
- Type consistency: `ShareBundle`, `copy_text`, `share_text`, `share_title`, and normalization helper names remain consistent across tasks.
