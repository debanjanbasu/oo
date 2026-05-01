# Graph Report - oo  (2026-05-01)

## Corpus Check
- 238 files · ~116,072 words
- Verdict: corpus is large enough that graph structure adds value.

## Summary
- 1790 nodes · 4999 edges · 25 communities detected
- Extraction: 48% EXTRACTED · 52% INFERRED · 0% AMBIGUOUS · INFERRED: 2619 edges (avg confidence: 0.8)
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
4. `parse_record_key()` - 43 edges
5. `write()` - 43 edges
6. `lock()` - 40 edges
7. `spawn()` - 40 edges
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
Cohesion: 0.02
Nodes (115): Account(), pack_user(), pack_contact_list(), delete_all_for_account(), admit_user(), classify_second_factor(), default_platform_label(), device_id() (+107 more)

### Community 1 - "Community 1"
Cohesion: 0.03
Nodes (117): apply_pending_local_auth(), apply_remembered_session_effect(), reconcile_to_automerge(), bootstrap_conversation_dht(), full_conversation_subkeys(), handle_change(), resync_local_conversations(), delete_for_account() (+109 more)

### Community 2 - "Community 2"
Cohesion: 0.03
Nodes (97): now_epoch_millis(), spawn(), add_contact(), add_contact_from_input(), ChatInputError, cancel_contact_queue_work(), canceled_contact_key(), cleanup_local_conversation_state() (+89 more)

### Community 3 - "Community 3"
Cohesion: 0.04
Nodes (93): spawn_blocking(), AuthOutcome, check_credentials(), decrypt_keypair(), do_login(), encrypt_keypair(), hydrate_remembered_user(), LoginResult (+85 more)

### Community 4 - "Community 4"
Cohesion: 0.04
Nodes (92): from_automerge(), compress_blocking(), compress_plain_blocking(), compress_structured_blocking(), compress_structured_with_snapshot_blocking(), compress_with_pool(), decode_framed_payload(), decompress_blocking() (+84 more)

### Community 5 - "Community 5"
Cohesion: 0.04
Nodes (63): delete_account(), logout(), dismiss_background_error(), CoalescedState<K, T>, write(), apply_typing_from_peer(), clear_all_meta_entries(), clear_meta_entry() (+55 more)

### Community 6 - "Community 6"
Cohesion: 0.06
Nodes (64): BackgroundErrorsPanel(), delete_all_for_user(), read(), bulk_dead_letter_op(), dismiss_all_dead_letters(), dismiss_from_dead_letter(), dismiss_from_dead_letter_inner(), resolve_ownership_conflict() (+56 more)

### Community 7 - "Community 7"
Cohesion: 0.04
Nodes (54): AppState, pack_app_state(), unpack_app_state(), generate(), normalize_message_order(), unpack_feed_meta(), unpack_key_ring(), unpack_manifest() (+46 more)

### Community 8 - "Community 8"
Cohesion: 0.04
Nodes (53): clear_pending(), pending_slot_guard(), stage_pending(), take_pending_if(), LatestAttemptController, use_latest_attempt_controller(), build_remembered_session_effect(), clear_pending_local_auth() (+45 more)

### Community 9 - "Community 9"
Cohesion: 0.05
Nodes (51): attach_network(), create_config(), ensure_local_api(), get_veilid_api(), veilid_shutdown(), DirtyChangeDispatcher, DispatchJob, enqueue() (+43 more)

### Community 10 - "Community 10"
Cohesion: 0.04
Nodes (59): backfill_conversation_archives(), load_archive_chain(), load_archive_messages(), merge_archive_messages(), merge_loaded_archive_messages(), session_stale(), spawn_archive_backfill(), compile_schemas() (+51 more)

### Community 11 - "Community 11"
Cohesion: 0.05
Nodes (54): AutomergeSyncError, merge_and_hydrate(), pack(), unpack(), unpack_local_conversation(), enqueue_stale_rewrite(), migrate_and_unpack(), MigrationRegistry (+46 more)

### Community 12 - "Community 12"
Cohesion: 0.04
Nodes (38): ActivityIcon, ActivitySummary, NetworkIcon, read_activity_summary(), ActivityModal(), ActivityQueueData, ActivityQueueState, ActivityQueueView (+30 more)

### Community 13 - "Community 13"
Cohesion: 0.06
Nodes (53): AddContact(), contact_input_error_message(), dismiss_add_contact(), handle_add_contact_result(), consume_pending_action(), DeepLinkAction, DeepLinkOwner, DeepLinkPlugin (+45 more)

