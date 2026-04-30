# Graph Report - oo  (2026-05-01)

## Corpus Check
- 238 files · ~116,336 words
- Verdict: corpus is large enough that graph structure adds value.

## Summary
- 1783 nodes · 4967 edges · 25 communities detected
- Extraction: 47% EXTRACTED · 53% INFERRED · 0% AMBIGUOUS · INFERRED: 2611 edges (avg confidence: 0.8)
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
- [[_COMMUNITY_Community 23|Community 23]]
- [[_COMMUNITY_Community 24|Community 24]]
- [[_COMMUNITY_Community 34|Community 34]]

## God Nodes (most connected - your core abstractions)
1. `report_nonfatal()` - 114 edges
2. `read()` - 69 edges
3. `store()` - 49 edges
4. `write()` - 43 edges
5. `parse_record_key()` - 42 edges
6. `spawn()` - 40 edges
7. `lock()` - 39 edges
8. `now_epoch_millis()` - 37 edges
9. `load_opt()` - 36 edges
10. `load()` - 30 edges

## Surprising Connections (you probably didn't know these)
- `wait_activity_change()` --calls--> `App()`  [INFERRED]
  native/runtime-nudge-bridge/src/lib.rs → src/app/shell.rs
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
Cohesion: 0.03
Nodes (146): backfill_conversation_archives(), load_archive_chain(), load_archive_messages(), merge_archive_messages(), merge_loaded_archive_messages(), session_stale(), spawn_archive_backfill(), spawn() (+138 more)

### Community 1 - "Community 1"
Cohesion: 0.02
Nodes (118): Account(), clear_pending(), pending_slot_guard(), stage_pending(), take_pending_if(), apply_pending_local_auth(), apply_remembered_session_effect(), AuthOutcome (+110 more)

### Community 2 - "Community 2"
Cohesion: 0.03
Nodes (131): merge_and_hydrate(), pack(), unpack(), delete_all_for_account(), delete_for_account(), load_with_key(), save_for_account(), save_for_account_owned() (+123 more)

### Community 3 - "Community 3"
Cohesion: 0.03
Nodes (87): timeout(), delete_account(), logout(), dismiss_background_error(), ChatList(), ContactFilter, matches_filter(), CoalescedState<K, T> (+79 more)

### Community 4 - "Community 4"
Cohesion: 0.04
Nodes (85): AutomergeSyncError, from_automerge(), compress_blocking(), compress_plain_blocking(), compress_structured_blocking(), compress_structured_with_snapshot_blocking(), compress_with_pool(), decode_framed_payload() (+77 more)

### Community 5 - "Community 5"
Cohesion: 0.04
Nodes (74): spawn_blocking(), encrypt_keypair(), signup(), BackupSection, decode_payload(), decode_str(), encode_payload(), encode_str() (+66 more)

### Community 6 - "Community 6"
Cohesion: 0.04
Nodes (71): AddContact(), dismiss_add_contact(), LatestAttemptController, use_latest_attempt_controller(), consume_pending_action(), DeepLinkAction, DeepLinkOwner, DeepLinkPlugin (+63 more)

### Community 7 - "Community 7"
Cohesion: 0.06
Nodes (60): BackgroundErrorsPanel(), delete_all_for_user(), read(), recover_poison(), bulk_dead_letter_op(), dismiss_all_dead_letters(), dismiss_from_dead_letter(), dismiss_from_dead_letter_inner() (+52 more)

### Community 8 - "Community 8"
Cohesion: 0.04
Nodes (58): AppState, pack_app_state(), unpack_app_state(), generate(), normalize_message_order(), unpack_feed_meta(), unpack_key_ring(), unpack_local_conversation() (+50 more)

### Community 9 - "Community 9"
Cohesion: 0.04
Nodes (68): DeadLetterTimelineRow(), format_scheduled(), PendingTimelineRow(), block_on_winrt(), format_relative_time(), format_relative_time_at(), js_sleep(), sleep_ms() (+60 more)

### Community 10 - "Community 10"
Cohesion: 0.04
Nodes (40): ActivityIcon, ActivitySummary, NetworkIcon, read_activity_summary(), ActivityModal(), ActivityQueueData, ActivityQueueState, ActivityQueueView (+32 more)

### Community 11 - "Community 11"
Cohesion: 0.06
Nodes (44): now_epoch_millis(), add_contact(), add_contact_from_input(), ChatInputError, cancel_contact_queue_work(), canceled_contact_key(), cleanup_local_conversation_state(), clear_contact_work_cancellation() (+36 more)

### Community 12 - "Community 12"
Cohesion: 0.07
Nodes (42): attach_network(), create_config(), ensure_local_api(), get_veilid_api(), veilid_shutdown(), DirtyChangeDispatcher, DispatchJob, enqueue() (+34 more)

### Community 13 - "Community 13"
Cohesion: 0.07
Nodes (49): compress_plain(), archive_page_already_written(), clear_pending_archive_key(), create_archive_record(), load_archive_index(), load_pending_archive_key(), pending_archive_key(), RotationResult (+41 more)

