# Bug Audit Remediation Plan (2026-04-12)

## Goal

Track all findings from the April 2026 codebase audit, prioritize by risk, and define concrete fix + verification work.

## Audit Inputs

- `cargo check`
- `cargo clippy --all-targets --all-features -- -D warnings`
- `cargo test --all-targets --all-features`
- Static scans (error swallowing, lock/await, decode fallbacks, signal/runtime boundaries)
- Parallel sub-audits (concurrency, data integrity, security/privacy)

## Priority Levels

- `P0` critical/high: data loss, auth bypass, spoofing, runtime panic risk
- `P1` medium: integrity drift, silent drops, reliability regressions
- `P2` low/maintenance: hardening and forward-compatibility

## Greenfield Policy

- Project is greenfield for this wave: fixes may change schemas/protocols without backward-compat migration tracks.

## Findings and Plan

### P0-01 Local user data wipe on incompatible/corrupt user blob

- Evidence: `src/user/mod.rs:104`, `src/user/mod.rs:105`, `src/user/mod.rs:111`
- Risk: local account data can be deleted if previewed schema version is invalid/high.
- Plan:
  - Replace immediate deletion with quarantine flow (`move bad blob -> quarantine table`, keep data).
  - Require explicit recovery path before any destructive cleanup.
  - Emit structured background error with recovery instructions.
- Verify:
  - Corrupt version field in fixture; confirm no delete calls occur.
  - Confirm app surfaces recovery UX and preserves original bytes.

### P0-02 Unauthenticated inbound peer signals mutate state

- Evidence: `src/chat/signal/dispatch.rs:94`, `src/chat/signal/dispatch.rs:100`, `src/chat/signal/dispatch.rs:127`, `src/chat/signal/dispatch.rs:141`
- Risk: forged typing/read/invite/new-data signals can be injected by route holder.
- Plan:
  - Bind incoming `source_key`/sender identity to conversation roster membership.
  - Reject and log untrusted signal senders before any state mutation.
  - Add per-conversation auth gate helper used by all `PeerSignal` arms.
- Verify:
  - Simulate spoofed sender; assert no UI/meta mutation and no invite processing.
  - Valid sender still updates typing/read/new-data paths.

### P0-03 Route blob published unencrypted

- Evidence: `src/chat/signal/routes.rs:123`, `src/chat/signal/routes.rs:139`, `src/chat/signal/routes.rs:144`
- Risk: route harvest increases unsolicited/forged app-message surface.
- Plan:
  - Encrypt route payload at rest in identity subkey 8.
  - Add access policy check for route load path.
  - Rotate existing route records on migration.
- Verify:
  - Stored payload unreadable without key.
  - Peer route resolution still works for authorized peers.

### P0-04 Sender spoofing inside conversation feed payload

- Evidence: `src/chat/watcher.rs:85`, `src/chat/watcher.rs:90`, `src/chat/watcher.rs:150`, `src/chat/watcher.rs:156`
- Risk: member can write feed page with forged `sender_username`; UI attribution can be wrong.
- Plan:
  - Derive sender identity from member subkey/roster, not message payload string.
  - Store canonical sender identity key in local merged message model.
  - Treat payload `sender_username` as display hint only after validation.
- Verify:
  - Inject mismatched payload sender and subkey owner; confirm canonical sender wins.

### P0-05 GlobalSignal mutation from Tokio `JoinSet` tasks

- Evidence: `src/chat/record/hydration.rs:272`, `src/chat/record/hydration.rs:289`, `src/chat/record/hydration.rs:307`, `src/storage/background_errors.rs:59`
- Risk: signal access outside Dioxus runtime can panic or behave inconsistently.
- Plan:
  - Replace Tokio `JoinSet` task writes with Dioxus-safe reporting bridge.
  - Buffer worker errors and flush via `helpers::spawn` on runtime thread.
  - Add lint/check pattern to block direct signal writes in Tokio tasks.
- Verify:
  - Hydration failure path no longer touches `GlobalSignal` from Tokio task.
  - Stress hydration failures; no runtime panics.

### P0-06 Watch/unwatch race can desync local manager vs remote watch state

- Evidence: `src/chat/manager.rs:94`, `src/chat/manager.rs:100`, `src/chat/manager.rs:112`, `src/chat/manager.rs:124`, `src/chat/manager.rs:130`
- Risk: leaked/stranded watches or missed renew/cancel behavior.
- Plan:
  - Introduce per-key watch state machine (`opening/open/closing/closed`).
  - Make `unwatch` cancel/await opening transition before finalize.
  - Ensure watch registration occurs only after successful `open_and_watch`.
- Verify:
  - Rapid watch/unwatch churn test: no leaked remote watches, manager state accurate.

### P0-07 Invite signal path auto-processes without explicit user consent gate

- Evidence: `src/chat/signal/dispatch.rs:141`, `src/chat/signal/dispatch.rs:152`, `src/chat/invite.rs:87`, `src/chat/invite.rs:138`
- Risk: unsolicited invites can create local state/noise.
- Plan:
  - Convert auto-accept into pending invite queue.
  - Add explicit accept/reject UX and rate limiting.
  - Keep existing cryptographic checks in `resolve_invite_secret`, but gate persistence.
- Verify:
  - Incoming invite appears pending; no conversation/contact persists until accept.

### P0-08 Multi-device same-identity sends can collide message sequence and drop data

- Evidence: `src/chat/message_send_flow.rs:411`, `src/chat/message_send_flow.rs:429`, `src/chat/watcher.rs:151`, `src/chat/watcher.rs:156`
- Risk: when the same account is active on multiple devices, both devices can emit the same `(sender_username, seq)` pair for different messages; merge dedup treats one as duplicate and drops content.
- Plan:
  - Introduce a stable per-message ID and dedupe on that ID instead of `(sender_username, seq)`.
  - Recompute sender-local sequence from merged history (or authoritative feed metadata) before assigning `next_seq`.
  - Add a collision repair path for legacy pages that already contain duplicate seq values.
- Verify:
  - Two devices logged into the same identity send simultaneously; both messages persist and hydrate on all peers.
  - Repeated reconnect/retry cycles do not drop or duplicate messages.

