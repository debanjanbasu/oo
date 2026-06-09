# Graph Report - oo  (2026-06-09)

## Corpus Check
- 231 files · ~123,318 words
- Verdict: corpus is large enough that graph structure adds value.

## Summary
- 2070 nodes · 5318 edges · 47 communities detected
- Extraction: 51% EXTRACTED · 49% INFERRED · 0% AMBIGUOUS · INFERRED: 2598 edges (avg confidence: 0.8)
- Token cost: 0 input · 0 output

## Community Hubs (Navigation)
- [[_COMMUNITY_Community 0|Community 0]]
- [[_COMMUNITY_Community 1|Community 1]]
- [[_COMMUNITY_Community 2|Community 2]]
- [[_COMMUNITY_Community 3|Community 3]]
- [[_COMMUNITY_Community 4|Community 4]]
- [[_COMMUNITY_Community 5|Community 5]]
- [[_COMMUNITY_Community 6|Community 6]]
- [[_COMMUNITY_Community 7|Community 7]]
- [[_COMMUNITY_Community 8|Community 8]]
- [[_COMMUNITY_Community 9|Community 9]]
- [[_COMMUNITY_Community 10|Community 10]]
- [[_COMMUNITY_Community 11|Community 11]]
- [[_COMMUNITY_Community 12|Community 12]]
- [[_COMMUNITY_Community 13|Community 13]]
- [[_COMMUNITY_Community 14|Community 14]]
- [[_COMMUNITY_Community 15|Community 15]]
- [[_COMMUNITY_Community 16|Community 16]]
- [[_COMMUNITY_Community 17|Community 17]]
- [[_COMMUNITY_Community 18|Community 18]]
- [[_COMMUNITY_Community 19|Community 19]]
- [[_COMMUNITY_Community 20|Community 20]]
- [[_COMMUNITY_Community 21|Community 21]]
- [[_COMMUNITY_Community 22|Community 22]]
- [[_COMMUNITY_Community 23|Community 23]]
- [[_COMMUNITY_Community 24|Community 24]]
- [[_COMMUNITY_Community 25|Community 25]]
- [[_COMMUNITY_Community 26|Community 26]]
- [[_COMMUNITY_Community 27|Community 27]]
- [[_COMMUNITY_Community 28|Community 28]]
- [[_COMMUNITY_Community 29|Community 29]]
- [[_COMMUNITY_Community 30|Community 30]]
- [[_COMMUNITY_Community 31|Community 31]]
- [[_COMMUNITY_Community 32|Community 32]]
- [[_COMMUNITY_Community 33|Community 33]]
- [[_COMMUNITY_Community 35|Community 35]]
- [[_COMMUNITY_Community 36|Community 36]]
- [[_COMMUNITY_Community 37|Community 37]]
- [[_COMMUNITY_Community 38|Community 38]]
- [[_COMMUNITY_Community 39|Community 39]]
- [[_COMMUNITY_Community 48|Community 48]]
- [[_COMMUNITY_Community 74|Community 74]]
- [[_COMMUNITY_Community 75|Community 75]]
- [[_COMMUNITY_Community 76|Community 76]]
- [[_COMMUNITY_Community 77|Community 77]]
- [[_COMMUNITY_Community 78|Community 78]]
- [[_COMMUNITY_Community 79|Community 79]]
- [[_COMMUNITY_Community 80|Community 80]]

## God Nodes (most connected - your core abstractions)
1. `report_nonfatal()` - 112 edges
2. `read()` - 68 edges
3. `store()` - 51 edges
4. `lock()` - 50 edges
5. `write()` - 49 edges
6. `spawn()` - 42 edges
7. `parse_record_key()` - 41 edges
8. `now_epoch_millis()` - 38 edges
9. `load()` - 35 edges
10. `load_opt()` - 33 edges

## Surprising Connections (you probably didn't know these)
- `App()` --calls--> `wait_activity_change()`  [INFERRED]
  src/app/shell.rs → native/runtime-nudge-bridge/src/lib.rs