### Community 14 - "Community 14"
Cohesion: 0.06
Nodes (29): enqueue_invite_retry(), UserCtx, AuthenticatedConversationSignal, derive_sender_identity(), handle_app_message(), handle_new_data_signal(), handle_read_up_to_signal(), handle_stop_typing_signal() (+21 more)

### Community 15 - "Community 15"
Cohesion: 0.06
Nodes (30): call_string_no_args(), call_string_with_str_arg(), decode_string_result(), load_activity_plugin(), authenticate(), BiometricPlugin, canCheck(), authenticate() (+22 more)

### Community 16 - "Community 16"
Cohesion: 0.08
Nodes (21): now_epoch_secs(), apply_pin_gate_view_state(), cooldown_remaining(), pending_user_matches(), PinError, PinGate(), PinGateViewState, set_pin_internal_error() (+13 more)

### Community 17 - "Community 17"
Cohesion: 0.1
Nodes (22): BiometricPlugin, SendableBox, NSObject, cancelFromPreview(), canScan(), captureOutput(), decodeQRCode(), finish() (+14 more)

### Community 18 - "Community 18"
Cohesion: 0.27
Nodes (11): hydration_key(), load_failed_hydrations(), retry_failed_hydrations(), store_failed_hydrations(), clear_hydration_status(), HydrationProgress, increment_hydration_completed(), increment_hydration_failed() (+3 more)

### Community 19 - "Community 19"
Cohesion: 0.25
Nodes (8): DeepLinkPlugin, setPendingUrl(), Java_dev_dioxus_main_MainActivity_notifyAppActivityChanged(), Java_dev_dioxus_main_MainActivity_notifyDeepLinkChanged(), notify_activity_changed(), oo_notify_app_activity_changed(), oo_notify_deep_link_changed(), wait_activity_change()

### Community 20 - "Community 20"
Cohesion: 0.22
Nodes (1): MainActivity

### Community 21 - "Community 21"
Cohesion: 0.36
Nodes (5): connectionOptionURLString(), firstURLString(), installHooks(), runtimeClasses(), swizzle()

### Community 23 - "Community 23"
Cohesion: 0.4
Nodes (4): CoalescedEntry, CoalescedJob, CoalescedState, EnqueueResult

### Community 24 - "Community 24"
Cohesion: 0.5
Nodes (3): AuthRoute, OnboardingRoute, Route

### Community 34 - "Community 34"
Cohesion: 1.0
Nodes (1): CoalescedEntry<T>

## Knowledge Gaps
- **125 isolated node(s):** `AppBootstrapState`, `InviteProcessOutcome`, `MemberUpdateTarget`, `MemberRuntimeContext`, `MemberUpdateOutcome` (+120 more)
  These have ≤1 connection - possible missing edges or undocumented components.
- **Thin community `Community 20`** (9 nodes): `MainActivity`, `.cachePendingDeepLink()`, `.initVeilidAndroid()`, `.notifyAppActivityChanged()`, `.notifyDeepLinkChanged()`, `.onCreate()`, `.onNewIntent()`, `.onResume()`, `MainActivity.kt`
  Too small to be a meaningful cluster - may be noise or needs more connections extracted.
- **Thin community `Community 34`** (2 nodes): `CoalescedEntry<T>`, `.default()`
  Too small to be a meaningful cluster - may be noise or needs more connections extracted.

## Suggested Questions
_Questions this graph is uniquely positioned to answer:_

- **Why does `report_nonfatal()` connect `Community 0` to `Community 1`, `Community 2`, `Community 3`, `Community 5`, `Community 6`, `Community 7`, `Community 9`, `Community 10`, `Community 11`, `Community 12`, `Community 13`, `Community 14`, `Community 15`, `Community 18`?**
  _High betweenness centrality (0.110) - this node is a cross-community bridge._
- **Why does `read()` connect `Community 7` to `Community 0`, `Community 1`, `Community 2`, `Community 3`, `Community 4`, `Community 5`, `Community 6`, `Community 8`, `Community 9`, `Community 10`, `Community 12`, `Community 13`, `Community 16`?**
  _High betweenness centrality (0.089) - this node is a cross-community bridge._
- **Why does `App()` connect `Community 0` to `Community 3`, `Community 6`, `Community 7`, `Community 8`, `Community 12`, `Community 19`?**
  _High betweenness centrality (0.049) - this node is a cross-community bridge._
- **Are the 111 inferred relationships involving `report_nonfatal()` (e.g. with `App()` and `use_message_reload_on_meta_change()`) actually correct?**
  _`report_nonfatal()` has 111 INFERRED edges - model-reasoned connections that need verification._
- **Are the 66 inferred relationships involving `read()` (e.g. with `load_binary_samples()` and `App()`) actually correct?**
  _`read()` has 66 INFERRED edges - model-reasoned connections that need verification._
- **Are the 45 inferred relationships involving `store()` (e.g. with `bootstrap_conversation_dht()` and `store_failed_hydrations()`) actually correct?**
  _`store()` has 45 INFERRED edges - model-reasoned connections that need verification._
- **Are the 40 inferred relationships involving `write()` (e.g. with `generate()` and `train_dict()`) actually correct?**
  _`write()` has 40 INFERRED edges - model-reasoned connections that need verification._