### P0-09 New-device pairing can overwrite an existing local account on username collision

- Evidence: `src/user/pairing.rs:45`, `src/user/pairing.rs:182`, `src/user/store.rs:31`, `src/user/store.rs:39`
- Risk: pairing stores users keyed by username; a different identity with the same username can overwrite local data without explicit confirmation.
- Plan:
  - Add preflight collision checks in `new_device_login` (username -> existing local user -> compare identity/account).
  - Block implicit overwrite; require an explicit replace/switch flow that preserves the previous local row until confirmed.
  - Emit actionable UI + background error when collision is detected.
- Verify:
  - Existing local user with same username but different identity is not overwritten automatically.
  - Pairing still succeeds for same-identity re-logins.

## P1 Integrity and Reliability

### P1-01 Route cache lock held across awaits

- Evidence: `src/chat/signal/routes.rs:49`, `src/chat/signal/routes.rs:51`, `src/chat/signal/routes.rs:71`, `src/chat/signal/routes.rs:73`, `src/chat/signal/routes.rs:81`, `src/chat/signal/routes.rs:82`
- Risk: avoidable lock contention and lock-order deadlock risk under load.
- Plan:
  - Remove entry under lock, drop guard, then run async API calls.
  - Apply same pattern to local route release + cache clear.
- Verify:
  - Concurrency stress: no lock stalls, identical behavior.

### P1-02 Concurrent route import/replacement race

- Evidence: `src/chat/signal/routes.rs:103`, `src/chat/signal/routes.rs:107`, `src/chat/signal/routes.rs:114`, `src/chat/signal/routes.rs:117`, `src/chat/signal/routes.rs:179`
- Risk: one task returns route id another task just released; transient delivery failures.
- Plan:
  - Serialize per-identity route refresh or use compare-and-swap entry generation tokens.
  - Retry send once on import/release race signal.
- Verify:
  - Parallel sends after cache miss no longer churn/fail transiently.

### P1-03 Failed hydration tracker silently clears on UTF-8 decode error

- Evidence: `src/chat/record/hydration.rs:352`, `src/chat/record/hydration.rs:364`
- Risk: failed conversation keys can be dropped from retry list.
- Plan:
  - Replace `unwrap_or_default` with explicit decode error path.
  - Preserve raw bytes and emit nonfatal error without erasing state.
- Verify:
  - Corrupt tracker payload retains recoverability and reports error.

### P1-04 Feed metadata archive key decode is lossy

- Evidence: `src/chat/storage/codec.rs:158`, `src/chat/storage/codec.rs:164`
- Risk: invalid archive key decodes to empty string, orphaning archive chain.
- Plan:
  - Fail decode on invalid UTF-8 for required fields.
  - Add schema-level validation for non-empty archive key when archive pages exist.
- Verify:
  - Corrupt archive key triggers controlled error and recovery path, not silent detach.

### P1-05 PendingOperation decode masks corrupted identifiers

- Evidence: `src/models/pending_operation.rs:274`, `src/models/pending_operation.rs:291`, `src/models/pending_operation.rs:298`
- Risk: corrupted model/identity/target values become defaults and change queue semantics.
- Plan:
  - Replace lossy defaults with typed decode errors.
  - Route bad rows to quarantine/dead-letter with metadata.
- Verify:
  - Corrupt pending-op record is isolated and visible, never silently rewritten.

### P1-06 Pending-op index rebuild can skip malformed rows and retain ghost dead-letter IDs

- Evidence: `src/sync/pending_ops/mod.rs:72`, `src/sync/pending_ops/mod.rs:84`, `src/sync/pending_ops/mod.rs:111`, `src/sync/pending_ops/mod.rs:392`
- Risk: index/store divergence, unreachable rows, dead-letter count drift.
- Plan:
  - Track malformed keys explicitly and clean or quarantine them.
  - Validate dead-letter IDs against row existence during rebuild.
- Verify:
  - Rebuild produces zero ghost IDs under malformed-fixture scenarios.

### P1-07 Hydration silently drops malformed remote pages

- Evidence: `src/chat/watcher.rs:129`, `src/chat/watcher.rs:130`
- Risk: missing messages without visibility.
- Plan:
  - Report decode failures via background error + per-conversation marker.
  - Add targeted re-fetch/backfill attempt.
- Verify:
  - Corrupt page yields visible error and retry path.

### P1-08 AppState decode is partially lossy

- Evidence: `src/models/app_state.rs:99`, `src/models/app_state.rs:100`, `src/models/app_state.rs:106`
- Risk: malformed labels/route become silently dropped/defaulted.
- Plan:
  - Validate all required fields; fail-fast on malformed persisted state.
  - Keep compatibility path explicit (versioned migration) instead of silent drop.
- Verify:
  - Corrupt app-state fixture returns controlled error and fallback policy.

### P1-09 Snapshot load path masks storage read errors

- Evidence: `src/storage/snapshots.rs:305` (error suppression path), `src/storage/snapshots.rs:110`, `src/storage/snapshots.rs:118`
- Risk: snapshot list appears empty on I/O errors, hiding real failures.
- Plan:
  - Distinguish `not found` vs `read failure` and report failure.
  - Keep parser strict and telemetry-rich for index corruption.
- Verify:
  - Inject load error; UI shows error state, not empty-success state.

### P1-10 PIN attempt counter update is non-atomic

- Evidence: `src/user/password.rs:143`, `src/user/password.rs:170`, `src/user/store.rs:131`, `src/user/store.rs:145`
- Risk: concurrent failed attempts can undercount lockout threshold.
- Plan:
  - Protect verify-and-increment with per-user lock/transaction.
  - Use saturating update in one critical section.
- Verify:
  - Parallel wrong PIN attempts produce monotonic, correct count.

### P1-11 Deep-link contact payload decode has no size cap

- Evidence: `src/chat/chat_helpers.rs:62`, `src/chat/chat_helpers.rs:64`, `src/chat/chat_helpers.rs:66`
- Risk: oversized payload may cause memory/CPU pressure.
- Plan:
  - Enforce strict max input length pre-decode and max decoded payload bytes.
  - Reject over-limit payload with inline validation error.
- Verify:
  - Oversized deep link rejected quickly without large allocation.