- `generate()` --calls--> `write()`  [INFERRED]
  build_about.rs → src/compression/codec.rs
- `train_dict()` --calls--> `write()`  [INFERRED]
  build.rs → src/compression/codec.rs
- `load_binary_samples()` --calls--> `read()`  [INFERRED]
  build.rs → src/compression/codec.rs
- `setActiveScanner()` --calls--> `lock()`  [INFERRED]
  native/apple/Sources/QRScannerPlugin.swift → src/compression/codec.rs

## Communities

### Community 0 - "Community 0"
Cohesion: 0.02
Nodes (125): Account(), unpack_app_state(), generate(), needs_forced_resync(), lock(), pack_user(), unpack_feed_meta(), unpack_key_ring() (+117 more)

### Community 1 - "Community 1"
Cohesion: 0.03
Nodes (108): spawn(), report_nonfatal(), spawn_report(), handle_change(), resync_local_conversations(), UserCtx, authenticate_conversation_signal(), handle_app_message() (+100 more)

### Community 2 - "Community 2"
Cohesion: 0.04
Nodes (99): from_automerge(), compress_blocking(), compress_plain_blocking(), compress_structured_blocking(), compress_structured_with_snapshot_blocking(), compress_with_pool(), decode_framed_payload(), decompress_blocking() (+91 more)

### Community 3 - "Community 3"
Cohesion: 0.04
Nodes (89): ActivityStats(), BackgroundErrorsPanel(), spawn_blocking(), apply_pending_local_auth(), apply_remembered_session_effect(), AuthOutcome, build_remembered_session_effect(), check_credentials() (+81 more)

### Community 4 - "Community 4"
Cohesion: 0.04
Nodes (94): AppState, pack_app_state(), delete_for_account(), default_platform_label(), device_id(), device_label(), ensure_device_label(), generate_device_id() (+86 more)

### Community 5 - "Community 5"
Cohesion: 0.06
Nodes (69): delete_all_for_user(), read(), recover_poison(), bulk_dead_letter_op(), dismiss_all_dead_letters(), dismiss_from_dead_letter(), dismiss_from_dead_letter_inner(), resolve_ownership_conflict() (+61 more)

### Community 6 - "Community 6"
Cohesion: 0.03
Nodes (59): LatestAttemptController, use_latest_attempt_controller(), consume_pending_action(), DeepLinkAction, DeepLinkOwner, DeepLinkPlugin, DeepLinkRoute, has_pending_action() (+51 more)

### Community 7 - "Community 7"
Cohesion: 0.04
Nodes (64): call_string_no_args(), call_string_with_str_arg(), decode_string_result(), load_activity_plugin(), block_on_winrt(), authenticate(), BiometricPlugin, canCheck() (+56 more)

### Community 8 - "Community 8"
Cohesion: 0.04
Nodes (56): DeadLetterTimelineRow(), format_scheduled(), PendingTimelineRow(), format_relative_time(), format_relative_time_at(), js_sleep(), now_epoch_millis(), now_epoch_secs() (+48 more)

### Community 9 - "Community 9"
Cohesion: 0.05
Nodes (62): delete_account(), logout(), CodecPools, write(), clear_all_meta_entries(), clear_cache(), active_identity(), active_username() (+54 more)

### Community 10 - "Community 10"
Cohesion: 0.04
Nodes (58): attach_network(), create_config(), ensure_local_api(), get_veilid_api(), veilid_shutdown(), map_bounded(), map_bounded_with_semaphore(), enqueue_invite_retry() (+50 more)

### Community 11 - "Community 11"
Cohesion: 0.05
Nodes (64): reconcile_to_automerge(), bootstrap_conversation_dht(), reconcile(), message_seq_bounds(), archive_page_already_written(), clear_pending_archive_key(), create_archive_record(), estimated_automerge_size() (+56 more)

