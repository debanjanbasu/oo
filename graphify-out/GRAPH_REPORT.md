# Graph Report - oo  (2026-05-01)

## Corpus Check
- 238 files · ~116,338 words
- Verdict: corpus is large enough that graph structure adds value.

## Summary
- 1790 nodes · 4984 edges · 27 communities detected
- Extraction: 48% EXTRACTED · 52% INFERRED · 0% AMBIGUOUS · INFERRED: 2614 edges (avg confidence: 0.8)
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
- [[_COMMUNITY_Community 25|Community 25]]
- [[_COMMUNITY_Community 26|Community 26]]
- [[_COMMUNITY_Community 36|Community 36]]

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
Nodes (85): Account(), AppState, pack_app_state(), unpack_app_state(), generate(), pack_feed_meta(), pack_key_ring(), pack_local_conversation() (+77 more)

### Community 1 - "Community 1"
Cohesion: 0.03
Nodes (108): backfill_conversation_archives(), load_archive_chain(), load_archive_messages(), merge_archive_messages(), merge_loaded_archive_messages(), session_stale(), spawn_archive_backfill(), AutomergeSyncError (+100 more)

### Community 2 - "Community 2"
Cohesion: 0.04
Nodes (88): spawn(), apply_pending_local_auth(), apply_remembered_session_effect(), touch_last_active(), DirtyChangeDispatcher, DispatchJob, enqueue(), full_conversation_subkeys() (+80 more)

### Community 3 - "Community 3"
Cohesion: 0.04
Nodes (79): now_epoch_millis(), dismiss_background_error(), add_contact(), add_contact_from_input(), ChatInputError, cancel_contact_queue_work(), canceled_contact_key(), cleanup_local_conversation_state() (+71 more)

### Community 4 - "Community 4"
Cohesion: 0.04
Nodes (90): spawn_blocking(), AuthOutcome, build_remembered_session_effect(), check_credentials(), decrypt_keypair(), do_login(), encrypt_keypair(), LoginResult (+82 more)

### Community 5 - "Community 5"
Cohesion: 0.05
Nodes (70): BackgroundErrorsPanel(), delete_all_for_user(), read(), bulk_dead_letter_op(), dismiss_all_dead_letters(), dismiss_from_dead_letter(), dismiss_from_dead_letter_inner(), resolve_ownership_conflict() (+62 more)

### Community 6 - "Community 6"
Cohesion: 0.04
Nodes (83): hydrate_remembered_user(), merge_and_hydrate(), pack(), default_platform_label(), device_id(), device_label(), ensure_device_label(), generate_device_id() (+75 more)

### Community 7 - "Community 7"
Cohesion: 0.04
Nodes (68): attach_network(), create_config(), ensure_local_api(), get_veilid_api(), veilid_shutdown(), report_nonfatal_with_severity(), lock(), CtxRequirement (+60 more)

### Community 8 - "Community 8"
Cohesion: 0.04
Nodes (69): AddContact(), dismiss_add_contact(), LatestAttemptController, use_latest_attempt_controller(), consume_pending_action(), DeepLinkAction, DeepLinkOwner, DeepLinkPlugin (+61 more)

### Community 9 - "Community 9"
Cohesion: 0.05
Nodes (80): compress_blocking(), compress_plain_blocking(), compress_structured_blocking(), compress_structured_with_snapshot_blocking(), compress_with_pool(), decode_framed_payload(), decompress_blocking(), decompress_plain_payload_blocking() (+72 more)

### Community 10 - "Community 10"
Cohesion: 0.05
Nodes (44): call_string_no_args(), call_string_with_str_arg(), decode_string_result(), load_activity_plugin(), block_on_winrt(), authenticate(), BiometricPlugin, canCheck() (+36 more)

### Community 11 - "Community 11"
Cohesion: 0.07
Nodes (44): delete_all_for_account(), UserCtx, accept_pending_invite_by_key(), clear_pending_invites(), deferred_pending_invites(), handle_conversation_invite(), insert_pending_invite_signal(), pending_invite_snapshot() (+36 more)

### Community 12 - "Community 12"
Cohesion: 0.06
Nodes (42): unpack(), unpack_local_conversation(), ConversationKeyRing, ConversationKind, ConversationManifest, ConversationRoster, ConvSubkey, KeyRingEntry (+34 more)

### Community 13 - "Community 13"
Cohesion: 0.06
Nodes (30): ArchiveIndex, FeedMessage, generate_msg_id(), message_sort_key(), MessageDedupKey, MessageKind, MessagePage, ParticipantFeedMeta (+22 more)

### Community 14 - "Community 14"
Cohesion: 0.08
Nodes (46): compress_plain(), archive_page_already_written(), clear_pending_archive_key(), create_archive_record(), load_archive_index(), load_pending_archive_key(), pending_archive_key(), RotationResult (+38 more)

### Community 15 - "Community 15"
Cohesion: 0.07
Nodes (39): compile_schemas(), hash_samples(), is_cached(), load_binary_samples(), main(), train_dict(), usable_text_sample(), compress_blocking() (+31 more)

### Community 16 - "Community 16"
Cohesion: 0.07
Nodes (27): DeadLetterTimelineRow(), format_scheduled(), PendingTimelineRow(), format_relative_time(), format_relative_time_at(), js_sleep(), now_epoch_secs(), sleep_ms() (+19 more)