### P1-12 Deep-link add-contact action auto-executes on nav load

- Evidence: `src/router/nav_layout.rs:312`, `src/router/nav_layout.rs:313`, `src/router/nav_layout.rs:317`, `src/platform/deep_link.rs:166`
- Risk: implicit side effects from external launch links.
- Plan:
  - Route to confirmation screen before mutating contacts.
  - Keep one-time token semantics to prevent replay.
- Verify:
  - App receives link and prompts user; no mutation before confirm.

### P1-13 Native settings modal controller is a no-op

- Evidence: `src/components/settings/modal.rs:39`, `src/components/settings/modal.rs:47`, `src/components/settings/account.rs:193`, `src/components/settings/account.rs:205`
- Risk: non-WASM targets cannot open the delete confirmation modal, leaving a critical account-management path inaccessible.
- Plan:
  - Implement a non-WASM modal open/close path (signal-driven or renderer-compatible dialog bridge) instead of no-op callbacks.
  - Keep `use_modal_controller` API stable so existing settings pages do not fork by platform.
  - Add a regression check to prevent silent no-op modal controllers.
- Verify:
  - On desktop/mobile/web, tapping "Delete Account" opens the modal.
  - Cancel and confirm both close the modal reliably.

### P1-14 QR image upload path is webp-only and decode failures are silent

- Evidence: `src/components/shared/qr_acquire_buttons.rs:41`, `src/components/shared/qr_acquire_buttons.rs:49`, `src/components/shared/qr_acquire_buttons.rs:52`
- Risk: common QR images (PNG/JPEG) fail without feedback, degrading pairing/contact/TOTP onboarding success rates.
- Plan:
  - Expand file accept policy to include common image formats (`image/*` or explicit PNG/JPEG/WebP).
  - Add an error callback from `QrAcquireButtons` for read/decode failures.
  - Surface inline errors in all callers (`pairing`, `add_contact`, `totp`).
- Verify:
  - PNG/JPEG/WebP QR imports succeed.
  - Invalid/non-QR image shows an inline actionable error.

### P1-15 Pairing scan error signal is never set

- Evidence: `src/components/auth/pairing.rs:197`, `src/components/auth/pairing.rs:229`, `src/components/auth/pairing.rs:292`
- Risk: pairing failures from scan/upload/camera-denied scenarios provide no user-visible explanation.
- Plan:
  - Wire scanner/upload error events into `scan_error`.
  - Distinguish cancel/permission/decode failure messages.
  - Clear scan errors only on explicit user correction or successful parse.
- Verify:
  - Camera denied and invalid image flows show inline error text.
  - Valid scan clears prior error and proceeds normally.

### P1-16 Conversation composer clears draft before durable send succeeds

- Evidence: `src/components/features/chat/conversation_view.rs:32`, `src/components/features/chat/conversation_view.rs:37`, `src/chat/message_send_flow.rs:390`, `src/chat/message_send_flow.rs:446`
- Risk: on local save/enqueue failure, user loses typed message content and must retype.
- Plan:
  - Delay clearing `input_text` until durable local save succeeds, or restore the draft on send failure.
  - Keep existing inline `send_error` while preserving retry ergonomics.
  - Ensure no duplicate message sends when retrying.
- Verify:
  - Inject local save failure; draft text remains available for retry.
  - Successful send still clears input once.

### P1-17 Manual snapshot creation silently no-ops on load failures

- Evidence: `src/components/settings/snapshots.rs:116`, `src/components/settings/snapshots.rs:121`, `src/components/settings/snapshots.rs:130`, `src/components/settings/snapshots.rs:140`
- Risk: "Create Backup Now" can fail invisibly, misleading users into thinking a backup exists.
- Plan:
  - Replace early `return` branches with explicit user-visible failure state.
  - Add in-flight state for the backup action to prevent ambiguous repeated clicks.
  - Keep telemetry via `report_nonfatal` with user-safe messaging.
- Verify:
  - Simulated local load failure shows inline error and no false success.
  - Success path still reloads snapshot list.

### P1-18 PIN gate verifies on every keystroke after minimum length

- Evidence: `src/components/auth/pin_gate.rs:44`, `src/components/auth/pin_gate.rs:46`, `src/components/auth/pin_gate.rs:57`
- Risk: repeated verification attempts can be triggered during a single entry/edit sequence, increasing lockout risk and unnecessary compute.
- Plan:
  - Move verification to explicit submit/Enter or debounce with in-flight gating and generation checks.
  - Ensure at most one authoritative verify attempt per deliberate submission.
  - Keep lockout UX tied to persisted counter semantics.
- Verify:
  - Typing/editing sequences do not increment attempts multiple times without explicit submit.
  - Lockout thresholds still enforce correctly.

### P1-19 PIN change form bubbles predictable failures to boundary path

- Evidence: `src/components/settings/security/pin_change.rs:122`, `src/components/settings/security/pin_change.rs:139`
- Risk: expected failures (verification/update issues) can escape inline UX handling and degrade form continuity.
- Plan:
  - Map expected errors to `FormState::Error` with explicit inline messages.
  - Reserve boundary propagation for unexpected invariants only.
  - Keep actionable error copy distinct for wrong PIN vs transient failure.
- Verify:
  - Wrong PIN and update-failure paths remain inline in-form.
  - No ErrorBoundary escalation for expected validation/operation failures.

### P1-20 Pair deep link does not auto-route in anonymous auth flow

- Evidence: `src/main.rs:104`, `src/main.rs:194`, `src/components/auth/pairing.rs:202`, `src/router/nav_layout.rs:319`
- Risk: users opening `oo://pair?...` can land on login screen without clear path to pending pairing action.
- Plan:
  - Add anonymous-route deep-link dispatcher that redirects to `/pair` when `has_pair_action()` is true.
  - Preserve one-time consume semantics (`take_pair_action`) to avoid action replay.
  - Show explicit pending-pairing notice if redirect cannot occur.
- Verify:
  - Cold-start via pair deep link opens pairing screen directly.
  - Pending pair action is consumed once and not replayed on refresh.

### P1-21 New-device pairing forces remembered login without user consent

