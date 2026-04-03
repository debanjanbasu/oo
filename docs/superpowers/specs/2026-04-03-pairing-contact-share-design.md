# Pairing + Contact Share Bundle Design

## Problem

Web copy/share behavior for QR cards is inconsistent with the pairing intake path:

- Pairing share currently emits landing links (`https://oo-app.pages.dev/#p/{payload}`), while the desired copy format is deep link (`oo://pair?data=...`).
- `QrShareCard` has one shared message/link flow for both copy and share, which does not support different payloads per action.
- Add Contact uses the same card mechanics and can suffer similar mismatch/format drift.

The desired behavior is:

1. **Pairing Copy**: deep link only (`oo://pair?data=<payload>`).
2. **Pairing Share**: share QR image + rich text bundle (with fallback chain), including PIN, deep link, landing URL, raw payload, and remaining time.
3. **Add Contact**: keep compact identity copy behavior, but use the same robust share bundle pipeline.

## Scope

In scope:

- `src/helpers/platform/share.rs`
- `src/components/shared/qr_share_card.rs`
- `src/components/auth/pairing.rs`
- `src/components/features/chat/add_contact.rs`
- `src/helpers/validation/pairing.rs` and `src/helpers/crypto/pairing.rs` alignment (normalization compatibility)
- `landing/src/pages/index.astro` only if required for redirect compatibility.

Out of scope:

- Non-QR share flows (TOTP, generic text-only shares not using `QrShareCard`).
- New server/backend behavior.

## Design

### 1) Shared bundle model and formatting API

Add a shared, explicit bundle type in `helpers/platform/share.rs`:

- `ShareBundle` with optional fields for:
  - `title`
  - `deep_link`
  - `landing_url`
  - `raw_payload`
  - `pin`
  - `remaining_secs`
  - `compact_identity`
  - `username`
- `ShareBundle::to_multiline_text()` for readable messaging-app output.

This keeps text construction out of UI components and prevents formatting drift.

### 2) Shared web share helper with fallback chain

Add helper(s) in `helpers/platform/share.rs`:

- `share_image_with_text(svg, image_filename, text, title) -> ShareResult`

Behavior on web:

1. Try `navigator.share` with **file(s) + text + title**.
2. If unsupported, try `navigator.share` with **text + title**.
3. If unavailable/fails, fallback to clipboard with the same bundle text.

`ShareResult` should indicate which path succeeded (`image_and_text`, `text_only`, `clipboard_fallback`, `failed`) for logging/telemetry hooks.

### 3) QrShareCard API split for copy vs share semantics

Extend `QrShareCard` props to decouple action payloads:

- `copy_text: Option<String>` (what Copy writes to clipboard)
- `share_text: Option<String>` (what Share sends to messaging apps)
- `share_title: Option<String>` (share title override)
- Keep existing defaults so old callers preserve current behavior without migration.

Rules:

- **Copy button** uses `copy_text` when present, otherwise current behavior.
- **Share button** uses image + `share_text` when present via shared helper.

### 4) Pairing wiring

In `components/auth/pairing.rs`, when payload is generated:

- Build both URLs from payload:
  - deep link: `oo://pair?data=<payload>`
  - landing URL: `https://oo-app.pages.dev/#p/<payload>`
- Build `ShareBundle` with:
  - PIN
  - deep link
  - landing URL
  - raw payload
  - remaining time snapshot at share action
- Pass to `QrShareCard`:
  - `copy_text = deep_link`
  - `share_text = bundle.to_multiline_text()`
  - `share_title = "Pairing QR"`

### 5) Add Contact wiring

In `components/features/chat/add_contact.rs`:

- Keep existing copy behavior:
  - `copy_text = compact_identity` (explicitly set)
- Build contact share bundle text (username, compact identity, contact URL, raw payload).
- Pass share bundle text via `share_text` so Share behavior is consistent with pairing (image+text, then fallback chain).

### 6) Parser/validator compatibility alignment

Normalize accepted formats so validation and parsing are consistent:

- Accept:
  - raw base64 payload
  - `oo://pair?data=...` (including additional query params)
  - `https://.../#p/...`
- Ensure input validation does not reject URLs that parser can normalize.

Implementation target:

- Add/adjust a normalization helper used by both validation and consume path.

### 7) Landing redirector check

Current landing route already builds deep link from `#p/` payload. Keep as-is unless compatibility tests reveal an encoding mismatch. If changed, keep payload lossless and avoid double-encoding.

## Data flow

1. Pairing generates payload + PIN.
2. UI derives deep link + landing URL + bundle.
3. Copy action writes deep link only.
4. Share action attempts image+bundle text via shared helper.
5. Receiver pastes deep link/landing/raw payload; normalize -> decrypt using PIN/password.

## Error handling

- No silent share failures:
  - image+text share failure must continue to text share attempt.
  - text share failure must continue to clipboard fallback.
- Pairing form remains interactive regardless of share outcome.

## Verification plan

1. Pairing Copy copies only `oo://pair?data=...`.
2. Pairing Share in web capable browser sends image + full multiline bundle.
3. Pairing Share fallback path sends text-only on browsers without file-share.
4. Pasted input accepts deep link, landing URL, raw payload.
5. Add Contact Copy remains compact identity.
6. Add Contact Share uses shared image+text/fallback flow.

## Risks and mitigations

- Risk: message apps ignore file+text combination.
  - Mitigation: explicit fallback chain and bundle preservation.
- Risk: parser/validator divergence reappears.
  - Mitigation: single normalization path used by both.
- Risk: regressions in existing QR cards.
  - Mitigation: backward-compatible `QrShareCard` defaults.