### Community 12 - "Community 12"
Cohesion: 0.05
Nodes (52): backfill_conversation_archives(), load_archive_chain(), load_archive_messages(), merge_archive_messages(), merge_loaded_archive_messages(), session_stale(), spawn_archive_backfill(), compile_schemas() (+44 more)

### Community 13 - "Community 13"
Cohesion: 0.06
Nodes (39): BackgroundError, dismiss_background_error(), ErrorSeverity, push_background_error(), push_with_severity(), report_nonfatal_with_severity(), dispatch(), complete() (+31 more)

### Community 14 - "Community 14"
Cohesion: 0.06
Nodes (49): AutomergeSyncError, merge_and_hydrate(), cache_get(), cache_put(), cache_remove_all_for_account(), delete_all_for_account(), load(), load_for_account() (+41 more)

### Community 15 - "Community 15"
Cohesion: 0.09
Nodes (33): pack(), unpack(), enqueue_stale_rewrite(), migrate_and_unpack(), MigrationRegistry, rewrite_queue(), RewriteJob, AggregatedPatterns (+25 more)

### Community 16 - "Community 16"
Cohesion: 0.07
Nodes (23): ActivityIcon, ActivitySummary, NetworkIcon, read_activity_summary(), ActivityModal(), ActivityQueueData, ActivityQueueState, ActivityQueueView (+15 more)

### Community 17 - "Community 17"
Cohesion: 0.08
Nodes (36): AddContact(), contact_input_error_message(), dismiss_add_contact(), handle_add_contact_result(), close_modal_dialog(), eval_modal_script(), ModalDialog(), open_modal_dialog() (+28 more)

### Community 18 - "Community 18"
Cohesion: 0.05
Nodes (40): Anti-Patterns, Concurrency Patterns & Safety, `CONV_MANAGER`, Cross-Platform Time, Decision matrix, GlobalSignal Safety, ❌ `Instant::now()` in cross-platform code, Internal/advanced: manual lock acquisition (+32 more)

### Community 19 - "Community 19"
Cohesion: 0.06
Nodes (34): App Pepper (`OO_APP_PEPPER`), Architecture, Archive Records (per-member DFLT chains), Boundary Guardrails, Build Verification, Compression, Contributing, Conversation Records — SMPL (+26 more)

### Community 20 - "Community 20"
Cohesion: 0.11
Nodes (13): clear_collector(), collect_chat(), collect_structured(), flush(), init(), lock_collector(), LruCache, LruCache<K, V> (+5 more)

### Community 21 - "Community 21"
Cohesion: 0.06
Nodes (30): Adding a New Feature with DHT Storage, Child Record Registry Pattern, CompressionDomain, Conversation Records — SMPL Architecture, CrdtModel Trait, Currently Registered Children, Design Principles, DHT Record Architecture (+22 more)

### Community 22 - "Community 22"
Cohesion: 0.1
Nodes (22): BiometricPlugin, SendableBox, NSObject, cancelFromPreview(), canScan(), captureOutput(), decodeQRCode(), finish() (+14 more)

### Community 23 - "Community 23"
Cohesion: 0.07
Nodes (26): 1. Local Save, 2. Enqueue, 3. Notify, 4. Drain Loop, 5. Handler Context Construction, 6. Operation Dispatch, 7. Retry, 8. Dead Letter Queue (DLQ) (+18 more)

### Community 24 - "Community 24"
Cohesion: 0.09
Nodes (21): Blob Framing, Compression Domains, Compression Flow, Compression System Architecture, Constants Reference, Cross-Device Dictionary Sync (`dict_sync.rs`), Decompression Flow, Dictionary Registry (+13 more)

### Community 25 - "Community 25"
Cohesion: 0.16
Nodes (8): debounce_notify(), DirtyChangeDispatcher, DispatchJob, enqueue(), init(), NotifyAction, spawn_supervisor(), CoalescedState<K, T>

### Community 26 - "Community 26"
Cohesion: 0.1
Nodes (19): Architecture, Behavior, Dependency flow, Design Decisions, Field Wrapper Components, Form & Input Standardization, `FormFeedback` Component, Guard Migration (+11 more)

