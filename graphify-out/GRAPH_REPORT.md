# Graph Report - oo  (2026-04-27)

## Corpus Check
- 237 files · ~112,412 words
- Verdict: corpus is large enough that graph structure adds value.

## Summary
- 1747 nodes · 4725 edges · 28 communities detected
- Extraction: 49% EXTRACTED · 51% INFERRED · 0% AMBIGUOUS · INFERRED: 2420 edges (avg confidence: 0.8)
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
- [[_COMMUNITY_Community 26|Community 26]]
- [[_COMMUNITY_Community 27|Community 27]]
- [[_COMMUNITY_Community 37|Community 37]]

## God Nodes (most connected - your core abstractions)
1. `report_nonfatal()` - 102 edges
2. `read()` - 65 edges
3. `store()` - 46 edges
4. `parse_record_key()` - 42 edges
5. `write()` - 42 edges
6. `lock()` - 39 edges
7. `load_opt()` - 36 edges
8. `now_epoch_millis()` - 36 edges
9. `spawn()` - 36 edges
10. `Indexes` - 29 edges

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
Nodes (128): spawn(), BackgroundError, dismiss_background_error(), ErrorSeverity, push_background_error(), push_with_severity(), report_nonfatal(), spawn_report() (+120 more)

### Community 1 - "Community 1"
Cohesion: 0.03
Nodes (81): Account(), apply_pending_local_auth(), apply_remembered_session_effect(), pack_user(), unpack_user(), classify_second_factor(), message_seq_bounds(), split_for_rotation() (+73 more)

### Community 2 - "Community 2"
Cohesion: 0.04
Nodes (89): compress_blocking(), compress_plain_blocking(), compress_structured_blocking(), compress_structured_with_snapshot_blocking(), compress_with_pool(), decode_framed_payload(), decompress_blocking(), decompress_plain_payload_blocking() (+81 more)

### Community 3 - "Community 3"
Cohesion: 0.04
Nodes (92): hydrate_remembered_user(), touch_last_active(), AutomergeSyncError, from_automerge(), merge_and_hydrate(), reconcile_to_automerge(), bootstrap_conversation_dht(), delete_all_for_account() (+84 more)

### Community 4 - "Community 4"
Cohesion: 0.05
Nodes (69): BackgroundErrorsPanel(), cancel_contact_queue_work(), delete_all_for_user(), read(), bulk_dead_letter_op(), dismiss_all_dead_letters(), dismiss_from_dead_letter(), dismiss_from_dead_letter_inner() (+61 more)

### Community 5 - "Community 5"
Cohesion: 0.04
Nodes (69): now_epoch_millis(), add_contact(), add_contact_from_input(), ChatInputError, canceled_contact_key(), cleanup_local_conversation_state(), clear_contact_work_cancellation(), contact_ready_for_bootstrap() (+61 more)

### Community 6 - "Community 6"
Cohesion: 0.04
Nodes (77): clear_pending(), pending_slot_guard(), stage_pending(), take_pending_if(), create_config(), get_veilid_api(), spawn_blocking(), AuthOutcome (+69 more)

### Community 7 - "Community 7"
Cohesion: 0.04
Nodes (65): AddContact(), dismiss_add_contact(), LatestAttemptController, use_latest_attempt_controller(), consume_pending_action(), DeepLinkAction, DeepLinkOwner, DeepLinkPlugin (+57 more)

### Community 8 - "Community 8"
Cohesion: 0.04
Nodes (51): veilid_shutdown(), DirtyChangeDispatcher, DispatchJob, enqueue(), init(), needs_forced_resync(), spawn_supervisor(), CoalescedState<K, T> (+43 more)

### Community 9 - "Community 9"
Cohesion: 0.04
Nodes (51): AppState, pack_app_state(), unpack_app_state(), generate(), normalize_message_order(), unpack_feed_meta(), unpack_key_ring(), unpack_local_conversation() (+43 more)

### Community 10 - "Community 10"
Cohesion: 0.05
Nodes (39): DeadLetterTimelineRow(), format_scheduled(), PendingTimelineRow(), block_on_winrt(), format_relative_time(), format_relative_time_at(), js_sleep(), now_epoch_secs() (+31 more)

### Community 11 - "Community 11"
Cohesion: 0.06
Nodes (49): delete_account(), logout(), CodecPools, ContextPool, write(), clear_all_meta_entries(), active_identity(), active_username() (+41 more)

### Community 12 - "Community 12"
Cohesion: 0.07
Nodes (42): pack(), unpack(), enqueue_stale_rewrite(), migrate_and_unpack(), MigrationRegistry, rewrite_queue(), RewriteJob, AggregatedPatterns (+34 more)

### Community 13 - "Community 13"
Cohesion: 0.07
Nodes (52): compress_plain(), decompress_plain(), archive_page_already_written(), clear_pending_archive_key(), create_archive_record(), load_archive_index(), load_pending_archive_key(), pending_archive_key() (+44 more)

### Community 14 - "Community 14"
Cohesion: 0.06
Nodes (40): call_string_no_args(), call_string_with_str_arg(), decode_string_result(), load_activity_plugin(), authenticate(), BiometricPlugin, canCheck(), DeepLinkPlugin (+32 more)

### Community 15 - "Community 15"
Cohesion: 0.08
Nodes (27): report_nonfatal_with_severity(), CtxRequirement, dispatch(), HandlerEntry, init_registry(), OpExecCtx, collect_child_handlers(), collect_conv_handlers() (+19 more)

