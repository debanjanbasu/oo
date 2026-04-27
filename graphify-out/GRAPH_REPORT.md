# Graph Report - oo  (2026-04-27)

## Corpus Check
- 237 files · ~112,512 words
- Verdict: corpus is large enough that graph structure adds value.

## Summary
- 1755 nodes · 4813 edges · 24 communities detected
- Extraction: 48% EXTRACTED · 52% INFERRED · 0% AMBIGUOUS · INFERRED: 2489 edges (avg confidence: 0.8)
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
- [[_COMMUNITY_Community 22|Community 22]]
- [[_COMMUNITY_Community 23|Community 23]]
- [[_COMMUNITY_Community 33|Community 33]]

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
10. `get_veilid_api()` - 27 edges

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
Nodes (129): spawn(), BackgroundError, ErrorSeverity, push_background_error(), push_with_severity(), report_nonfatal(), spawn_report(), full_conversation_subkeys() (+121 more)

### Community 1 - "Community 1"
Cohesion: 0.03
Nodes (98): Account(), clear_pending(), pending_slot_guard(), stage_pending(), take_pending_if(), apply_pending_local_auth(), apply_remembered_session_effect(), clear_pending_local_auth() (+90 more)

### Community 2 - "Community 2"
Cohesion: 0.04
Nodes (91): compress(), compress_blocking(), compress_bytes(), compress_structured(), CompressionDomain, decompress(), decompress_blocking(), decompress_bytes() (+83 more)

### Community 3 - "Community 3"
Cohesion: 0.04
Nodes (60): delete_account(), logout(), dismiss_background_error(), CoalescedState<K, T>, CodecPools, write(), apply_typing_from_peer(), clear_all_meta_entries() (+52 more)

### Community 4 - "Community 4"
Cohesion: 0.03
Nodes (74): AddContact(), dismiss_add_contact(), LatestAttemptController, use_latest_attempt_controller(), consume_pending_action(), DeepLinkAction, DeepLinkOwner, DeepLinkPlugin (+66 more)

### Community 5 - "Community 5"
Cohesion: 0.03
Nodes (70): AppState, pack_app_state(), unpack_app_state(), generate(), normalize_message_order(), unpack_feed_meta(), unpack_key_ring(), unpack_local_conversation() (+62 more)

### Community 6 - "Community 6"
Cohesion: 0.04
Nodes (81): AutomergeSyncError, from_automerge(), merge_and_hydrate(), reconcile_to_automerge(), bootstrap_conversation_dht(), compress_plain(), decompress_plain(), delete_for_account() (+73 more)

### Community 7 - "Community 7"
Cohesion: 0.04
Nodes (81): pack(), delete_all_for_account(), default_platform_label(), device_id(), device_label(), ensure_device_label(), generate_device_id(), set_device_label() (+73 more)

### Community 8 - "Community 8"
Cohesion: 0.06
Nodes (64): BackgroundErrorsPanel(), delete_all_for_user(), read(), bulk_dead_letter_op(), dismiss_all_dead_letters(), dismiss_from_dead_letter(), dismiss_from_dead_letter_inner(), retry_all_dead_letters() (+56 more)

### Community 9 - "Community 9"
Cohesion: 0.04
Nodes (60): now_epoch_millis(), add_contact(), add_contact_from_input(), ChatInputError, cancel_contact_queue_work(), canceled_contact_key(), cleanup_local_conversation_state(), clear_contact_work_cancellation() (+52 more)

### Community 10 - "Community 10"
Cohesion: 0.04
Nodes (46): ActivityIcon, ActivitySummary, NetworkIcon, read_activity_summary(), ActivityModal(), ActivityQueueData, ActivityQueueState, ActivityQueueView (+38 more)

### Community 11 - "Community 11"
Cohesion: 0.04
Nodes (55): call_string_no_args(), call_string_with_str_arg(), decode_string_result(), load_activity_plugin(), authenticate(), BiometricPlugin, canCheck(), authenticate() (+47 more)

### Community 12 - "Community 12"
Cohesion: 0.06
Nodes (62): create_config(), get_veilid_api(), spawn_blocking(), AuthOutcome, build_remembered_session_effect(), check_credentials(), decrypt_keypair(), do_login() (+54 more)

### Community 13 - "Community 13"
Cohesion: 0.05
Nodes (39): DeadLetterTimelineRow(), format_scheduled(), PendingTimelineRow(), block_on_winrt(), format_relative_time(), format_relative_time_at(), js_sleep(), now_epoch_secs() (+31 more)

### Community 14 - "Community 14"
Cohesion: 0.07
Nodes (38): veilid_shutdown(), DirtyChangeDispatcher, DispatchJob, enqueue(), init(), needs_forced_resync(), spawn_supervisor(), compress_blocking() (+30 more)