### Community 27 - "Community 27"
Cohesion: 0.12
Nodes (16): Conversation-Scoped Signal Model, Durability reminder, Key Files, Layouts, New data nudges, Peer Signaling Architecture, Read receipts, Receiving (+8 more)

### Community 28 - "Community 28"
Cohesion: 0.12
Nodes (16): Form & Input Standardization — Implementation Plan, Migration Tracking, Rejected Approaches, Task 10: Migrate TOTP (Phase 4), Task 11: Migrate AddContact, Task 12: Migrate Chat Compose, Task 13: Cleanup (Phase 5), Task 1: Create module skeleton (+8 more)

### Community 29 - "Community 29"
Cohesion: 0.15
Nodes (12): Anti-patterns to avoid, DaisyUI (Current Best Practices), Dialogs & Overlays, Guidance, Native CSS & HTML First, Page Text Sizing Convention, Patterns to prefer, Setup (+4 more)

### Community 30 - "Community 30"
Cohesion: 0.15
Nodes (12): Conversation Change Handling, DHT Watch System — Architecture, Direct Peer Signaling Integration, Head-first cold open, Key Files, Lazy archive backfill, Overflow Recovery, Overview (+4 more)

### Community 31 - "Community 31"
Cohesion: 0.22
Nodes (1): MainActivity

### Community 32 - "Community 32"
Cohesion: 0.36
Nodes (5): connectionOptionURLString(), firstURLString(), installHooks(), runtimeClasses(), swizzle()

### Community 33 - "Community 33"
Cohesion: 0.48
Nodes (6): Java_dev_dioxus_main_MainActivity_notifyAppActivityChanged(), Java_dev_dioxus_main_MainActivity_notifyDeepLinkChanged(), notify_activity_changed(), oo_notify_app_activity_changed(), oo_notify_deep_link_changed(), wait_activity_change()

### Community 35 - "Community 35"
Cohesion: 0.53
Nodes (4): render_validated_date(), render_validated_password(), render_validated_pin(), shared_oninput()

### Community 36 - "Community 36"
Cohesion: 0.4
Nodes (4): CoalescedEntry, CoalescedJob, CoalescedState, EnqueueResult

### Community 37 - "Community 37"
Cohesion: 0.5
Nodes (1): DeepLinkPlugin

### Community 38 - "Community 38"
Cohesion: 0.5
Nodes (2): FeedbackKind, FormFeedbackProps

### Community 39 - "Community 39"
Cohesion: 0.5
Nodes (3): AuthRoute, OnboardingRoute, Route

### Community 48 - "Community 48"
Cohesion: 1.0
Nodes (1): CoalescedEntry<T>

### Community 74 - "Community 74"
Cohesion: 1.0
Nodes (1): Compression System

### Community 75 - "Community 75"
Cohesion: 1.0
Nodes (1): Concurrency Patterns

### Community 76 - "Community 76"
Cohesion: 1.0
Nodes (1): DHT Architecture

### Community 77 - "Community 77"
Cohesion: 1.0
Nodes (1): Peer Signaling

### Community 78 - "Community 78"
Cohesion: 1.0
Nodes (1): Sync Pipeline

### Community 79 - "Community 79"
Cohesion: 1.0
Nodes (1): Watch System

### Community 80 - "Community 80"
Cohesion: 1.0
Nodes (1): UI Conventions

## Knowledge Gaps
- **310 isolated node(s):** `AppBootstrapState`, `InviteProcessOutcome`, `MemberUpdateTarget`, `MemberRuntimeContext`, `MemberUpdateOutcome` (+305 more)
  These have ≤1 connection - possible missing edges or undocumented components.
- **Thin community `Community 31`** (9 nodes): `MainActivity`, `.cachePendingDeepLink()`, `.initVeilidAndroid()`, `.notifyAppActivityChanged()`, `.notifyDeepLinkChanged()`, `.onCreate()`, `.onNewIntent()`, `.onResume()`, `MainActivity.kt`
  Too small to be a meaningful cluster - may be noise or needs more connections extracted.
