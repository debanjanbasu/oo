# Findings Closure Ledger

> Baseline: `cargo check` ✅ | `cargo clippy -- -D warnings` ✅ | 6 pre-existing warnings (duplicates, build script)

## Critical

| ID | Status | Commit | Notes |
|----|--------|--------|-------|
| C1 | Open | | `sync_manager.rs` mem::forget descriptor leak |
| C2 | Open | | `veilid_core.rs` open-without-close in watch path |
| C3 | Open | | `account.rs` long-lived USER.read() guard |
| C4 | Open | | `message.rs` DeliveryState conversion loses read_at |
| C5 | Open | | `helpers.rs` native current_path() always empty |
| C6 | Open | | `biometric.rs` direct tokio::task::spawn_blocking |
| C7 | Open | | `session_crypto.rs` no zeroization of key material |
| C8 | Open | | `auth.rs`/`pairing.rs` keypair plaintext not zeroized |
| C9 | Open | | `password.rs` drop(old_hash) doesn't zeroize |

## Important

| ID | Status | Commit | Notes |
|----|--------|--------|-------|
| I1 | Open | | `main.rs` nav hydration reruns on any USER write |
| I2 | Open | | `auth.rs` guard scope in network-status branch |
| I3 | Open | | `recompression_manager.rs` pending-ops safety risk |
| I4 | Open | | `pending_ops.rs` enqueue TOCTOU dedup race |
| I5 | Open | | `table_store.rs` open-table cache race |
| I6 | Open | | `user/auth.rs` remembered-user hydration degradation |
| I7 | Open | | `totp.rs` local add path misses last_updated |
| I8 | Open | | `contact.rs` inconsistent timestamp source |
| I9 | Open | | `password_change.rs` fragile string-based error matching |
| I10 | Open | | `qr_scanner_overlay.rs` camera stream cleanup |
| I11 | Open | | `share.rs` expect_throw in delayed cleanup |
| I12 | Open | | `migration.rs` dead-code allow policy violation |
| I13 | Open | | `post_register.rs` unreachable!() panic |
| I14 | Open | | `veilid_core.rs` silent let _ = on reestablish_watches |
| I15 | Open | | `dht_watcher.rs` pull_child silently swallows errors |
| I16 | Open | | `compression.rs` dictionary eviction race |
| I17 | Open | | `dict_trainer.rs` silent maybe_train() error suppression |
| I18 | Open | | `pending_operation.rs` Relaxed fetch_add duplicate IDs |
| I19 | Open | | `pending_operation.rs` seed_next_id Relaxed race |
| I20 | Open | | `chat.capnp` ConversationMeta schema drift |
| I21 | Open | | `app_state.rs` unwrap_or_default swallows errors |
| I22 | Open | | `pairing.rs` version/zstd byte collision |

## Optimizations

| ID | Status | Commit | Notes |
|----|--------|--------|-------|
| O1 | Open | | `nav_layout.rs` full-layout rerenders during drag |
| O2 | Open | | `nav_layout.rs` redundant writes when from==to |
| O3 | Open | | `message.rs` O(n) dedup + O(n log n) sort per insert |
| O4 | Open | | `totp.rs` tick resource self-subscription risk |
| O5 | Open | | `dht_sync.rs` repeated allocation in key comparisons |
| O6 | Open | | `pattern_extractor.rs` O(n²) emoji byte-offset |
| O7 | Open | | `dht_store.rs` double copy in store_unencrypted |
| O8 | Open | | `message.rs` generate_id PID syscall per message |
| O9 | Open | | `store_trait.rs` merge_by_key full HashMap per merge |
| O10 | Open | | `conversation.rs` key() clones String per item |

## Simplification/Compliance