### Community 15 - "Community 15"
Cohesion: 0.09
Nodes (30): unpack(), enqueue_stale_rewrite(), migrate_and_unpack(), MigrationRegistry, rewrite_queue(), RewriteJob, AggregatedPatterns, scoped_key() (+22 more)

### Community 16 - "Community 16"
Cohesion: 0.07
Nodes (36): backfill_conversation_archives(), load_archive_chain(), load_archive_messages(), merge_archive_messages(), merge_loaded_archive_messages(), session_stale(), spawn_archive_backfill(), compile_schemas() (+28 more)

### Community 17 - "Community 17"
Cohesion: 0.1
Nodes (22): enqueue_invite_retry(), signal_all_peers(), prepare_outbound_signal(), prepare_outbound_signal_for_sender(), prepare_signal_bytes(), send_prepared_signal(), send_signal(), send_signal_as() (+14 more)

### Community 18 - "Community 18"
Cohesion: 0.1
Nodes (22): BiometricPlugin, SendableBox, NSObject, cancelFromPreview(), canScan(), captureOutput(), decodeQRCode(), finish() (+14 more)

### Community 19 - "Community 19"
Cohesion: 0.13
Nodes (16): connectionOptionURLString(), DeepLinkPlugin, DeepLinkRuntime, firstURLString(), init(), installHooksIfNeeded(), installLifecycleObserver(), installLifecycleObserverIfNeeded() (+8 more)

### Community 20 - "Community 20"
Cohesion: 0.22
Nodes (1): MainActivity

### Community 22 - "Community 22"
Cohesion: 0.4
Nodes (4): CoalescedEntry, CoalescedJob, CoalescedState, EnqueueResult

### Community 23 - "Community 23"
Cohesion: 0.5
Nodes (3): AuthRoute, OnboardingRoute, Route

### Community 33 - "Community 33"
Cohesion: 1.0
Nodes (1): CoalescedEntry<T>

## Knowledge Gaps
- **121 isolated node(s):** `AppBootstrapState`, `InviteProcessOutcome`, `MemberUpdateTarget`, `MemberRuntimeContext`, `MemberUpdateOutcome` (+116 more)
  These have ≤1 connection - possible missing edges or undocumented components.
- **Thin community `Community 20`** (9 nodes): `MainActivity`, `.cachePendingDeepLink()`, `.initVeilidAndroid()`, `.notifyAppActivityChanged()`, `.notifyDeepLinkChanged()`, `.onCreate()`, `.onNewIntent()`, `.onResume()`, `MainActivity.kt`
  Too small to be a meaningful cluster - may be noise or needs more connections extracted.
- **Thin community `Community 33`** (2 nodes): `CoalescedEntry<T>`, `.default()`
  Too small to be a meaningful cluster - may be noise or needs more connections extracted.

## Suggested Questions
_Questions this graph is uniquely positioned to answer:_

- **Why does `report_nonfatal()` connect `Community 0` to `Community 1`, `Community 2`, `Community 3`, `Community 4`, `Community 6`, `Community 7`, `Community 8`, `Community 9`, `Community 10`, `Community 11`, `Community 12`, `Community 14`, `Community 15`, `Community 16`, `Community 17`?**
  _High betweenness centrality (0.097) - this node is a cross-community bridge._
- **Why does `lock()` connect `Community 14` to `Community 0`, `Community 1`, `Community 2`, `Community 3`, `Community 4`, `Community 5`, `Community 6`, `Community 7`, `Community 9`, `Community 12`, `Community 18`, `Community 19`?**
  _High betweenness centrality (0.072) - this node is a cross-community bridge._
- **Why does `read()` connect `Community 8` to `Community 0`, `Community 1`, `Community 2`, `Community 3`, `Community 4`, `Community 5`, `Community 6`, `Community 10`, `Community 11`, `Community 12`, `Community 13`, `Community 14`, `Community 15`, `Community 16`?**
  _High betweenness centrality (0.062) - this node is a cross-community bridge._
- **Are the 99 inferred relationships involving `report_nonfatal()` (e.g. with `App()` and `use_message_reload_on_meta_change()`) actually correct?**
  _`report_nonfatal()` has 99 INFERRED edges - model-reasoned connections that need verification._
- **Are the 62 inferred relationships involving `read()` (e.g. with `load_binary_samples()` and `App()`) actually correct?**
  _`read()` has 62 INFERRED edges - model-reasoned connections that need verification._
- **Are the 42 inferred relationships involving `store()` (e.g. with `bootstrap_conversation_dht()` and `store_failed_hydrations()`) actually correct?**
  _`store()` has 42 INFERRED edges - model-reasoned connections that need verification._
- **Are the 41 inferred relationships involving `parse_record_key()` (e.g. with `send_invite_ack_for_ctx()` and `process_invite()`) actually correct?**
  _`parse_record_key()` has 41 INFERRED edges - model-reasoned connections that need verification._