- Evidence: `src/components/auth/pairing/flow.rs:150`, `src/user/pairing.rs:171`, `src/user/pairing.rs:183`
- Risk: paired devices always persist remember-me credentials, including shared or temporary devices.
- Plan:
  - Thread an explicit remember-me choice through pair UI and `pair_device` flow.
  - Default to safer non-persistent mode when device trust is unknown.
  - Keep post-pairing UX explicit about persistence state.
- Verify:
  - Pairing with remember-me off does not store password hash / last-active persistence beyond session.
  - Pairing with remember-me on keeps current behavior.

### P1-22 Manual paste of shared invite text is brittle (pair/contact)

- Evidence: `src/platform/share_urls.rs:59`, `src/platform/share_urls.rs:85`, `src/user/pairing_crypto.rs:226`, `src/chat/chat_helpers.rs:37`
- Risk: users copying full multi-line share text from chat/email can fail parsing despite valid embedded link/code.
- Plan:
  - Add robust extractor that finds first valid deep link / compact identity / payload token inside arbitrary text blocks.
  - Reuse extractor in both pairing and add-contact parsing paths.
  - Return precise inline errors only when no valid token is found.
- Verify:
  - Pasting full shared message (title + link + PIN line) succeeds.
  - Legacy direct payload/link inputs still succeed.

### P1-23 Contact dedup checks username while storage key is DHT key

- Evidence: `src/chat/chat_helpers.rs:123`, `src/chat/chat_helpers.rs:128`, `src/chat/chat_helpers.rs:136`, `src/chat/models/contact.rs:67`
- Risk: same DHT identity with different username casing/alias can bypass pre-check and still enqueue redundant provisional conversation work.
- Plan:
  - Add explicit pre-check by normalized DHT key in `add_contact_from_input` before `add_contact` and bootstrap enqueue.
  - Return `ContactExists` on either username or DHT-key collision.
  - Add telemetry for collision type (username vs key) for diagnostics.
- Verify:
  - Re-adding same DHT key with different username returns `ContactExists` and does not enqueue bootstrap.

### P1-24 Pairing admits user before hydration completeness is visible

- Evidence: `src/user/pairing.rs:194`, `src/user/pairing.rs:201`, `src/user/pairing.rs:95`, `src/user/pairing.rs:135`
- Risk: immediately after pairing, app can appear "empty" (contacts/chats missing) until background hydration finishes, causing false data-loss perception.
- Plan:
  - Add hydration progress state surfaced in UI after pair admission.
  - Show partial-data banner with retry affordance while background pulls run.
  - Keep Activity timeline integration but add first-class post-pairing status.
- Verify:
  - Fresh paired device shows explicit "syncing history" state until hydration completes.
  - Failures are visible with retry action, not silent background-only logs.

### P1-25 Pairing payload validator has no max-size guard and weak paste normalization

- Evidence: `src/user/validation.rs:97`, `src/user/validation.rs:106`, `src/user/pairing_crypto.rs:226`, `src/user/pairing_crypto.rs:236`
- Risk: oversized or whitespace-wrapped payloads can trigger expensive decode attempts and reject otherwise valid copied content.
- Plan:
  - Enforce `config::pairing::MAX_BASE64_PAYLOAD_LEN` in `validate_pairing_payload` before decode.
  - Normalize pasted input (`trim`, extract first valid token) before validation/decrypt paths.
  - Keep strict typed errors for truly invalid payloads.
- Verify:
  - Very large payload is rejected immediately with inline validation error.
  - Payload with leading/trailing whitespace still parses and pairs.

### P1-26 Add-contact parser does not validate username invariants

- Evidence: `src/chat/chat_helpers.rs:37`, `src/chat/chat_helpers.rs:91`, `src/chat/chat_helpers.rs:93`
- Risk: malformed or oversized usernames from pasted/QR data can be persisted locally and degrade UI/state integrity.
- Plan:
  - Validate parsed usernames against shared username rules before persistence.
  - Add explicit length cap for full contact input prior to parsing/decoding.
  - Return targeted inline errors for invalid username format.
- Verify:
  - Invalid usernames are rejected before contact write/bootstrap enqueue.
  - Valid existing formats still pass unchanged.

### P1-27 Retention change flow can overwrite AppState with defaults on load failure

- Evidence: `src/components/settings/snapshots.rs:55`, `src/components/settings/snapshots.rs:57`, `src/components/settings/snapshots.rs:58`
- Risk: transient `AppState` load errors during retention update can silently reset nav order/theme/route fields.
- Plan:
  - Remove `unwrap_or_default` fallback for persisted-state update path.
  - On load failure, surface user-visible error and abort destructive overwrite.
  - Update only `retention_policy` via safe mutation helper, not full-struct rewrite from fallback defaults.
- Verify:
  - Simulated load failure does not rewrite AppState.
  - Successful retention change preserves existing nav/theme/route values.

### P1-28 Route persistence fallback can reset retention policy unexpectedly

- Evidence: `src/router/helpers.rs:36`, `src/router/helpers.rs:39`, `src/router/helpers.rs:44`
- Risk: route/nav persistence under `AppState` load failure can write default retention policy, diverging from user setting.
- Plan:
  - Distinguish load-failure from missing-state; avoid default retention overwrite on error.
  - Preserve last-known retention unless load succeeds or explicit migration sets default.
  - Add nonfatal + UI-visible warning path for repeated AppState load failures.
- Verify:
  - Forced load error while navigating does not alter retention policy.
  - Normal route persistence keeps retention unchanged.

### P1-29 Authenticated deep-link add-contact failure is not user-visible

- Evidence: `src/router/nav_layout.rs:313`, `src/router/nav_layout.rs:315`, `src/router/nav_layout.rs:317`
- Risk: contact links can fail silently from the user perspective (background log only), causing trust and retry issues.
- Plan:
  - Surface inline/toast feedback when deep-link contact import fails.
  - Route to add-contact confirmation screen with prefilled payload on failure/retry.
  - Preserve nonfatal telemetry for diagnostics.
- Verify:
  - Invalid deep link shows immediate user-facing error.
  - Valid deep link still auto-routes to chat.

### P1-30 Profile DOB update applies optimistic local mutation before durable save

