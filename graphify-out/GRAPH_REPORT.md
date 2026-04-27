# Graph Report - oo  (2026-04-28)

## Corpus Check
- 237 files · ~113,351 words
- Verdict: corpus is large enough that graph structure adds value.

## Summary
- 1757 nodes · 4846 edges · 25 communities detected
- Extraction: 48% EXTRACTED · 52% INFERRED · 0% AMBIGUOUS · INFERRED: 2516 edges (avg confidence: 0.8)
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
1. `report_nonfatal()` - 110 edges
2. `read()` - 65 edges
3. `store()` - 48 edges
4. `parse_record_key()` - 42 edges
5. `write()` - 42 edges
6. `lock()` - 40 edges
7. `spawn()` - 37 edges
8. `load_opt()` - 36 edges
9. `now_epoch_millis()` - 36 edges
10. `load()` - 28 edges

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
Nodes (141): spawn(), report_nonfatal(), spawn_report(), full_conversation_subkeys(), handle_change(), resync_local_conversations(), clear_meta_entry(), update_conversation_preview() (+133 more)

### Community 1 - "Community 1"
Cohesion: 0.03
Nodes (86): Account(), apply_pending_local_auth(), apply_remembered_session_effect(), hydrate_remembered_user(), touch_last_active(), pack_user(), unpack_user(), pack_contact_list() (+78 more)

### Community 2 - "Community 2"
Cohesion: 0.04
Nodes (81): clear_pending(), pending_slot_guard(), stage_pending(), take_pending_if(), spawn_blocking(), AuthOutcome, build_remembered_session_effect(), check_credentials() (+73 more)

### Community 3 - "Community 3"
Cohesion: 0.03
Nodes (72): AddContact(), dismiss_add_contact(), LatestAttemptController, use_latest_attempt_controller(), consume_pending_action(), DeepLinkAction, DeepLinkOwner, DeepLinkPlugin (+64 more)

### Community 4 - "Community 4"
Cohesion: 0.06
Nodes (66): BackgroundErrorsPanel(), delete_all_for_user(), read(), bulk_dead_letter_op(), dismiss_all_dead_letters(), dismiss_from_dead_letter(), dismiss_from_dead_letter_inner(), retry_all_dead_letters() (+58 more)

### Community 5 - "Community 5"
Cohesion: 0.04
Nodes (48): dismiss_background_error(), CoalescedState<K, T>, CodecPools, write(), apply_typing_from_peer(), clear_all_meta_entries(), clear_typing_from_peer(), clear_deep_link_toast() (+40 more)

### Community 6 - "Community 6"
Cohesion: 0.04
Nodes (69): DeadLetterTimelineRow(), format_scheduled(), PendingTimelineRow(), block_on_winrt(), format_relative_time(), format_relative_time_at(), js_sleep(), sleep_ms() (+61 more)

### Community 7 - "Community 7"
Cohesion: 0.04
Nodes (67): AppState, pack_app_state(), unpack_app_state(), generate(), normalize_message_order(), unpack_feed_meta(), unpack_key_ring(), unpack_local_conversation() (+59 more)

### Community 8 - "Community 8"
Cohesion: 0.05
Nodes (74): from_automerge(), compress_blocking(), compress_plain_blocking(), compress_structured_blocking(), compress_structured_with_snapshot_blocking(), compress_with_pool(), decode_framed_payload(), decompress_blocking() (+66 more)

### Community 9 - "Community 9"
Cohesion: 0.05
Nodes (67): merge_and_hydrate(), pack(), delete_all_for_account(), delete_for_account(), save(), save_for_account(), save_for_account_owned(), save_with_key_owned() (+59 more)

### Community 10 - "Community 10"
Cohesion: 0.05
Nodes (55): now_epoch_millis(), add_contact(), add_contact_from_input(), ChatInputError, cancel_contact_queue_work(), canceled_contact_key(), cleanup_local_conversation_state(), clear_contact_work_cancellation() (+47 more)

### Community 11 - "Community 11"
Cohesion: 0.06
Nodes (50): attach_network(), create_config(), ensure_local_api(), get_veilid_api(), veilid_shutdown(), DirtyChangeDispatcher, DispatchJob, enqueue() (+42 more)

### Community 12 - "Community 12"
Cohesion: 0.04
Nodes (37): ActivityIcon, ActivitySummary, NetworkIcon, read_activity_summary(), ActivityModal(), ActivityQueueData, ActivityQueueState, ActivityQueueView (+29 more)

### Community 13 - "Community 13"
Cohesion: 0.06
Nodes (57): AutomergeSyncError, reconcile_to_automerge(), bootstrap_conversation_dht(), compress_plain(), decompress_plain(), message_seq_bounds(), archive_page_already_written(), clear_pending_archive_key() (+49 more)

### Community 14 - "Community 14"
Cohesion: 0.05
Nodes (41): call_string_no_args(), call_string_with_str_arg(), decode_string_result(), load_activity_plugin(), authenticate(), BiometricPlugin, canCheck(), authenticate() (+33 more)