- **Thin community `Community 37`** (4 nodes): `DeepLinkPlugin`, `.pendingUrl()`, `setPendingUrl()`, `DeepLinkPlugin.kt`
  Too small to be a meaningful cluster - may be noise or needs more connections extracted.
- **Thin community `Community 38`** (4 nodes): `FeedbackKind`, `FormFeedback()`, `FormFeedbackProps`, `form_feedback.rs`
  Too small to be a meaningful cluster - may be noise or needs more connections extracted.
- **Thin community `Community 48`** (2 nodes): `CoalescedEntry<T>`, `.default()`
  Too small to be a meaningful cluster - may be noise or needs more connections extracted.
- **Thin community `Community 74`** (1 nodes): `Compression System`
  Too small to be a meaningful cluster - may be noise or needs more connections extracted.
- **Thin community `Community 75`** (1 nodes): `Concurrency Patterns`
  Too small to be a meaningful cluster - may be noise or needs more connections extracted.
- **Thin community `Community 76`** (1 nodes): `DHT Architecture`
  Too small to be a meaningful cluster - may be noise or needs more connections extracted.
- **Thin community `Community 77`** (1 nodes): `Peer Signaling`
  Too small to be a meaningful cluster - may be noise or needs more connections extracted.
- **Thin community `Community 78`** (1 nodes): `Sync Pipeline`
  Too small to be a meaningful cluster - may be noise or needs more connections extracted.
- **Thin community `Community 79`** (1 nodes): `Watch System`
  Too small to be a meaningful cluster - may be noise or needs more connections extracted.
- **Thin community `Community 80`** (1 nodes): `UI Conventions`
  Too small to be a meaningful cluster - may be noise or needs more connections extracted.

## Suggested Questions
_Questions this graph is uniquely positioned to answer:_

- **Why does `report_nonfatal()` connect `Community 1` to `Community 0`, `Community 3`, `Community 4`, `Community 5`, `Community 6`, `Community 7`, `Community 8`, `Community 9`, `Community 10`, `Community 11`, `Community 12`, `Community 13`, `Community 14`, `Community 15`, `Community 17`, `Community 25`?**
  _High betweenness centrality (0.074) - this node is a cross-community bridge._
- **Why does `read()` connect `Community 5` to `Community 0`, `Community 1`, `Community 2`, `Community 3`, `Community 6`, `Community 7`, `Community 8`, `Community 9`, `Community 11`, `Community 12`, `Community 13`, `Community 14`, `Community 15`, `Community 16`, `Community 17`?**
  _High betweenness centrality (0.063) - this node is a cross-community bridge._
- **Why does `lock()` connect `Community 0` to `Community 1`, `Community 2`, `Community 3`, `Community 4`, `Community 5`, `Community 6`, `Community 8`, `Community 9`, `Community 10`, `Community 11`, `Community 13`, `Community 14`, `Community 20`, `Community 22`, `Community 25`?**
  _High betweenness centrality (0.031) - this node is a cross-community bridge._
- **Are the 109 inferred relationships involving `report_nonfatal()` (e.g. with `App()` and `use_message_reload_on_meta_change()`) actually correct?**
  _`report_nonfatal()` has 109 INFERRED edges - model-reasoned connections that need verification._
- **Are the 63 inferred relationships involving `read()` (e.g. with `load_binary_samples()` and `App()`) actually correct?**
  _`read()` has 63 INFERRED edges - model-reasoned connections that need verification._
- **Are the 46 inferred relationships involving `store()` (e.g. with `bootstrap_conversation_dht()` and `store_failed_hydrations()`) actually correct?**
  _`store()` has 46 INFERRED edges - model-reasoned connections that need verification._
- **Are the 46 inferred relationships involving `lock()` (e.g. with `setActiveScanner()` and `bootstrap_app()`) actually correct?**
  _`lock()` has 46 INFERRED edges - model-reasoned connections that need verification._