- Evidence: `src/components/settings/profile.rs:88`, `src/components/settings/profile.rs:91`, `src/components/settings/profile.rs:95`
- Risk: UI can report updated DOB and navigate away even when persistence fails, leaving hidden state drift.
- Plan:
  - Commit UI/session mutation only after `user::update_dob` succeeds, or rollback on failure.
  - Keep user on page with inline error when update fails.
  - Add in-flight guard to prevent duplicate submissions.
- Verify:
  - Simulated update failure keeps old DOB visible and shows actionable error.
  - Successful update persists and navigates once.

### P1-31 TOTP URI validation is overly permissive for non-TOTP/malformed params

- Evidence: `src/helpers/totp.rs:67`, `src/helpers/totp.rs:95`, `src/helpers/totp.rs:103`, `src/helpers/validation/totp.rs:16`
- Risk: HOTP or malformed otpauth URIs can be accepted with silent defaults, yielding wrong codes and account lockouts.
- Plan:
  - Require `otpauth://totp/...` explicitly in parser.
  - Reject invalid `digits`/`period`/`algorithm` instead of silently defaulting.
  - Keep full validation strict and return precise user-facing errors.
- Verify:
  - HOTP/malformed parameter URIs are rejected with clear inline errors.
  - Valid mainstream TOTP URIs still import correctly.

### P1-32 Pairing/manual-share placeholders omit accepted formats and constraints

- Evidence: `src/components/auth/pairing.rs:275`, `src/components/auth/pairing.rs:299`, `src/components/features/chat/add_contact.rs:95`, `src/components/features/chat/add_contact.rs:115`
- Risk: users paste full shared text/deep links and get avoidable parse errors because field guidance is too narrow/ambiguous.
- Plan:
  - Update placeholders/hints to enumerate accepted formats (deep link, compact identity, raw payload) with short examples.
  - Keep hint text aligned with actual parser behavior and normalization rules.
  - Add failure copy that suggests exact corrective action per format.
- Verify:
  - First-attempt success rate improves for manual paste flows in pairing/add-contact.
  - Invalid input errors reference specific expected formats.

### P1-33 Security form hints under-specify real password policy and PIN semantics

- Evidence: `src/components/settings/security/password_change.rs:77`, `src/components/settings/security/password_change.rs:102`, `src/components/auth/pin_gate.rs:150`, `src/components/settings/security/pin_change.rs:54`
- Risk: users see generic "Required" or incomplete rule hints and submit values that fail server-side validation.
- Plan:
  - Replace generic hints with exact shared validation rules (length, required character classes, PIN digit-only requirement).
  - Distinguish login PIN, pairing PIN, and account password in helper copy.
  - Ensure hint text and regex/validator logic stay synchronized via shared constants/messages.
- Verify:
  - No mismatch between displayed requirements and validation outcomes.
  - Reduced validation retries in password/PIN change forms.

### P1-34 Onboarding/profile DOB hints are generic and can mislead age/date constraints

- Evidence: `src/components/overlays/post_register/steps.rs:70`, `src/components/settings/profile.rs:66`, `src/user/validation.rs:71`
- Risk: "Required" hints omit age and date constraints, causing avoidable re-entry/error loops.
- Plan:
  - Show constraint-aware hints (not future date, supported age range) before submit.
  - Keep inline error copy consistent between onboarding and settings profile screens.
  - Clarify confirmation checkbox purpose when DOB input is invalid/disabled.
- Verify:
  - Invalid DOB attempts drop with clearer pre-submit guidance.
  - Onboarding and profile screens show matching DOB rules.

### P1-35 TOTP input hint does not warn about strict URI requirements and unsupported variants

- Evidence: `src/components/features/totp.rs:122`, `src/components/features/totp.rs:143`, `src/helpers/totp.rs:67`, `src/helpers/totp.rs:95`
- Risk: users paste non-standard otpauth strings and cannot infer why parsing fails or why generated codes are wrong.
- Plan:
  - Add explicit helper text for expected `otpauth://totp/...` format and required secret param.
  - Surface parser-specific guidance when algorithm/digits/period are invalid or unsupported.
  - Keep success path concise while making error states actionable.
- Verify:
  - Malformed URI failures provide targeted fix guidance.
  - Standard app-exported TOTP URIs remain one-step import.

### P1-36 Error copy does not consistently distinguish local-only backup scope and restore capability

- Evidence: `src/components/settings/account.rs:79`, `src/components/settings/snapshots.rs:161`, `src/components/settings/snapshots.rs:222`
- Risk: users infer unsupported behavior (cross-device restore/time-travel) from optimistic labels and generic hints.
- Plan:
  - Align labels/hints with implemented capabilities (local snapshot archive, current restore availability).
  - Add concise disclosure near input/actions where expectation mismatch is highest.
  - Reconcile settings copy with README terminology.
- Verify:
  - User-facing copy no longer implies unavailable restore/sync capabilities.
  - Support confusion incidents drop for backup/restore expectations.

### P1-37 Single route slot per identity breaks concurrent multi-device realtime delivery

- Evidence: `src/chat/signal/routes.rs:124`, `src/chat/signal/routes.rs:139`, `src/chat/signal/routes.rs:156`
- Risk: identity subkey 8 stores only one active route blob; whichever device publishes last receives direct `app_message` signals, while other active devices miss realtime typing/read/invite nudges.
- Plan:
  - Replace single-route storage with a per-device route registry (multiple active routes + freshness timestamp).
  - Update route resolution/send path to fan out to fresh routes with bounded failures.
  - Keep route expiry/garbage collection to prevent stale-route buildup.
- Verify:
  - Two devices logged into the same account both receive realtime peer signals.
  - Route rotation on one device does not break realtime delivery on the other.

### P1-38 Read receipts trust unbounded wall-clock timestamps

- Evidence: `src/chat/message_send_flow.rs:301`, `src/chat/signal/dispatch.rs:119`, `src/chat/signal/dispatch.rs:121`
- Risk: skewed sender clocks or skewed message timestamps can move `read_up_to` far into the future, causing persistent false "read" state.
- Plan:
  - Move read progress to monotonic message sequence/message-id acknowledgments instead of wall-clock timestamps.
  - Add a compatibility clamp for legacy timestamp-based receipts (`now + skew_window`).
  - Provide a repair path for already-tainted future read markers.