### Community 15 - "Community 15"
Cohesion: 0.06
Nodes (42): backfill_conversation_archives(), load_archive_chain(), load_archive_messages(), merge_archive_messages(), merge_loaded_archive_messages(), session_stale(), spawn_archive_backfill(), compile_schemas() (+34 more)

### Community 16 - "Community 16"
Cohesion: 0.07
Nodes (41): unpack(), load_with_key(), enqueue_stale_rewrite(), migrate_and_unpack(), MigrationRegistry, rewrite_queue(), RewriteJob, AggregatedPatterns (+33 more)

### Community 17 - "Community 17"
Cohesion: 0.08
Nodes (22): now_epoch_secs(), use_countdown(), apply_pin_gate_view_state(), cooldown_remaining(), pending_user_matches(), PinGate(), PinGateViewState, set_pin_internal_error() (+14 more)

### Community 18 - "Community 18"
Cohesion: 0.1
Nodes (22): enqueue_invite_retry(), AuthenticatedConversationSignal, derive_sender_identity(), handle_app_message(), handle_new_data_signal(), handle_read_up_to_signal(), handle_stop_typing_signal(), handle_typing_signal() (+14 more)

### Community 19 - "Community 19"
Cohesion: 0.1
Nodes (22): BiometricPlugin, SendableBox, NSObject, cancelFromPreview(), canScan(), captureOutput(), decodeQRCode(), finish() (+14 more)

### Community 20 - "Community 20"
Cohesion: 0.13
Nodes (16): connectionOptionURLString(), DeepLinkPlugin, DeepLinkRuntime, firstURLString(), init(), installHooksIfNeeded(), installLifecycleObserver(), installLifecycleObserverIfNeeded() (+8 more)

### Community 21 - "Community 21"
Cohesion: 0.22
Nodes (1): MainActivity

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
- **121 isolated node(s):** `AppBootstrapState`, `InviteProcessOutcome`, `MemberUpdateTarget`, `MemberRuntimeContext`, `MemberUpdateOutcome` (+116 more)
  These have ≤1 connection - possible missing edges or undocumented components.
- **Thin community `Community 21`** (9 nodes): `MainActivity`, `.cachePendingDeepLink()`, `.initVeilidAndroid()`, `.notifyAppActivityChanged()`, `.notifyDeepLinkChanged()`, `.onCreate()`, `.onNewIntent()`, `.onResume()`, `MainActivity.kt`
  Too small to be a meaningful cluster - may be noise or needs more connections extracted.
- **Thin community `Community 34`** (2 nodes): `CoalescedEntry<T>`, `.default()`
  Too small to be a meaningful cluster - may be noise or needs more connections extracted.

## Suggested Questions
_Questions this graph is uniquely positioned to answer:_

- **Why does `report_nonfatal()` connect `Community 0` to `Community 1`, `Community 2`, `Community 3`, `Community 4`, `Community 5`, `Community 6`, `Community 7`, `Community 9`, `Community 10`, `Community 11`, `Community 12`, `Community 13`, `Community 14`, `Community 15`, `Community 16`, `Community 18`?**
  _High betweenness centrality (0.105) - this node is a cross-community bridge._
- **Why does `lock()` connect `Community 11` to `Community 0`, `Community 2`, `Community 3`, `Community 5`, `Community 7`, `Community 8`, `Community 10`, `Community 13`, `Community 15`, `Community 19`, `Community 20`?**
  _High betweenness centrality (0.079) - this node is a cross-community bridge._
- **Why does `read()` connect `Community 4` to `Community 0`, `Community 1`, `Community 2`, `Community 3`, `Community 5`, `Community 6`, `Community 8`, `Community 10`, `Community 11`, `Community 12`, `Community 13`, `Community 15`, `Community 16`, `Community 17`?**
  _High betweenness centrality (0.063) - this node is a cross-community bridge._
- **Are the 107 inferred relationships involving `report_nonfatal()` (e.g. with `App()` and `use_message_reload_on_meta_change()`) actually correct?**
  _`report_nonfatal()` has 107 INFERRED edges - model-reasoned connections that need verification._
- **Are the 62 inferred relationships involving `read()` (e.g. with `load_binary_samples()` and `App()`) actually correct?**
  _`read()` has 62 INFERRED edges - model-reasoned connections that need verification._
- **Are the 44 inferred relationships involving `store()` (e.g. with `bootstrap_conversation_dht()` and `store_failed_hydrations()`) actually correct?**
  _`store()` has 44 INFERRED edges - model-reasoned connections that need verification._
- **Are the 41 inferred relationships involving `parse_record_key()` (e.g. with `send_invite_ack_for_ctx()` and `process_invite()`) actually correct?**
  _`parse_record_key()` has 41 INFERRED edges - model-reasoned connections that need verification._