### Community 16 - "Community 16"
Cohesion: 0.09
Nodes (32): backfill_conversation_archives(), load_archive_chain(), load_archive_messages(), merge_archive_messages(), merge_loaded_archive_messages(), session_stale(), spawn_archive_backfill(), compile_schemas() (+24 more)

### Community 17 - "Community 17"
Cohesion: 0.11
Nodes (13): clear_collector(), collect_chat(), collect_structured(), flush(), init(), lock_collector(), LruCache, LruCache<K, V> (+5 more)

### Community 18 - "Community 18"
Cohesion: 0.08
Nodes (15): ActivityIcon, ActivitySummary, NetworkIcon, read_activity_summary(), ActivityModal(), ActivityQueueData, ActivityQueueState, ActivityQueueView (+7 more)

### Community 19 - "Community 19"
Cohesion: 0.12
Nodes (20): signal_all_peers(), prepare_outbound_signal(), prepare_outbound_signal_for_sender(), prepare_signal_bytes(), send_prepared_signal(), send_signal(), send_signal_as(), from_bytes() (+12 more)

### Community 20 - "Community 20"
Cohesion: 0.1
Nodes (22): BiometricPlugin, SendableBox, NSObject, cancelFromPreview(), canScan(), captureOutput(), decodeQRCode(), finish() (+14 more)

### Community 21 - "Community 21"
Cohesion: 0.09
Nodes (16): ConversationKeyRing, ConversationKind, ConversationManifest, ConversationRoster, ConvSubkey, KeyRingEntry, MemberEntry, MemberRole (+8 more)

### Community 22 - "Community 22"
Cohesion: 0.12
Nodes (16): authenticate(), authenticate_async(), authenticate_sync(), BiometricPlugin, can_check(), canCheck(), plugin_authenticate(), plugin_can_check() (+8 more)

### Community 23 - "Community 23"
Cohesion: 0.23
Nodes (13): default_platform_label(), device_id(), device_label(), ensure_device_label(), generate_device_id(), set_device_label(), AppBootstrapState, bootstrap_app() (+5 more)

### Community 24 - "Community 24"
Cohesion: 0.22
Nodes (1): MainActivity

### Community 26 - "Community 26"
Cohesion: 0.4
Nodes (4): CoalescedEntry, CoalescedJob, CoalescedState, EnqueueResult

### Community 27 - "Community 27"
Cohesion: 0.5
Nodes (3): AuthRoute, OnboardingRoute, Route

### Community 37 - "Community 37"
Cohesion: 1.0
Nodes (1): CoalescedEntry<T>

## Knowledge Gaps
- **121 isolated node(s):** `AppBootstrapState`, `InviteProcessOutcome`, `MemberUpdateTarget`, `MemberRuntimeContext`, `MemberUpdateOutcome` (+116 more)
  These have ≤1 connection - possible missing edges or undocumented components.
- **Thin community `Community 24`** (9 nodes): `MainActivity`, `.cachePendingDeepLink()`, `.initVeilidAndroid()`, `.notifyAppActivityChanged()`, `.notifyDeepLinkChanged()`, `.onCreate()`, `.onNewIntent()`, `.onResume()`, `MainActivity.kt`
  Too small to be a meaningful cluster - may be noise or needs more connections extracted.
- **Thin community `Community 37`** (2 nodes): `CoalescedEntry<T>`, `.default()`
  Too small to be a meaningful cluster - may be noise or needs more connections extracted.

## Suggested Questions
_Questions this graph is uniquely positioned to answer:_

- **Why does `report_nonfatal()` connect `Community 0` to `Community 1`, `Community 2`, `Community 3`, `Community 4`, `Community 5`, `Community 6`, `Community 7`, `Community 8`, `Community 9`, `Community 11`, `Community 12`, `Community 13`, `Community 14`, `Community 15`, `Community 16`, `Community 19`, `Community 22`?**
  _High betweenness centrality (0.093) - this node is a cross-community bridge._
- **Why does `lock()` connect `Community 8` to `Community 0`, `Community 2`, `Community 3`, `Community 5`, `Community 6`, `Community 7`, `Community 9`, `Community 13`, `Community 17`, `Community 20`, `Community 23`?**
  _High betweenness centrality (0.064) - this node is a cross-community bridge._
- **Why does `read()` connect `Community 4` to `Community 0`, `Community 1`, `Community 2`, `Community 6`, `Community 7`, `Community 9`, `Community 10`, `Community 11`, `Community 12`, `Community 13`, `Community 14`, `Community 15`, `Community 16`, `Community 18`?**
  _High betweenness centrality (0.056) - this node is a cross-community bridge._
- **Are the 99 inferred relationships involving `report_nonfatal()` (e.g. with `App()` and `use_message_reload_on_meta_change()`) actually correct?**
  _`report_nonfatal()` has 99 INFERRED edges - model-reasoned connections that need verification._
- **Are the 62 inferred relationships involving `read()` (e.g. with `load_binary_samples()` and `App()`) actually correct?**
  _`read()` has 62 INFERRED edges - model-reasoned connections that need verification._
- **Are the 42 inferred relationships involving `store()` (e.g. with `bootstrap_conversation_dht()` and `store_failed_hydrations()`) actually correct?**
  _`store()` has 42 INFERRED edges - model-reasoned connections that need verification._
- **Are the 41 inferred relationships involving `parse_record_key()` (e.g. with `send_invite_ack_for_ctx()` and `process_invite()`) actually correct?**
  _`parse_record_key()` has 41 INFERRED edges - model-reasoned connections that need verification._