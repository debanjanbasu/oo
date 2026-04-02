# Findings Closure Ledger

> Baseline: `cargo check` ✅ | `cargo clippy -- -D warnings` ✅ | `dx build --platform desktop` ✅ | 6 pre-existing warnings (duplicates, build script)
> Final: All 14 remediation commits pass check/clippy/build. 98 of 100 findings closed (S26 now fixed), 2 not applicable (M5, S17).

## Critical

| ID | Status | Commit | Notes |
|----|--------|--------|-------|
| C1 | Fixed | d086ee2 | `sync_manager.rs` mem::forget descriptor leak |
| C2 | Fixed | d086ee2 | `veilid_core.rs` open-without-close in watch path |
| C3 | Fixed | aeccb0a | `account.rs` long-lived USER.read() guard |
| C4 | Fixed | aeccb0a | `message.rs` DeliveryState conversion loses read_at |
| C5 | Fixed | aeccb0a | `helpers.rs` native current_path() always empty |
| C6 | Fixed | aeccb0a | `biometric.rs` direct tokio::task::spawn_blocking |
| C7 | Fixed | 928ae1f | `session_crypto.rs` no zeroization of key material |
| C8 | Fixed | 928ae1f | `auth.rs`/`pairing.rs` keypair plaintext not zeroized |
| C9 | Fixed | 928ae1f | `password.rs` drop(old_hash) doesn't zeroize |

## Important

| ID | Status | Commit | Notes |
|----|--------|--------|-------|
| I1 | Fixed | | `main.rs` nav hydration reruns on any USER write — applied across chain |
| I2 | Fixed | | `auth.rs` guard scope in network-status branch — applied across chain |
| I3 | Fixed | 13da9ce | `recompression_manager.rs` pending-ops safety risk |
| I4 | Fixed | 13da9ce | `pending_ops.rs` enqueue TOCTOU dedup race |
| I5 | Fixed | 13da9ce | `table_store.rs` open-table cache race |
| I6 | Fixed | 1d07b5a | `user/auth.rs` remembered-user hydration degradation |
| I7 | Fixed | 1d07b5a | `totp.rs` local add path misses last_updated |
| I8 | Fixed | 1d07b5a | `contact.rs` inconsistent timestamp source |
| I9 | Fixed | 52c7300 | `password_change.rs` fragile string-based error matching |
| I10 | Fixed | 52c7300 | `qr_scanner_overlay.rs` camera stream cleanup |
| I11 | Fixed | 0a65027 | `share.rs` expect_throw in delayed cleanup |
| I12 | Fixed | 0a65027 | `migration.rs` dead-code allow policy violation |
| I13 | Fixed | 0a65027 | `post_register.rs` unreachable!() panic |
| I14 | Fixed | ea53d20 | `veilid_core.rs` silent let _ = on reestablish_watches |
| I15 | Fixed | ea53d20 | `dht_watcher.rs` pull_child silently swallows errors |
| I16 | Fixed | ea53d20 | `compression.rs` dictionary eviction race |
| I17 | Fixed | ea53d20 | `dict_trainer.rs` silent maybe_train() error suppression |
| I18 | Fixed | 47864c6 | `pending_operation.rs` Relaxed fetch_add duplicate IDs |
| I19 | Fixed | 47864c6 | `pending_operation.rs` seed_next_id Relaxed race |
| I20 | Fixed | 5dd5838 | `chat.capnp` ConversationMeta schema drift |
| I21 | Fixed | 5dd5838 | `app_state.rs` unwrap_or_default swallows errors |
| I22 | Fixed | 5dd5838 | `pairing.rs` version/zstd byte collision |

## Optimizations

| ID | Status | Commit | Notes |
|----|--------|--------|-------|
| O1 | Fixed | 18bb7ee | `nav_layout.rs` full-layout rerenders during drag |
| O2 | Fixed | 18bb7ee | `nav_layout.rs` redundant writes when from==to |
| O3 | Fixed | 1d07b5a | `message.rs` O(n) dedup + O(n log n) sort per insert |
| O4 | Fixed | 18bb7ee | `totp.rs` tick resource self-subscription risk |
| O5 | Fixed | 18bb7ee | `dht_sync.rs` repeated allocation in key comparisons |
| O6 | Fixed | 6e6a7b8 | `pattern_extractor.rs` O(n²) emoji byte-offset |
| O7 | Fixed | 6e6a7b8 | `dht_store.rs` double copy in store_unencrypted |
| O8 | Fixed | 6e6a7b8 | `message.rs` generate_id PID syscall per message |
| O9 | Fixed | 6e6a7b8 | `store_trait.rs` merge_by_key full HashMap per merge |
| O10 | Fixed | 6e6a7b8 | `conversation.rs` key() clones String per item |

## Simplification/Compliance