### Community 17 - "Community 17"
Cohesion: 0.09
Nodes (29): enqueue_invite_retry(), collect_child_handlers(), collect_conv_handlers(), collect_identity_handlers(), collect_system_handlers(), insert_entries(), register_all_handlers(), matches_outbound_invite_retry() (+21 more)

### Community 18 - "Community 18"
Cohesion: 0.09
Nodes (29): clear_pending(), pending_slot_guard(), stage_pending(), take_pending_if(), clear_pending_local_auth(), delete_account(), logout(), stage_local_auth() (+21 more)

### Community 19 - "Community 19"
Cohesion: 0.07
Nodes (17): ActivityIcon, ActivitySummary, NetworkIcon, read_activity_summary(), ActivityModal(), ActivityQueueData, ActivityQueueState, ActivityQueueView (+9 more)

### Community 20 - "Community 20"
Cohesion: 0.1
Nodes (22): BiometricPlugin, SendableBox, NSObject, cancelFromPreview(), canScan(), captureOutput(), decodeQRCode(), finish() (+14 more)

### Community 21 - "Community 21"
Cohesion: 0.25
Nodes (8): DeepLinkPlugin, setPendingUrl(), Java_dev_dioxus_main_MainActivity_notifyAppActivityChanged(), Java_dev_dioxus_main_MainActivity_notifyDeepLinkChanged(), notify_activity_changed(), oo_notify_app_activity_changed(), oo_notify_deep_link_changed(), wait_activity_change()

### Community 22 - "Community 22"
Cohesion: 0.22
Nodes (1): MainActivity

### Community 23 - "Community 23"
Cohesion: 0.36
Nodes (5): connectionOptionURLString(), firstURLString(), installHooks(), runtimeClasses(), swizzle()

### Community 25 - "Community 25"
Cohesion: 0.4
Nodes (4): CoalescedEntry, CoalescedJob, CoalescedState, EnqueueResult

### Community 26 - "Community 26"
Cohesion: 0.5
Nodes (3): AuthRoute, OnboardingRoute, Route

### Community 36 - "Community 36"
Cohesion: 1.0
Nodes (1): CoalescedEntry<T>

## Knowledge Gaps
- **125 isolated node(s):** `AppBootstrapState`, `InviteProcessOutcome`, `MemberUpdateTarget`, `MemberRuntimeContext`, `MemberUpdateOutcome` (+120 more)
  These have ≤1 connection - possible missing edges or undocumented components.
- **Thin community `Community 22`** (9 nodes): `MainActivity`, `.cachePendingDeepLink()`, `.initVeilidAndroid()`, `.notifyAppActivityChanged()`, `.notifyDeepLinkChanged()`, `.onCreate()`, `.onNewIntent()`, `.onResume()`, `MainActivity.kt`
  Too small to be a meaningful cluster - may be noise or needs more connections extracted.
- **Thin community `Community 36`** (2 nodes): `CoalescedEntry<T>`, `.default()`
  Too small to be a meaningful cluster - may be noise or needs more connections extracted.

## Suggested Questions
_Questions this graph is uniquely positioned to answer:_

- **Why does `report_nonfatal()` connect `Community 1` to `Community 0`, `Community 2`, `Community 3`, `Community 4`, `Community 5`, `Community 6`, `Community 7`, `Community 8`, `Community 10`, `Community 11`, `Community 12`, `Community 14`, `Community 15`, `Community 17`, `Community 18`?**
  _High betweenness centrality (0.091) - this node is a cross-community bridge._
- **Why does `read()` connect `Community 5` to `Community 0`, `Community 1`, `Community 2`, `Community 3`, `Community 4`, `Community 6`, `Community 7`, `Community 8`, `Community 9`, `Community 12`, `Community 14`, `Community 15`, `Community 16`, `Community 19`?**
  _High betweenness centrality (0.085) - this node is a cross-community bridge._
- **Why does `lock()` connect `Community 7` to `Community 0`, `Community 2`, `Community 3`, `Community 4`, `Community 8`, `Community 9`, `Community 11`, `Community 13`, `Community 14`, `Community 18`, `Community 20`, `Community 21`?**
  _High betweenness centrality (0.051) - this node is a cross-community bridge._
- **Are the 111 inferred relationships involving `report_nonfatal()` (e.g. with `App()` and `use_message_reload_on_meta_change()`) actually correct?**
  _`report_nonfatal()` has 111 INFERRED edges - model-reasoned connections that need verification._
- **Are the 66 inferred relationships involving `read()` (e.g. with `load_binary_samples()` and `App()`) actually correct?**
  _`read()` has 66 INFERRED edges - model-reasoned connections that need verification._
- **Are the 45 inferred relationships involving `store()` (e.g. with `bootstrap_conversation_dht()` and `store_failed_hydrations()`) actually correct?**
  _`store()` has 45 INFERRED edges - model-reasoned connections that need verification._
- **Are the 40 inferred relationships involving `write()` (e.g. with `generate()` and `train_dict()`) actually correct?**
  _`write()` has 40 INFERRED edges - model-reasoned connections that need verification._