- Verify:
  - Inject +24h timestamp skew and confirm read state remains bounded/recoverable.
  - Normal read receipts remain monotonic and accurate.

### P1-39 Conversation invite delivery is one-shot and non-durable

- Evidence: `src/chat/chat_helpers.rs:258`, `src/chat/chat_helpers.rs:265`, `src/chat/signal/routes.rs:180`, `src/chat/signal/routes.rs:202`
- Risk: if invite target has no route/offline at send time, the invite signal is dropped with no durable retry path; inviter sees active state while invitee may never discover the conversation.
- Plan:
  - Persist outbound invites as retryable pending operations (or a durable DHT inbox) until acknowledged.
  - Track invite ack/expiry and expose pending-invite state in UI.
  - Keep `app_message` invite delivery as fast-path optimization, not the only transport.
- Verify:
  - Invite sent while peer is offline is delivered after reconnect.
  - Retries are idempotent and do not create duplicate conversations/contacts.

### P1-40 Missing durable app-level DeviceId model blocks deterministic multi-device routing

- Evidence: `src/user/model.rs:74`, `src/user/sync_models.rs:137`, `src/chat/signal/routes.rs:63`, `src/user/store.rs:328`
- Risk: app cannot reliably distinguish same-user devices across reconnects/restarts, making route fanout, device revocation, and future group/pool targeting fragile.
- Plan:
  - Add persistent app-level `DeviceId` (generated once per install, stored locally).
  - Add identity-linked device registry record (`device_id -> metadata`) for active route, node IDs, last-seen, trust/group tags.
  - Thread `device_id` through signal envelopes and realtime route resolution.
- Verify:
  - Same install keeps same `device_id` across restarts.
  - Two devices on same account get distinct IDs and both can be targeted for realtime delivery.

### P1-41 Veilid route/network updates are ignored, leaving stale route intelligence

- Evidence: `src/veilid/core/updates.rs:44`, `src/veilid/core/updates.rs:53`
- Risk: app misses dead-route and network topology changes, so route caches/registries stay stale longer and multi-device delivery degrades under churn.
- Plan:
  - Handle `VeilidUpdate::RouteChange` to evict dead local/remote routes immediately.
  - Handle `VeilidUpdate::Network` to refresh local node-id telemetry used by device registry.
  - Surface route churn counters in activity diagnostics.
- Verify:
  - Simulated dead-route update removes stale route before next send attempt.
  - Network update refreshes stored local node-id set.

### P1-42 Pairing payload/admission path lacks device metadata for trust and pool assignment

- Evidence: `src/user/pairing_crypto.rs:72`, `src/user/pairing_crypto.rs:83`, `src/components/auth/pairing/flow.rs:150`
- Risk: newly paired devices are indistinguishable at admission time; users cannot assign device label/group/trust intent, making later policy enforcement and device management inconsistent.
- Plan:
  - Extend pairing payload/schema to carry device metadata intent (label, optional pool/group, trust level).
  - Persist metadata into the device registry during `new_device_login` admission.
  - Add pairing UI fields for label/group selection on new-device join.
- Verify:
  - Pair flow captures/persists device metadata in first admission.
  - Device-targeting/group policy can filter routes by assigned metadata.

## P2 Maintenance and Hardening

### P2-01 Global watch generation token is process-wide

- Evidence: `src/chat/watch_lifecycle.rs:11`, `src/chat/watch_lifecycle.rs:18`, `src/chat/watch_lifecycle.rs:30`
- Risk: one component teardown can cancel another component's in-flight watch setup.
- Plan:
  - Move generation token to per-key or per-hook instance token.
  - Scope cancellation to same watched key.
- Verify:
  - Multi-view navigation does not cancel unrelated watch setup.

### P2-02 Future incompatibility in transitive dependency `block v0.1.6`

- Evidence: `cargo report future-incompatibilities --id 1` (`block v0.1.6`, uninhabited static warning)
- Risk: future Rust upgrade can fail builds.
- Plan:
  - Track upstream fix and pin patched version via `[patch]` if needed.
  - Add CI note/check before toolchain bumps.
- Verify:
  - Future-incompat report clean on target toolchain.

### P2-03 Snapshot list renders Preview action without behavior

- Evidence: `src/components/settings/snapshots.rs:234`, `src/components/settings/snapshots.rs:236`
- Risk: dead control creates UX confusion and false expectations around backup inspectability.
- Plan:
  - Implement preview behavior (modal/details) or remove the action until implemented.
  - If deferred, render disabled affordance with explicit "coming soon" hint.
- Verify:
  - Preview control either performs a real preview or is not interactive.

### P2-04 Add-contact share QR generation failure is silently hidden

- Evidence: `src/components/features/chat/add_contact.rs:48`
- Risk: users can lose the "share my contact" path with no explanation.
- Plan:
  - Capture QR generation errors in a local signal and display fallback guidance.
  - Preserve manual add flow while making failure visible.
- Verify:
  - Forced QR generation failure yields explicit inline error.
  - Manual input flow remains functional.

### P2-05 Snapshot restore path is missing end-to-end implementation

- Evidence: `src/components/settings/snapshots.rs:234`, `src/storage/snapshots.rs:212`, `src/storage/snapshots.rs:218`
- Risk: backup UI promises preview/restore, but neither preview action nor restore API exists; recovery expectations are unmet.
- Plan:
  - Add snapshot read-by-timestamp API and typed restore operations per model.
  - Wire preview/restore actions in UI with confirmation + merge semantics.
  - Align UI copy with real capability during rollout.
- Verify:
  - User can preview a selected snapshot and restore additive data from it.
  - Restore operation updates local state and enqueues sync correctly.

### P2-06 Snapshot backups are local-only with no explicit cross-device disclosure

- Evidence: `src/storage/snapshots.rs:22`, `src/storage/snapshots.rs:223`, `src/components/settings/snapshots.rs:160`
- Risk: users may assume backups created on one device are available on another paired device.
- Plan:
  - Add explicit UI copy: snapshots are local to this device unless exported.
  - Optionally add export/import flow or DHT-backed backup sync as separate feature track.
  - Document scope in README/account help text.