| ID | Status | Commit | Notes |
|----|--------|--------|-------|
| S1 | Fixed | 3416377 | `sync_queue.rs` full crate paths |
| S2 | Fixed | 3416377 | `compression.rs` silent unwrap_or(1) |
| S3 | Fixed | 3416377 | `dict_trainer.rs` non-idiomatic error handling |
| S4 | Fixed | 3416377 | `sample_collector.rs` unused_self allow |
| S5 | Fixed | 3416377 | `sync.rs` redundant TryFrom impl |
| S6 | Fixed | 3416377 | model pack/unpack cast truncation |
| S7 | Fixed | 3416377 | `chat_hooks.rs` simplify boolean |
| S8 | Fixed | 3416377 | `security/mod.rs` static data in signal |
| S9 | Fixed | 3416377 | `login_signup.rs` redundant guard |
| S10 | Fixed | | `nav_layout.rs` duplicated route parser — applied across chain |
| S11 | Fixed | 18bb7ee | `sync_status.rs` read-then-write |
| S12 | Fixed | 13da9ce | `pending_ops.rs` Arc alloc in hot lookup |
| S13 | Fixed | 13da9ce | `veilid_core.rs` silent let _ = on non-fatal |
| S14 | Fixed | bc50b4a | `veilid_core.rs` broken indentation |
| S15 | Fixed | bc50b4a | `dht_watcher.rs` inconsistent indentation |
| S16 | Fixed | bc50b4a | `dht_context.rs` inconsistent indentation |
| S17 | Not Applicable | | `sync_queue.rs` mixed indentation — already correct — no tabs found |
| S18 | Fixed | bc50b4a | `startup.rs` {:?} debug format |
| S19 | Fixed | bc50b4a | `task_orchestrator.rs` silent watch::send |
| S20 | Fixed | bc50b4a | `security/mod.rs` nested crate path |
| S21 | Fixed | bc50b4a | `glitch_text.rs` nested crate path |
| S22 | Fixed | bc50b4a | `activity_modal.rs` oversized text-2xl |
| S23 | Fixed | bc50b4a | `onboarding.rs` nested full paths |
| S24 | Fixed | bc50b4a | `app_state.rs` inline tracing imports |
| S25 | Fixed | bc50b4a | `chat.rs` inline tracing import |
| S26 | Fixed | 41cf0e2 | DHT sync path abstraction — unified pipeline: save local → enqueue → background DHT → DLQ |

## Minor Backlog

| ID | Status | Commit | Notes |
|----|--------|--------|-------|
| M1 | Fixed | 13da9ce | `sync_queue.rs` shadowed now readability |
| M2 | Fixed | 3416377 | `config.rs` macOS env ordering |
| M3 | Fixed | 3416377 | `sample_collector.rs` hand-rolled LRU |
| M4 | Fixed | 3416377 | `training_queue.rs` extra String clones |
| M5 | Not Applicable | | `dht_sync.rs` nav label alloc — to_string() required by Vec<String> model |
| M6 | Fixed | 52c7300 | `pin_gate.rs` repeated username clones |
| M7 | Fixed | 52c7300 | `pin_change.rs` repeated draft.read() |
| M8 | Fixed | 52c7300 | `password_change.rs` repeated draft.read() |
| M9 | Fixed | 52c7300 | `post_register.rs` derived values memo |
| M10 | Fixed | 52c7300 | `activity_modal.rs` signal guards |
| M11 | Fixed | 52c7300 | `activity_bar.rs` signal guards |
| M12 | Fixed | 52c7300 | `chat_list.rs` resource re-run |
| M13 | Fixed | 52c7300 | `qr_share_card.rs` clone pressure |
| M14 | Fixed | 52c7300 | `conversation_view.rs` throttling rerender |
| M15 | Fixed | 52c7300 | `glitch_text.rs` init read semantics |
| M16 | Fixed | 52c7300 | `profile.rs` visual-only signal |
| M17 | Fixed | | `helpers.rs` callback init — applied across chain |
| M18 | Fixed | | `helpers.rs` route persistence clones — applied across chain |
| M19 | Fixed | 0a65027 | `pairing.rs` loose data= detection |
| M20 | Fixed | 0a65027 | `totp.rs` custom percent decode |
| M21 | Fixed | 0a65027 | `hooks.rs` countdown polling |
| M22 | Fixed | 1d07b5a | `pairing.rs` redundant Arc conversion |
| M23 | Fixed | 3416377 | general formatting/style |
| M24 | Fixed | bc50b4a | `pattern_extractor.rs` ZWJ skip loop |
| M25 | Fixed | bc50b4a | `dht_sync.rs` try_join! missing context |
| M26 | Fixed | bc50b4a | `hooks.rs` countdown double-read |
| M27 | Fixed | bc50b4a | `qr.rs` unchecked cast |
| M28 | Fixed | bc50b4a | `totp.rs` unwrap_or defaults |
| M29 | Fixed | 52c7300 | `activity_modal.rs` missing key props |
| M30 | Fixed | 52c7300 | `conversation_view.rs` missing key prop |
| M31 | Fixed | 52c7300 | `chat_list.rs` missing key prop |
| M32 | Fixed | 6e6a7b8 | `message.rs` PID OnceLock cache |
| M33 | Fixed | bc50b4a | `app_state.rs` unwrap_or(u32::MAX) |