### Community 14 - "Community 14"
Cohesion: 0.05
Nodes (42): call_string_no_args(), call_string_with_str_arg(), decode_string_result(), load_activity_plugin(), BiometricPlugin, SendableBox, authenticate(), BiometricPlugin (+34 more)

### Community 15 - "Community 15"
Cohesion: 0.07
Nodes (52): compress_plain(), decompress_plain(), archive_page_already_written(), clear_pending_archive_key(), create_archive_record(), load_archive_index(), load_pending_archive_key(), pending_archive_key() (+44 more)

### Community 16 - "Community 16"
Cohesion: 0.07
Nodes (32): block_on_winrt(), format_relative_time(), format_relative_time_at(), js_sleep(), now_epoch_secs(), sleep_ms(), timeout(), ErrorToast() (+24 more)

### Community 17 - "Community 17"
Cohesion: 0.08
Nodes (35): DeadLetterTimelineRow(), format_scheduled(), PendingTimelineRow(), pack_feed_meta(), pack_key_ring(), pack_local_conversation(), pack_manifest(), pack_message_page_parts() (+27 more)

### Community 18 - "Community 18"
Cohesion: 0.09
Nodes (29): BackgroundError, ErrorSeverity, push_background_error(), push_with_severity(), report_nonfatal(), spawn_report(), authenticate(), authenticate_async() (+21 more)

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
- **124 isolated node(s):** `AppBootstrapState`, `InviteProcessOutcome`, `MemberUpdateTarget`, `MemberRuntimeContext`, `MemberUpdateOutcome` (+119 more)
  These have ≤1 connection - possible missing edges or undocumented components.
- **Thin community `Community 20`** (9 nodes): `MainActivity`, `.cachePendingDeepLink()`, `.initVeilidAndroid()`, `.notifyAppActivityChanged()`, `.notifyDeepLinkChanged()`, `.onCreate()`, `.onNewIntent()`, `.onResume()`, `MainActivity.kt`
  Too small to be a meaningful cluster - may be noise or needs more connections extracted.
- **Thin community `Community 34`** (2 nodes): `CoalescedEntry<T>`, `.default()`
  Too small to be a meaningful cluster - may be noise or needs more connections extracted.

## Suggested Questions
_Questions this graph is uniquely positioned to answer:_

- **Why does `report_nonfatal()` connect `Community 18` to `Community 0`, `Community 1`, `Community 2`, `Community 3`, `Community 4`, `Community 5`, `Community 6`, `Community 7`, `Community 8`, `Community 9`, `Community 10`, `Community 11`, `Community 12`, `Community 13`, `Community 15`, `Community 17`?**
  _High betweenness centrality (0.121) - this node is a cross-community bridge._
- **Why does `read()` connect `Community 6` to `Community 0`, `Community 1`, `Community 2`, `Community 3`, `Community 4`, `Community 5`, `Community 8`, `Community 9`, `Community 10`, `Community 11`, `Community 12`, `Community 13`, `Community 15`, `Community 16`?**
  _High betweenness centrality (0.081) - this node is a cross-community bridge._
- **Why does `App()` connect `Community 1` to `Community 0`, `Community 2`, `Community 5`, `Community 6`, `Community 7`, `Community 8`, `Community 9`, `Community 13`, `Community 18`, `Community 19`?**
  _High betweenness centrality (0.052) - this node is a cross-community bridge._
- **Are the 111 inferred relationships involving `report_nonfatal()` (e.g. with `App()` and `use_message_reload_on_meta_change()`) actually correct?**
  _`report_nonfatal()` has 111 INFERRED edges - model-reasoned connections that need verification._
- **Are the 66 inferred relationships involving `read()` (e.g. with `load_binary_samples()` and `App()`) actually correct?**
  _`read()` has 66 INFERRED edges - model-reasoned connections that need verification._
- **Are the 45 inferred relationships involving `store()` (e.g. with `bootstrap_conversation_dht()` and `store_failed_hydrations()`) actually correct?**
  _`store()` has 45 INFERRED edges - model-reasoned connections that need verification._
- **Are the 42 inferred relationships involving `parse_record_key()` (e.g. with `send_invite_ack_for_ctx()` and `process_invite()`) actually correct?**
  _`parse_record_key()` has 42 INFERRED edges - model-reasoned connections that need verification._