- Verify:
  - Settings page clearly states backup scope before user action.
  - Support/testing confirms reduced confusion for cross-device restore expectations.

### P2-07 Typing indicator identity uses transient transport NodeId

- Evidence: `src/chat/signal/dispatch.rs:56`, `src/chat/signal/dispatch.rs:95`, `src/chat/signal/dispatch.rs:29`, `src/chat/signal/dispatch.rs:39`
- Risk: reconnects/route changes can alter transport node identity, leaving stale typing entries that stop-typing cannot reliably clear.
- Plan:
  - Resolve typing identity to stable roster member identity key after sender authentication.
  - Treat transport node ID as metadata only, not typing-state key.
  - Add stale-entry cleanup when sender mapping changes.
- Verify:
  - Route rotation during active typing does not leave stuck typing indicators.
  - Multi-device typing from the same user remains coherent.

## Regression Considerations

Fixes that risk degrading UX or performance. Each must use the recommended mitigation, not the naïve approach.

### UX Regression Risks

| Fix | Risk | Recommended approach |
|-----|------|---------------------|
| **P0-07** Invite → pending queue | Users miss invites; happy-path adds a mandatory extra tap. If the pending queue is buried, invites pile up invisibly. | Add a badge/notification on the Chat tab for pending invites. Auto-accept invites from contacts already in the roster — only gate invites from unknown senders. |
| **P0-09** Pairing collision → block/confirm | Returning users re-pairing the same identity hit a new confirmation gate on every re-pair. | Only block when the existing local identity differs (different DHT key). Same-identity re-pair should proceed without interruption. |
| **P1-18** PIN gate → explicit submit | Current auto-verify on keystroke is frictionless. Adding a submit button adds a step to every single login. | **Do not add a submit button.** Instead, debounce verification (300ms after last keystroke) with a generation guard to prevent duplicate calls. Keeps the instant-feel UX while eliminating spurious verification attempts. |
| **P1-12** Deep-link add-contact → confirmation | Adds friction to what is currently a seamless one-tap flow from external links. | Show a 2-second toast with "Added X" + undo affordance, rather than a blocking confirmation dialog. Reserve the confirmation screen for error/retry cases only. |
| **P1-39** Durable invite retry | Pending-invite retries could spam the peer with repeated `app_message` nudges on every reconnect. | Use exponential backoff on retries (1 min → 5 min → 30 min → 2 hr cap). Mark invite as delivered-pending-ack after first success to stop retrying the signal (DHT inbox remains as fallback). |

### Performance Regression Risks

| Fix | Risk | Recommended approach |
|-----|------|---------------------|
| **P0-03** Encrypt route blob (subkey 8) | Adds AEAD encrypt/decrypt on every route publish and peer route resolution. Resolution is on the hot path (every message send checks route cache). | Only decrypt on cache miss (already cached for 5 min). Encrypt cost is amortized since routes publish only on attach/reconnect. Negligible in practice. |
| **P0-05** Buffer hydration errors via channel | Adds allocation and indirection for every `report_nonfatal` from JoinSet tasks. | Error-path only; normal operations are unaffected. Use a small bounded channel (capacity 32). |
| **P0-08** Per-message UUID for dedup | Adds a UUID generation per message send and increases storage per message by 16 bytes. Merge dedup changes from `(sender, seq)` hash-set to UUID set — same asymptotic cost but larger key size. | UUID v7 generation is ~50ns. Storage increase is negligible vs. message content. Use `u128` not `String` to avoid allocation. No practical regression. |
| **P1-37** Multi-device route fan-out | Route resolution now reads a list of routes and sends to each; N× the `app_message` calls per signal (N = active device count, typically 1–3). | Fan-out is bounded by active device count (realistically ≤ 3). Each `app_message` is already fire-and-forget. Add a fast-fail with 500ms timeout per route to avoid blocking on stale routes. |
| **P1-38** Sequence-based read receipts | Migrating from timestamp-based to sequence-based read progress requires a compatibility shim that checks both formats during the transition window. | Keep the timestamp comparison as a fallback for 2 release cycles, then remove. The extra branch is negligible (one integer compare). |

### Performance-Positive Fixes (no regression risk)

These fixes are safe to implement without mitigation:

- **P0-01** (quarantine vs delete) — replaces a delete with a move; same I/O cost.
- **P0-02** (auth gate on dispatch) — one `HashSet` lookup per incoming signal; fast-reject path.
- **P0-04** (derive sender from subkey) — replaces string comparison with index lookup; faster.
- **P1-01** (route cache lock → drop before await) — reduces lock contention; net improvement.
- **P1-03..P1-05** (strict decode) — fail-fast is faster than silent fallback + default construction.
- **P1-27/P1-28** (no `unwrap_or_default`) — removes unnecessary default construction on error path.
- **P1-32..P1-36** (UX copy fixes) — zero runtime cost.
- **P2-01** (per-key watch generation token) — `HashMap` lookup replaces global atomic; conversation count is small (dozens). Negligible.
- **P2-07** (stable typing identity) — replaces transport `NodeId` lookup with roster identity key lookup; same-cost different key. No regression.

## Execution Order

## Device Identity Workstream (Local-First / Unreliable Network)

This workstream is required to fully resolve `P0-08`, `P1-37`, `P1-39`, `P1-40`, `P1-41`, `P1-42`, and `P2-07`.

### Phase 1 — Identity + Registry Foundations

- Add durable app-level `DeviceId` (generated once per install, persisted locally) in `src/user/store.rs`.
- Add `DeviceRegistry` CRDT model (`feature_id = "devices"`) with per-device metadata: label, trust, groups/pools, active route blob, route timestamp, node IDs, last_seen.
- Register sync handler for device registry in `src/sync/init.rs` and enqueue/update helpers in `src/user/ctx.rs`.

### Phase 2 — Pairing + Session Admission

- Extend pairing flow (`src/components/auth/pairing/flow.rs`, `src/user/pairing_crypto.rs`, `src/user/pairing.rs`) to capture device label/group/trust intent and persist on first admission.
- Enforce username-collision safety from `P0-09` before writing local user rows.
- Ensure session admission publishes/refreshes device presence atomically with route publish.