| ID | Status | Commit | Notes |
|----|--------|--------|-------|
| S1 | Open | | `sync_queue.rs` full crate paths |
| S2 | Open | | `compression.rs` silent unwrap_or(1) |
| S3 | Open | | `dict_trainer.rs` non-idiomatic error handling |
| S4 | Open | | `sample_collector.rs` unused_self allow |
| S5 | Open | | `sync.rs` redundant TryFrom impl |
| S6 | Open | | model pack/unpack cast truncation |
| S7 | Open | | `chat_hooks.rs` simplify boolean |
| S8 | Open | | `security/mod.rs` static data in signal |
| S9 | Open | | `login_signup.rs` redundant guard |
| S10 | Open | | `nav_layout.rs` duplicated route parser |
| S11 | Open | | `sync_status.rs` read-then-write |
| S12 | Open | | `pending_ops.rs` Arc alloc in hot lookup |
| S13 | Open | | `veilid_core.rs` silent let _ = on non-fatal |
| S14 | Open | | `veilid_core.rs` broken indentation |
| S15 | Open | | `dht_watcher.rs` inconsistent indentation |
| S16 | Open | | `dht_context.rs` inconsistent indentation |
| S17 | Open | | `sync_queue.rs` mixed indentation |
| S18 | Open | | `startup.rs` {:?} debug format |
| S19 | Open | | `task_orchestrator.rs` silent watch::send |
| S20 | Open | | `security/mod.rs` nested crate path |
| S21 | Open | | `glitch_text.rs` nested crate path |
| S22 | Open | | `activity_modal.rs` oversized text-2xl |
| S23 | Open | | `onboarding.rs` nested full paths |
| S24 | Open | | `app_state.rs` inline tracing imports |
| S25 | Open | | `chat.rs` inline tracing import |
| S26 | Open | | DHT sync path proliferation |

## Minor Backlog

| ID | Status | Commit | Notes |
|----|--------|--------|-------|
| M1 | Open | | `sync_queue.rs` shadowed now readability |
| M2 | Open | | `config.rs` macOS env ordering |
| M3 | Open | | `sample_collector.rs` hand-rolled LRU |
| M4 | Open | | `training_queue.rs` extra String clones |
| M5 | Open | | `dht_sync.rs` nav label alloc |
| M6 | Open | | `pin_gate.rs` repeated username clones |
| M7 | Open | | `pin_change.rs` repeated draft.read() |
| M8 | Open | | `password_change.rs` repeated draft.read() |
| M9 | Open | | `post_register.rs` derived values memo |
| M10 | Open | | `activity_modal.rs` signal guards |
| M11 | Open | | `activity_bar.rs` signal guards |
| M12 | Open | | `chat_list.rs` resource re-run |
| M13 | Open | | `qr_share_card.rs` clone pressure |
| M14 | Open | | `conversation_view.rs` throttling rerender |
| M15 | Open | | `glitch_text.rs` init read semantics |
| M16 | Open | | `profile.rs` visual-only signal |
| M17 | Open | | `helpers.rs` callback init |
| M18 | Open | | `helpers.rs` route persistence clones |
| M19 | Open | | `pairing.rs` loose data= detection |
| M20 | Open | | `totp.rs` custom percent decode |
| M21 | Open | | `hooks.rs` countdown polling |
| M22 | Open | | `pairing.rs` redundant Arc conversion |
| M23 | Open | | general formatting/style |
| M24 | Open | | `pattern_extractor.rs` ZWJ skip loop |
| M25 | Open | | `dht_sync.rs` try_join! missing context |
| M26 | Open | | `hooks.rs` countdown double-read |
| M27 | Open | | `qr.rs` unchecked cast |
| M28 | Open | | `totp.rs` unwrap_or defaults |
| M29 | Open | | `activity_modal.rs` missing key props |
| M30 | Open | | `conversation_view.rs` missing key prop |
| M31 | Open | | `chat_list.rs` missing key prop |
| M32 | Open | | `message.rs` PID OnceLock cache |
| M33 | Open | | `app_state.rs` unwrap_or(u32::MAX) |