### Phase 3 — Multi-Route Realtime Delivery

- Replace single subkey-8 route assumption with per-device route registry fanout (`src/chat/signal/routes.rs`).
- Send path: target all fresh routes for recipient identity, bounded by timeout/backoff per route.
- Receive path: keep sender transport data as telemetry only; resolve stable sender device/member identity before mutating typing/read state.

### Phase 4 — Durable Control Plane

- Add durable invite outbox + ack semantics (`src/chat/chat_helpers.rs`, `src/chat/invite.rs`, sync queue ops).
- Add signal envelope metadata: `message_id`, `sender_device_id`, `sent_at` (`src/chat/signal/wire.rs`, `src/chat/signal/dispatch.rs`).
- Move read receipts to monotonic message-id/sequence semantics (timestamp as fallback only if needed for same-wave rollout).

### Phase 5 — Offline Churn Hardening

- Handle Veilid `RouteChange` + `Network` updates in `src/veilid/core/updates.rs` for immediate stale-route eviction and node-id refresh.
- Add stale device-route pruning, lease expiry, reconnect heartbeats, and exponential retry for degraded links.
- Ensure queue/retry logic remains idempotent under flapping mobile networks (5G/Wi-Fi/ISP churn).

### Phase 6 — UX, Ops, Docs

- Add device management UI: list devices, last seen, route health, revoke device, assign group/pool.
- Surface route fanout failures and durable invite retry state in Activity surfaces.
- Update docs in same PRs: `README.md` (DHT map, global state index, signaling), `AGENTS.md`, `docs/dht-architecture.md`, `docs/peer-signaling.md`, `docs/sync-pipeline.md`.

1. `Wave A (P0)`: P0-01 .. P0-09
2. `Wave B (P1 reliability/integrity + UX)`: P1-01 .. P1-42
3. `Wave C (P2 hardening)`: P2-01 .. P2-07

## Completion Criteria

- Each finding has: fix PR, verification evidence, and no doc drift.
- Fixes flagged in **Regression Considerations** must use the recommended mitigation approach — not the naïve alternative.
- Re-run:
  - `cargo check`
  - `cargo clippy --all-targets --all-features -- -D warnings`
  - `cargo test --all-targets --all-features`
- Update impacted docs in same PR (`README.md`, `AGENTS.md`, and relevant `docs/*.md`).

## Merged Wave 2 Findings (from `docs/bug-audit-plan-wave2.md`)

These findings are now tracked in this canonical plan. Keep `W2-*` IDs for history/search.

### W2-P0

- `W2-P0-01` Reactive auto-login can race signup.
- `W2-P0-02` `clear_session` does not cancel/epoch-gate in-flight sync.
- `W2-P0-03` Password change may leave keypair/remembered hash stale.

### W2-P1

- `W2-P1-01` Conversation view mirrors `send_error` and can lag/flicker.
- `W2-P1-02` `StopTyping` not sent on conversation exit.
- `W2-P1-03` Typing timeout memo can stay stale without a clock tick.
- `W2-P1-04` Chat list loading strategy can mask partial failures.
- `W2-P1-05` Account page can flash blank during logout transition.
- `W2-P1-06` Logout does not coordinate with sync drain completion.
- `W2-P1-07` Delete-account flow does not close identity DHT record.
- `W2-P1-08` Runtime deep links can be missed after startup consume.
- `W2-P1-09` Error toast has no auto-dismiss/stacking policy.
- `W2-P1-10` Guest theme updates can fail to persist.
- `W2-P1-11` Biometric toggle UI can desync on persistence failure.
- `W2-P1-12` Login auto-check can rerun after successful admission.
- `W2-P1-13` Onboarding completion can double-submit.
- `W2-P1-14` Veilid update channel can drop events on backpressure.
- `W2-P1-15` Contact retry lacks progress/feedback UX.
- `W2-P1-16` `flex-col-reverse` message list can break mobile keyboard scroll.
- `W2-P1-17` Add-contact QR success does not auto-submit validated payload.
- `W2-P1-18` Notifications row is non-functional placeholder.
- `W2-P1-19` "Time Travel" label overstates current backup capability.
- `W2-P1-20` Pairing flow hardcodes `remember_me: true`.
- `W2-P1-21` Startup hydration screen lacks timeout/retry UX.
- `W2-P1-22` Chat list key strategy compounds sender-spoof risk.
- `W2-P1-23` `use_countdown` requires WASM-safe time source verification.
- `W2-P1-24` No unified durable app-level device identity model.
- `W2-P1-25` Pairing does not collect device metadata for routing policy.
- `W2-P1-26` Route/network Veilid updates not consumed for route hygiene.

### W2-P2

- `W2-P2-01` `BACKGROUND_ERRORS` growth/retention hardening.
- `W2-P2-02` Dock drag state can stick on `touchcancel`.
- `W2-P2-03` Route persistence missing change detection/debounce.
- `W2-P2-04` New message scroll behavior lacks explicit policy.
- `W2-P2-05` Offline compose/send lacks explicit delivery hint.
- `W2-P2-06` Login remember-me default/disclosure hardening.
- `W2-P2-07` DOB confirmation checkbox disable-state hardening.

## Merged Execution Checklist (from `docs/superpowers/plans/2026-04-12-device-identity-local-first-routing.md`)

Use this as the implementation track for device identity + unreliable-network reliability.

1. Add `DeviceRegistry` schema/model.
2. Add stable local `DeviceId` generation/persistence.
3. Register sync handler for `DeviceRegistry`.
4. Extend pairing payload/UI for device metadata capture.
5. Publish local route via per-device registry (not single slot).
6. Implement bounded multi-device route fanout.
7. Add signal envelope metadata (`message_id`, `sender_device_id`, `sent_at`).
8. Move read-progress semantics to monotonic id/sequence.
9. Add durable invite outbox + ack state.
10. Consume Veilid `RouteChange`/`Network` updates.
11. Add device management UI (label/group/revoke).
12. Add activity diagnostics for route/invite degradation.
13. Sync architecture docs (`README.md`, `AGENTS.md`, `docs/*.md`).
14. Run full verification gate + manual unreliable-network scenarios.
