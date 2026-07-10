# Graph Report - oo  (2026-07-10)

## Corpus Check
- 241 files · ~125,789 words
- Verdict: corpus is large enough that graph structure adds value.

## Summary
- 3195 nodes · 6924 edges · 236 communities (172 shown, 64 thin omitted)
- Extraction: 89% EXTRACTED · 11% INFERRED · 0% AMBIGUOUS · INFERRED: 783 edges (avg confidence: 0.8)
- Token cost: 0 input · 0 output

## Graph Freshness
- Built from commit: `dab98aac`
- Run `git rev-parse HEAD` and compare to check if the graph is stale.
- Run `graphify update .` after code changes (no API cost).

## Community Hubs (Navigation)
- codec.rs
- AggregatedPatterns
- UserCtx
- PinGate
- modal_dialog.rs
- qr_scanner_windows.rs
- IdentityContext
- encryption.rs
- store.rs
- samples.rs
- activity_panels.rs
- pairing.rs
- recompression.rs
- store.rs
- now_epoch_millis
- User
- OpType
- QrScannerOverlay
- Indexes
- SyncQueue
- storage.rs
- validation.rs
- auth.rs
- table_store.rs
- PeerSignal
- manager.rs
- deep_link.rs
- spawn
- get_veilid_api
- load_member_updates
- report_overlay_error
- QRCaptureController
- mod.rs
- conversation.rs
- FeedMessage
- SyncPointers
- Upstream Crate Research — June 2025
- .drop
- .new
- crud.rs
- PendingOperation
- build_local_user
- CoalescedState
- ConversationRoster
- session_crypto.rs
- hooks.rs
- ValueChangeIngress
- do_send_message
- rebuild.rs
- wire_io.rs
- App
- SessionGuard
- OnboardingDraft
- RecordKey
- load_and_set_messages
- MessagePage
- ParticipantFeedMeta
- AppState
- snapshots_index.rs
- DeepLinkPlugin
- write_archive_page
- snapshots.rs
- RetentionPolicy
- LatestAttemptController
- SharePlugin
- LoginSignup
- pending_invites.rs
- SubModelCache
- phase.rs
- record.rs
- share_urls.rs
- share_wasm.rs
- store_trait.rs
- SenderProof
- LocalConversation
- parse_ffi_bool_result
- mod.rs
- password.rs
- report_nonfatal
- sample_generator.rs
- ensure_automerge_current
- build.rs
- MainActivity
- routes.rs
- pending_archives.rs
- scan_loop
- oo
- routes_remote.rs
- crypto_biometric.rs
- send_prepared_signal
- codec_unpack.rs
- .new
- post_pairing_hydration
- with_record_timeout
- Concurrency Patterns & Safety
- Handler Registry
- DHT Watch System — Architecture
- Peer Signaling Architecture
- hydrate_conversation
- startup.rs
- use_message_reload_on_meta_change
- refresh_sync_status
- show_deep_link_toast
- queue_policy.rs
- Child Record Registry Pattern
- Compression System Architecture
- call_string_no_args
- helpers.rs
- QRScannerPlugin.swift
- map_bounded
- lib.rs
- config.rs
- share.rs
- placeholder.rs
- crypto_biometric_android.rs
- .swizzle
- Automerge 0.10 Features
- merge_under_lock
- String
- .new
- queries.rs
- DHT Record Architecture
- spawn_blocking
- .setupUI
- time.rs
- PasswordChange
- ExportSection
- BiometricPlugin
- Sync Pipeline Architecture
- UI Conventions
- devDependencies
- BiometricToggle
- QrShareCard
- with_async_lock_recovery
- Animated Logo Mark
- DeepLinkPlugin.kt
- QRScannerPlugin
- ChatConversation
- PageNotFound
- decode_rgba
- generate
- Java_dev_dioxus_main_MainActivity_initVeilidAndroid
- Flow in Detail
- Illustrated Character Figure
- Ai
- Security
- Package.swift
- description
- features
- links
- automerge
- dioxus
- veilid
- zstd
- tagline
- tech_badges
- dispatch.rs
- add_contact
- conv_target_and_local
- handle_add_contact_result
- async_utils.rs
- DhtSubkey
- Dictionary Training Pipeline
- Encryption Pipeline
- Cross-Device Dictionary Sync
- Dictionary Swap
- Compression/Decompression Flow
- Pattern Extraction
- Recompression
- SampleCollector
- Training Queue (AggregatedPatterns)
- mutate() Unified Mutation API
- spawn_session_scoped
- DHT Record (DHTSchema::dflt)
- FeatureId newtype
- IdentityContext
- Identity Record DFLT(16)
- RoutingContext (safety routes)
- SMPL Conversation Record
- ConversationInvite/Ack Loop
- NewData Nudge
- PeerSignal enum
- Sender-binding Rules
- SenderProof
- Conversation Sync Functions
- Dead Letter Queue
- Lane-based Drain Loop
- Enqueue & Squashing/Dedup
- Handler Dispatch
- is_current() Currentness Check
- LaneKey / OpFamily
- Local Save (save_and_enqueue)
- PendingOperation
- Retry & Backoff
- sync_child_crdt
- sync_subkey
- DaisyUI Conventions
- Page Text Sizing (CenteredPage)
- Tailwind CSS Conventions
- Dioxus New Features
- Upstream Crate Research June 2025
- save_after incremental save
- transact_dht_records
- use_action hook
- Veilid New Features
- zstd Optimizations
- CoalescedState primitive
- ConversationManager (CONV_MANAGER)
- DirtyChangeDispatcher
- Sender Validation (roster slot)
- ValueChangeIngress
- Error Surfacing Policy
- Identity Record DFLT(16)

## God Nodes (most connected - your core abstractions)
1. `report_nonfatal()` - 110 edges
2. `RecordKey` - 93 edges
3. `PendingOperation` - 86 edges
4. `User` - 76 edges
5. `UserCtx` - 49 edges
6. `LocalConversation` - 46 edges
7. `spawn()` - 43 edges
8. `parse_record_key()` - 42 edges
9. `now_epoch_millis()` - 38 edges
10. `PeerSignal` - 36 edges

## Surprising Connections (you probably didn't know these)
- `use_typing_state()` --calls--> `typing_version_for()`  [INFERRED]
  src/chat/hooks.rs → src/chat/models/conversation.rs
- `do_send_message()` --calls--> `record_chat_sample()`  [INFERRED]
  src/chat/message_send_flow.rs → src/chat/models/feed.rs
- `init_indexes()` --calls--> `seed_next_id()`  [INFERRED]
  src/sync/pending_ops/rebuild.rs → src/models/pending_operation.rs
- `download_bytes()` --calls--> `report_nonfatal()`  [INFERRED]
  src/platform/share_wasm.rs → src/storage/background_errors.rs
- `clear_pending_device_login()` --calls--> `clear_pending()`  [INFERRED]
  src/user/pairing.rs → src/user/mod.rs

## Import Cycles
- 1-file cycle: `src/helpers/crypto/hash.rs -> src/helpers/crypto/hash.rs`

## Communities (236 total, 64 thin omitted)

### Community 0 - "codec.rs"
Cohesion: 0.07
Nodes (77): RwReadGuard, RwWriteGuard, activate_dict_version(), add_dict_version(), compress_blocking(), compress_plain_blocking(), compress_structured_blocking(), compress_structured_with_snapshot_blocking() (+69 more)

### Community 1 - "AggregatedPatterns"
Cohesion: 0.05
Nodes (70): Builder, Empty, MigrationFn, MigrationKey, Reader, AggregatedPatterns, HashMap, Result (+62 more)

### Community 2 - "UserCtx"
Cohesion: 0.07
Nodes (53): cancel_contact_queue_work(), canceled_contact_key(), cleanup_local_conversation_state(), clear_contact_work_cancellation(), contact_ready_for_bootstrap(), contact_work_canceled(), enqueue_invite_retry(), finalize_conversation_bootstrap() (+45 more)

### Community 3 - "PinGate"
Cohesion: 0.06
Nodes (48): FormEvent, Rc, apply_pin_gate_view_state(), cooldown_remaining(), pending_user_matches(), PinError, PinGate(), PinGateViewState (+40 more)

### Community 4 - "modal_dialog.rs"
Cohesion: 0.06
Nodes (58): add_contact(), add_contact_from_input(), ChatInputError, normalize_contact_parts(), parse_contact_input(), Error, Result, String (+50 more)

### Community 5 - "qr_scanner_windows.rs"
Cohesion: 0.31
Nodes (12): MediaCapture, decode_qr(), init_capture(), plugin_can_scan(), plugin_scan(), QRScannerPlugin, Option, Result (+4 more)

### Community 6 - "IdentityContext"
Cohesion: 0.15
Nodes (15): IdentityContext, Arc, KeyPair, Result, Self, SharedSecret, create_identity(), dht_secret_for_username() (+7 more)

### Community 7 - "encryption.rs"
Cohesion: 0.05
Nodes (80): AsyncCryptoSystemGuard, CryptoSystemGuard, DecodeError, generate_share(), normalize_pairing_input(), pair_attempt_matches_current(), pair_device(), pair_error_message() (+72 more)

### Community 8 - "store.rs"
Cohesion: 0.10
Nodes (54): cached_device_wrap_key(), cleanup_account_tables(), cleanup_device_rows_if_no_users_remain(), cleanup_nonfatal(), cleanup_username_tables(), delete_all_user_data(), delete_dual_format_rows_nonfatal(), delete_table_row_nonfatal() (+46 more)

### Community 9 - "samples.rs"
Cohesion: 0.09
Nodes (34): NonZeroUsize, ChatPattern, extract_chat_pattern(), extract_emojis(), extract_structured_pattern(), is_emoji_char(), is_emoji_modifier(), HashMap (+26 more)

### Community 10 - "activity_panels.rs"
Cohesion: 0.06
Nodes (39): AttachmentState, ActivityBar(), ActivityIcon, ActivitySummary, network_icon_class(), NetworkIcon, read_activity_summary(), Element (+31 more)

### Community 11 - "pairing.rs"
Cohesion: 0.14
Nodes (19): ChatContact, ContactList, ContactStatus, hydrate(), pack_contact_list(), reconcile(), Arc, D (+11 more)

### Community 12 - "recompression.rs"
Cohesion: 0.06
Nodes (46): AutomergeError, Bundle, Context, Intent, String, SharePlugin, MainActivity, ReconcileError (+38 more)

### Community 13 - "store.rs"
Cohesion: 0.14
Nodes (45): DHTRecordDescriptor, DHTRecordReport, DHTReportScope, DHTSchema, cached_routing_context(), clear_routing_context(), close_record(), compress_and_encrypt() (+37 more)

### Community 14 - "now_epoch_millis"
Cohesion: 0.09
Nodes (30): Element, EventHandler, Memo, Option, Signal, shared_period(), TokenCard(), Totp() (+22 more)

### Community 15 - "User"
Cohesion: 0.10
Nodes (19): EncryptedKeypair, pack_user(), Arc, Bytes, Default, Into, KeyPair, Option (+11 more)

### Community 16 - "OpType"
Cohesion: 0.08
Nodes (40): HandlerFn, LaneKey, DeadLetterActions(), DeadLetterTimelineRow(), format_scheduled(), PendingTimelineRow(), Cow, Element (+32 more)

### Community 17 - "QrScannerOverlay"
Cohesion: 0.10
Nodes (38): CanvasRenderingContext2d, Copy, Document, HtmlCanvasElement, KeyboardEvent, MediaStream, MouseEvent, QRScannerPlugin (+30 more)

### Community 18 - "Indexes"
Cohesion: 0.16
Nodes (14): DeadLetterLane, Indexes, insert_username_id(), pending_entry(), PendingLane, remove_username_id(), Arc, BTreeSet (+6 more)

### Community 19 - "SyncQueue"
Cohesion: 0.11
Nodes (22): AtomicU64, OnceLock, clear_account_deleted(), deleted_account_tombstones(), execute_lane(), ExecuteOutcome, get_sync_queue(), is_account_deleted() (+14 more)

### Community 20 - "storage.rs"
Cohesion: 0.18
Nodes (26): report_nonfatal(), complete(), enqueue(), move_to_dead_letter(), Result, update_op(), FnOnce, R (+18 more)

### Community 21 - "validation.rs"
Cohesion: 0.11
Nodes (20): Signal, use_countdown(), PairModeSection(), Element, Element, ShareModeSection(), Profile(), Element (+12 more)

### Community 22 - "auth.rs"
Cohesion: 0.10
Nodes (43): collect_fields(), mark_account_deleted(), active_identity(), active_username(), admit_user(), apply_pending_local_auth(), apply_remembered_session_effect(), AuthOutcome (+35 more)

### Community 23 - "table_store.rs"
Cohesion: 0.14
Nodes (29): cache_key_hash(), decode_dict_payload_blocking(), delete(), invalidate_write_cache(), is_cached_unchanged(), load_dict_opt(), load_opt(), lock_row() (+21 more)

### Community 24 - "PeerSignal"
Cohesion: 0.15
Nodes (13): apply_typing_from_peer(), clear_typing_from_peer(), update_remote_read_up_to(), handle_new_data_signal(), handle_read_up_to_signal(), handle_stop_typing_signal(), handle_typing_signal(), F (+5 more)

### Community 25 - "manager.rs"
Cohesion: 0.15
Nodes (28): cancel_all_watches(), cancel_and_close(), compute_remote_subkeys(), ConversationManager, open_and_watch(), read_manager(), reestablish_watches(), renew_watch() (+20 more)

### Community 26 - "deep_link.rs"
Cohesion: 0.16
Nodes (24): consume_pending_action(), DeepLinkAction, DeepLinkOwner, DeepLinkPlugin, DeepLinkRoute, has_pending_action(), parse_action(), pending_action_guard() (+16 more)

### Community 27 - "spawn"
Cohesion: 0.16
Nodes (20): debounce_notify(), DirtyChangeDispatcher, DispatchJob, enqueue(), handle_change(), init(), merge_pending_change(), needs_forced_resync() (+12 more)

### Community 28 - "get_veilid_api"
Cohesion: 0.12
Nodes (22): attach_network(), create_config(), ensure_local_api(), get_veilid_api(), veilid_shutdown(), clear_update_ingress(), install_update_ingress(), report_try_send_failure() (+14 more)

### Community 29 - "load_member_updates"
Cohesion: 0.08
Nodes (43): I, MemberLoadResult, apply_member_updates(), handle_conversation_change(), handle_conversation_change_inner(), handle_conversation_change_loaded(), load_owner_updates_for_change(), plan_member_changes() (+35 more)

### Community 30 - "report_overlay_error"
Cohesion: 0.24
Nodes (11): report_overlay_error(), Into, String, handle_dht_change(), merge_and_notify(), pull_identity_children(), KeyPair, Result (+3 more)

### Community 31 - "QRCaptureController"
Cohesion: 0.22
Nodes (9): AVCaptureSession, AVCaptureVideoDataOutputSampleBufferDelegate, AVCaptureVideoPreviewLayer, QRCaptureController, NSLayoutXAxisAnchor, NSLayoutYAxisAnchor, NSView, PlatformView (+1 more)

### Community 32 - "mod.rs"
Cohesion: 0.16
Nodes (22): CryptoSystem, PendingSlot, clear_pending_local_auth(), clear_pending(), generate_account_id(), load_guest_theme_opt(), load_user(), mutate_user() (+14 more)

### Community 33 - "conversation.rs"
Cohesion: 0.09
Nodes (21): Self, bump_conversation_list_version(), ConversationEntry, ConversationIndex, ConversationMetaSnapshot, mutate_entry(), pack_conversation_index(), Arc (+13 more)

### Community 34 - "FeedMessage"
Cohesion: 0.15
Nodes (23): FeedMessage, generate_msg_id(), hydrate(), message_dedup_key(), message_seq_bounds(), message_sort_key(), MessageDedupKey, MessageKind (+15 more)

### Community 35 - "SyncPointers"
Cohesion: 0.12
Nodes (16): Err, Formatter, ChildPointer, FeatureId, Arc, Display, From, FromStr (+8 more)

### Community 36 - "Upstream Crate Research — June 2025"
Cohesion: 0.05
Nodes (36): 1. Dioxus — New Features Available, 1A. `use_action` hook (HIGH PRIORITY), 1B. `use_set_compare` hook (MEDIUM PRIORITY), 1C. `dioxus-stores` package (MEDIUM PRIORITY), 1D. `use_waker` hook (LOW PRIORITY), 1E. `use_hook_did_run` (LOW — hook authors only), 1F. Other Notable Changes in Pinned Rev, 2. Veilid — New Features Available (+28 more)

### Community 37 - ".drop"
Cohesion: 0.20
Nodes (14): BackgroundError, ErrorSeverity, new_background_error(), push_background_error(), push_with_severity(), report_nonfatal_with_severity(), Display, Future (+6 more)

### Community 38 - ".new"
Cohesion: 0.18
Nodes (20): RecvError, Self, handle_attachment(), handle_network(), F, Option, Receiver, Result (+12 more)

### Community 39 - "crud.rs"
Cohesion: 0.25
Nodes (20): cache_get(), cache_put(), cache_remove(), cache_remove_all_for_account(), delete_all_for_account(), delete_for_account(), load(), load_for_account() (+12 more)

### Community 40 - "PendingOperation"
Cohesion: 0.14
Nodes (22): delete_all_for_user(), Result, complete(), completion_marker(), dedup_lock_key(), delete_row(), delete_row_or_mark_cleanup(), enqueue() (+14 more)

### Community 41 - "build_local_user"
Cohesion: 0.11
Nodes (27): clear_hydration_status(), HydrationProgress, HydrationState, increment_hydration_completed(), increment_hydration_failed(), Option, set_hydration_started(), set_hydration_timed_out() (+19 more)

### Community 42 - "CoalescedState"
Cohesion: 0.16
Nodes (14): CoalescedEntry, CoalescedEntry<T>, CoalescedJob, CoalescedState, CoalescedState<K, T>, EnqueueResult, Default, FnOnce (+6 more)

### Community 43 - "ConversationRoster"
Cohesion: 0.17
Nodes (16): ConversationKeyRing, ConversationKind, ConversationManifest, ConversationRoster, ConvSubkey, KeyRingEntry, MemberEntry, MemberRole (+8 more)

### Community 44 - "session_crypto.rs"
Cohesion: 0.11
Nodes (32): CryptoMap, update_onboarding(), change_password(), exponential_cooldown_secs(), hash_pin(), PasswordChangeError, pin_status(), pin_status_from_state() (+24 more)

### Community 45 - "hooks.rs"
Cohesion: 0.27
Nodes (19): bump_watch_generation(), ChatStore, current_watch_generation(), do_send_typing(), local_identity_key(), Callback, Memo, Option (+11 more)

### Community 46 - "ValueChangeIngress"
Cohesion: 0.19
Nodes (14): is_watched_conversation(), force_resync_value_change(), handle_value_change(), is_local_value_change(), Arc, HashMap, Mutex, Notify (+6 more)

### Community 47 - "do_send_message"
Cohesion: 0.26
Nodes (19): ConversationLoadState, do_send_message(), enqueue_and_signal(), insert_sorted_message(), key_is_current(), load_all_feed_messages(), load_feed_messages_since(), load_peer_keys_for_conversation() (+11 more)

### Community 48 - "rebuild.rs"
Cohesion: 0.19
Nodes (19): id_to_key(), is_completion_marker(), is_row_cleanup_marker(), build_rebuilt_indexes(), cleanup_rebuild_rows(), init_indexes(), prune_dedup_rebuild_rows(), prune_shadowed_rebuild_rows() (+11 more)

### Community 49 - "wire_io.rs"
Cohesion: 0.23
Nodes (18): CryptoKind, encode_signal(), from_bytes(), key_from_wire(), key_to_wire(), public_key_from_wire(), public_key_to_wire(), KeyPair (+10 more)

### Community 50 - "App"
Cohesion: 0.21
Nodes (9): spawn_recompressor(), spawn_trainer(), advance_epoch(), current_epoch(), F, Self, Sender, session_tx() (+1 more)

### Community 51 - "SessionGuard"
Cohesion: 0.30
Nodes (16): backfill_conversation_archives(), load_archive_chain(), load_archive_messages(), merge_archive_messages(), merge_loaded_archive_messages(), HydrationBudget, Option, Result (+8 more)

### Community 52 - "OnboardingDraft"
Cohesion: 0.18
Nodes (18): CompleteSetupButton(), PostRegister(), PostRegisterCatchAll(), Element, Option, Signal, String, Vec (+10 more)

### Community 53 - "RecordKey"
Cohesion: 0.13
Nodes (28): accept_pending_invite_by_key(), clear_pending_invites(), deferred_pending_invites(), handle_conversation_invite(), handle_conversation_invite_ack(), insert_deduped(), insert_pending_invite_signal(), pending_invite_snapshot() (+20 more)

### Community 54 - "load_and_set_messages"
Cohesion: 0.27
Nodes (15): ColdOpenBackfill, has_archive_backfill(), hydrate_cold_open_conversation(), hydrate_or_refresh_roster(), load_and_set_messages(), OpenSignals, refresh_local_roster(), Memo (+7 more)

### Community 55 - "MessagePage"
Cohesion: 0.33
Nodes (17): MessagePage, ParticipantFeedMeta, apply_member_update(), apply_member_update_in_place(), archive_backfill_needed(), decode_remote_page(), maybe_backfill_member_archives(), member_can_merge() (+9 more)

### Community 56 - "ParticipantFeedMeta"
Cohesion: 0.27
Nodes (17): build_head_hydration(), collect_messages(), decode_feed_meta(), HeadHydration, hydrate_conversation_heads(), load_conversation_head_state(), load_member_head_state(), LoadedConversationHeadState (+9 more)

### Community 57 - "AppState"
Cohesion: 0.16
Nodes (14): NavItemData, NavItemId, FromStr, Result, Self, ChatInviteBadge(), displace_item(), DockRect (+6 more)

### Community 58 - "snapshots_index.rs"
Cohesion: 0.20
Nodes (14): data_key(), deserialize_index(), index_key(), load_index(), next_snapshot_timestamp(), Result, Vec, serialize_index() (+6 more)

### Community 59 - "DeepLinkPlugin"
Cohesion: 0.19
Nodes (10): connectionOptionURLString(), DeepLinkPlugin, firstURLString(), oo_notify_app_activity_changed(), oo_notify_deep_link_changed(), String, Void, NSObjectProtocol (+2 more)

### Community 60 - "write_archive_page"
Cohesion: 0.22
Nodes (16): ArchiveIndex, String, Vec, SeqRange, archive_page_already_written(), create_archive_record(), create_archive_record_for_rotation(), estimated_automerge_size() (+8 more)

### Community 61 - "snapshots.rs"
Cohesion: 0.21
Nodes (16): apply_retention_policy(), build_identity_section(), create_model_snapshot(), format_age(), format_bytes(), load_and_pack(), RetentionConfirmModal(), Element (+8 more)

### Community 62 - "RetentionPolicy"
Cohesion: 0.19
Nodes (13): retention_rank(), append_snapshot_entry(), create_manual_snapshot(), delete_all_for_account(), delete_matching_keys(), list_snapshots(), maybe_compact(), RetentionPolicy (+5 more)

### Community 63 - "LatestAttemptController"
Cohesion: 0.11
Nodes (16): LatestAttemptController, FnOnce, Option, Signal, use_latest_attempt_controller(), AuthStatus, LoginSignup(), LoginSignupCatchAll() (+8 more)

### Community 64 - "SharePlugin"
Cohesion: 0.39
Nodes (4): SendableStringBox, SharePlugin, String, UIViewController

### Community 65 - "LoginSignup"
Cohesion: 0.20
Nodes (8): CGImage, QRScannerPlugin, ResultBox, String, Void, Sendable, Task, VNDetectBarcodesRequest

### Community 66 - "pending_invites.rs"
Cohesion: 0.35
Nodes (12): account_prefix(), decode_value(), delete_all_pending_invites_for_account(), delete_pending_invite_for_account(), encode_value(), load_pending_invites_for_account(), Result, String (+4 more)

### Community 67 - "SubModelCache"
Cohesion: 0.30
Nodes (15): CachedEntry, pack_feed_meta(), pack_key_ring(), pack_local_conversation(), pack_manifest(), pack_message_page_parts(), pack_roster(), pack_with_cache() (+7 more)

### Community 68 - "phase.rs"
Cohesion: 0.17
Nodes (13): abandon_second_factor(), clear_session(), clear_user_scoped_ui_state(), complete_admission(), enter_biometric(), enter_second_factor(), mutate_authenticated_user(), Arc (+5 more)

### Community 69 - "record.rs"
Cohesion: 0.28
Nodes (18): create_directory_entry(), create_identity_record(), derive_dht_secret(), ensure_child_record(), reencrypt_subkeys(), resolve_child_key_for_id(), Bytes, KeyPair (+10 more)

### Community 70 - "share_urls.rs"
Cohesion: 0.21
Nodes (11): AtomicUsize, lock_store(), LockRegistry, registry(), Arc, HashMap, Mutex, OwnedMutexGuard (+3 more)

### Community 71 - "share_wasm.rs"
Cohesion: 0.22
Nodes (14): Blob, ShareResult, best_effort(), copy_to_clipboard(), download_blob(), download_bytes(), E, Option (+6 more)

### Community 72 - "store_trait.rs"
Cohesion: 0.30
Nodes (12): fetch_remote(), load_from_dht(), load_local(), merge_remote_into_local(), pull_and_merge(), Bytes, KeyPair, Result (+4 more)

### Community 73 - "SenderProof"
Cohesion: 0.20
Nodes (8): KeyPair, PublicKey, Result, Self, Signature, SenderProof, SignalTag, TryFrom

### Community 74 - "LocalConversation"
Cohesion: 0.24
Nodes (7): DecodedLocalConversation, LocalConversation, Default, From, Self, SharedSecret, Vec

### Community 75 - "parse_ffi_bool_result"
Cohesion: 0.22
Nodes (12): normalize_ffi_result_string(), parse_ffi_bool_result(), E, Result, String, plugin_can_scan(), plugin_scan(), QRScannerPlugin (+4 more)

### Community 76 - "mod.rs"
Cohesion: 0.22
Nodes (14): BareMemberId, BTreeMap, bootstrap_conversation_dht(), build_local_conversation(), KeyPair, Result, String, full_conversation_subkeys() (+6 more)

### Community 77 - "password.rs"
Cohesion: 0.33
Nodes (13): BackupSections, ImportMergeModal(), ImportPasswordModal(), ImportSection(), restore_identity(), restore_section(), RestoreMode, Element (+5 more)

### Community 78 - "report_nonfatal"
Cohesion: 0.50
Nodes (7): hydration_key(), load_failed_hydrations(), retry_failed_hydrations(), Result, String, Vec, store_failed_hydrations()

### Community 79 - "sample_generator.rs"
Cohesion: 0.34
Nodes (13): generate_structured_samples(), main(), Path, Result, String, Vec, sample_account_id(), sample_user_nonce() (+5 more)

### Community 80 - "ensure_automerge_current"
Cohesion: 0.34
Nodes (13): currentness_meta_key(), ensure_automerge_current(), load_automerge_current_marker(), load_snapshot_with_migration(), load_user_retention_policy(), queue_stale_snapshot_rewrite(), Option, Result (+5 more)

### Community 81 - "build.rs"
Cohesion: 0.32
Nodes (12): compile_schemas(), hash_samples(), is_cached(), load_binary_samples(), load_samples(), main(), Option, Path (+4 more)

### Community 82 - "MainActivity"
Cohesion: 0.24
Nodes (12): compare_improvement(), enqueue_dict_publish(), load_base_samples(), maybe_train(), measure_improvement(), Drop, Result, Self (+4 more)

### Community 83 - "routes.rs"
Cohesion: 0.30
Nodes (11): create_local_route(), handle_dead_routes(), local_route(), LocalRoute, publish_local_route(), release_local_route(), Option, Result (+3 more)

### Community 84 - "pending_archives.rs"
Cohesion: 0.35
Nodes (10): decode_route_entries(), encode_route_entries(), load_routes_from_dht(), publish_route_to_dht(), RouteEntry, Arc, KeyPair, Option (+2 more)

### Community 85 - "scan_loop"
Cohesion: 0.28
Nodes (11): decode_qr(), plugin_can_scan(), plugin_scan(), QRScannerPlugin, Option, Result, Self, String (+3 more)

### Community 86 - "oo"
Cohesion: 0.06
Nodes (34): App Pepper (`OO_APP_PEPPER`), Architecture, Archive Records (per-member DFLT chains), Boundary Guardrails, Build Verification, Compression, Contributing, Conversation Records — SMPL (+26 more)

### Community 87 - "routes_remote.rs"
Cohesion: 0.38
Nodes (11): RouteCache, CachedRoute, clear_route_cache(), evict_routes_for_identity(), handle_dead_remote_routes(), release_route_ids(), resolve_peer_routes(), route_cache() (+3 more)

### Community 88 - "crypto_biometric.rs"
Cohesion: 0.30
Nodes (12): parse_ffi_bool(), authenticate(), authenticate_async(), authenticate_sync(), BiometricPlugin, can_check(), canCheck(), plugin_authenticate() (+4 more)

### Community 89 - "send_prepared_signal"
Cohesion: 0.35
Nodes (11): prepare_outbound_signal(), prepare_outbound_signal_for_sender(), prepare_signal_bytes(), Arc, KeyPair, Option, Result, Vec (+3 more)

### Community 90 - "codec_unpack.rs"
Cohesion: 0.22
Nodes (15): compute_requires_rewrite(), decode_submodel(), normalize_message_order(), Fn, FnOnce, Option, Result, T (+7 more)

### Community 91 - ".new"
Cohesion: 0.12
Nodes (21): intern_model_id(), PendingOperation, Arc, Bytes, Into, Option, Result, Self (+13 more)

### Community 92 - "post_pairing_hydration"
Cohesion: 0.36
Nodes (10): default_platform_label(), device_id(), device_label(), ensure_device_label(), generate_device_id(), Arc, Option, Result (+2 more)

### Community 93 - "with_record_timeout"
Cohesion: 0.30
Nodes (11): read_subkey(), Bytes, Duration, F, KeyPair, Option, Result, SharedSecret (+3 more)

### Community 94 - "Concurrency Patterns & Safety"
Cohesion: 0.05
Nodes (40): Anti-Patterns, Concurrency Patterns & Safety, `CONV_MANAGER`, Cross-Platform Time, Decision matrix, GlobalSignal Safety, ❌ `Instant::now()` in cross-platform code, Internal/advanced: manual lock acquisition (+32 more)

### Community 96 - "DHT Watch System — Architecture"
Cohesion: 0.17
Nodes (12): Conversation Change Handling, DHT Watch System — Architecture, Direct Peer Signaling Integration, Head-first cold open, Key Files, Lazy archive backfill, Overflow Recovery, Overview (+4 more)

### Community 97 - "Peer Signaling Architecture"
Cohesion: 0.12
Nodes (16): Conversation-Scoped Signal Model, Durability reminder, Key Files, Layouts, New data nudges, Peer Signaling Architecture, Read receipts, Receiving (+8 more)

### Community 98 - "hydrate_conversation"
Cohesion: 0.27
Nodes (10): JoinSet, await_hydration_results(), hydrate_all_conversations(), HydrationResult, Fn, FnOnce, HashSet, KeyPair (+2 more)

### Community 99 - "startup.rs"
Cohesion: 0.33
Nodes (10): AppBootstrapState, bootstrap_app(), hydrate_app_state_signals(), Display, Result, run_app_init(), run_local_init(), run_network_attach() (+2 more)

### Community 100 - "use_message_reload_on_meta_change"
Cohesion: 0.47
Nodes (10): Callback, Memo, Option, Signal, String, Vec, use_initial_messages_load(), use_message_reload_on_meta_change() (+2 more)

### Community 101 - "refresh_sync_status"
Cohesion: 0.15
Nodes (19): mark_sync_processing_finished(), mark_sync_processing_started(), refresh_sync_status(), Self, SyncPhase, bulk_dead_letter_op(), dismiss_all_dead_letters(), dismiss_from_dead_letter() (+11 more)

### Community 102 - "show_deep_link_toast"
Cohesion: 0.28
Nodes (8): MountedData, ConversationView(), MessageBubble(), Arc, Element, Option, String, scroll_messages_to_bottom()

### Community 103 - "queue_policy.rs"
Cohesion: 0.28
Nodes (5): Default, Option, Self, set_training_idle(), TrainingState

### Community 104 - "Child Record Registry Pattern"
Cohesion: 0.22
Nodes (9): Structured Training Corpus, CompressionDomain (Structured/Plain), Trainer, Child Record Registry Pattern, CrdtModel Trait, Currently Registered Children, FeatureId, How It Works (+1 more)

### Community 105 - "Compression System Architecture"
Cohesion: 0.13
Nodes (15): Blob Framing, Compression Domains, Compression Flow, Compression System Architecture, Constants Reference, Cross-Device Dictionary Sync (`dict_sync.rs`), Decompression Flow, Dictionary Registry (+7 more)

### Community 106 - "call_string_no_args"
Cohesion: 0.42
Nodes (9): JNIEnv, JValueOwned, call_string_no_args(), call_string_with_str_arg(), decode_string_result(), load_activity_plugin(), GlobalRef, Result (+1 more)

### Community 107 - "helpers.rs"
Cohesion: 0.08
Nodes (24): RouterConfig, ActiveRouter(), Element, clear_deep_link_toast(), DeepLinkToast(), DeepLinkToastData, Arc, Element (+16 more)

### Community 108 - "QRScannerPlugin.swift"
Cohesion: 0.28
Nodes (6): AppKit, AVFoundation, Foundation, LocalAuthentication, UIKit, Vision

### Community 109 - "map_bounded"
Cohesion: 0.46
Nodes (6): AppState, pack_app_state(), Result, String, Vec, unpack_app_state()

### Community 110 - "lib.rs"
Cohesion: 0.39
Nodes (7): Java_dev_dioxus_main_MainActivity_notifyAppActivityChanged(), Java_dev_dioxus_main_MainActivity_notifyDeepLinkChanged(), notify_activity_changed(), oo_notify_app_activity_changed(), oo_notify_deep_link_changed(), EnvUnowned, JObject

### Community 111 - "config.rs"
Cohesion: 0.39
Nodes (8): PathBuf, android_app_files_dir(), android_runtime_files_dir(), get_base_dir(), resolve_base_dir(), Option, Path, String

### Community 112 - "share.rs"
Cohesion: 0.39
Nodes (8): SharePlugin, copy_to_clipboard(), download_bytes(), init_share_plugin(), native_copy_text(), native_share_text_and_image(), Option, share_text_and_image()

### Community 113 - "placeholder.rs"
Cohesion: 0.22
Nodes (6): Calendar(), Element, Calls(), Element, Placeholder(), Element

### Community 114 - "crypto_biometric_android.rs"
Cohesion: 0.36
Nodes (7): authenticate(), BiometricPlugin, canCheck(), GlobalRef, Result, Self, String

### Community 115 - ".swizzle"
Cohesion: 0.36
Nodes (5): AnyClass, IMP, DeepLinkRuntime, Bool, Selector

### Community 117 - "merge_under_lock"
Cohesion: 0.29
Nodes (7): LoadFn, MergeFn, SaveFn, merge_under_lock(), Option, R, Result

### Community 118 - "String"
Cohesion: 0.33
Nodes (5): BiometricPlugin, SendableBox, Bool, String, NSObject

### Community 119 - ".new"
Cohesion: 0.36
Nodes (6): DeepLinkPlugin, pendingUrl(), GlobalRef, Result, Self, String

### Community 120 - "queries.rs"
Cohesion: 0.33
Nodes (5): App(), FontFace(), Element, Option, sync_root_data_theme()

### Community 121 - "DHT Record Architecture"
Cohesion: 0.11
Nodes (18): Adding a New Feature with DHT Storage, Conversation Records — SMPL Architecture, Design Principles, DHT Record Architecture, Identity Record — `DFLT(16)`, Key Source Files, Overview, Record Lifecycle (+10 more)

### Community 122 - "spawn_blocking"
Cohesion: 0.11
Nodes (19): ErrorContext, IoError, ErrorToast(), Element, block_on_winrt(), format_relative_time(), format_relative_time_at(), format_uptime() (+11 more)

### Community 123 - ".setupUI"
Cohesion: 0.43
Nodes (6): ChatList(), ContactAvatar(), ContactFilter, matches_filter(), Arc, Element

### Community 124 - "time.rs"
Cohesion: 0.33
Nodes (10): NaiveDate, age_years(), date_to_input(), date_to_yyyymmdd(), format_local_ymdhm_from_millis(), input_to_date(), Option, String (+2 more)

### Community 125 - "PasswordChange"
Cohesion: 0.29
Nodes (6): confirm_password_error(), PasswordChange(), Element, Option, ReadSignal, String

### Community 126 - "ExportSection"
Cohesion: 0.29
Nodes (6): ExportMode, ExportSection(), Element, Option, Signal, String

### Community 127 - "BiometricPlugin"
Cohesion: 0.40
Nodes (3): BiometricManager, BiometricPlugin, String

### Community 128 - "Sync Pipeline Architecture"
Cohesion: 0.12
Nodes (16): Auto-Compaction, Conversation Sync Functions (`chat/record/feed_sync.rs`), Dual-Format Storage, Dual-Format Storage & Auto-Compaction, For child-record models (preferred — use `CrdtModel`):, For non-model ops (identity subkeys, conversation ops, etc.):, How to Add a New Sync Operation Type, Important Invariants (+8 more)

### Community 129 - "UI Conventions"
Cohesion: 0.15
Nodes (12): Anti-patterns to avoid, DaisyUI (Current Best Practices), Dialogs & Overlays, Guidance, Native CSS & HTML First, Page Text Sizing Convention, Patterns to prefer, Setup (+4 more)

### Community 130 - "devDependencies"
Cohesion: 0.33
Nodes (5): devDependencies, daisyui, @iconify-json/heroicons, @iconify-json/line-md, @iconify/tailwind4

### Community 131 - "BiometricToggle"
Cohesion: 0.33
Nodes (5): BiometricToggle(), Element, Memo, ReadSignal, String

### Community 132 - "QrShareCard"
Cohesion: 0.40
Nodes (5): QrShareCard(), Bytes, Element, Option, String

### Community 133 - "with_async_lock_recovery"
Cohesion: 0.40
Nodes (5): LockResult, MutexGuard, T, with_async_lock_recovery(), with_lock_recovery()

### Community 134 - "Animated Logo Mark"
Cohesion: 0.50
Nodes (5): Animated Logo Mark, Project Header Banner (header.svg), Brand Color Palette (teal, red-orange, slate), Crossing Teal and Red Lines Motif, Stylized Orange Figure Mark

### Community 135 - "DeepLinkPlugin.kt"
Cohesion: 0.50
Nodes (3): DeepLinkPlugin, String, setPendingUrl()

### Community 137 - "ChatConversation"
Cohesion: 0.50
Nodes (4): Chat(), ChatConversation(), Element, String

### Community 138 - "PageNotFound"
Cohesion: 0.40
Nodes (4): PageNotFound(), Element, String, Vec

### Community 139 - "decode_rgba"
Cohesion: 0.70
Nodes (4): decode_rgba(), pick_file_and_decode(), Option, String

### Community 140 - "generate"
Cohesion: 0.50
Nodes (3): generate(), Path, Result

### Community 141 - "Java_dev_dioxus_main_MainActivity_initVeilidAndroid"
Cohesion: 0.50
Nodes (3): Java_dev_dioxus_main_MainActivity_initVeilidAndroid(), EnvUnowned, JObject

### Community 142 - "Flow in Detail"
Cohesion: 0.20
Nodes (10): 1. Local Save, 2. Enqueue, 3. Notify, 4. Drain Loop, 5. Handler Context Construction, 6. Operation Dispatch, 7. Retry, 8. Dead Letter Queue (DLQ) (+2 more)

### Community 143 - "Illustrated Character Figure"
Cohesion: 1.00
Nodes (3): Illustrated Character Figure, 404 Page Not Found Error, 404 Not Found Vector Illustration

### Community 178 - "dispatch.rs"
Cohesion: 0.33
Nodes (10): NodeId, authenticate_conversation_signal(), AuthenticatedConversationSignal, derive_sender_identity(), handle_app_message(), handle_conversation_invite_signal(), Arc, Option (+2 more)

### Community 179 - "add_contact"
Cohesion: 0.40
Nodes (5): hydrate_conversation(), Arc, KeyPair, Result, Semaphore

### Community 180 - "conv_target_and_local"
Cohesion: 0.17
Nodes (21): build_head_page(), load_roster(), resolve_head_and_meta(), KeyPair, Result, SharedSecret, T, sync_conv_feed() (+13 more)

### Community 181 - "handle_add_contact_result"
Cohesion: 0.40
Nodes (4): persist_theme_guest(), Element, ThemeDropdown(), spawn()

### Community 182 - "async_utils.rs"
Cohesion: 0.50
Nodes (3): AVCaptureConnection, AVCaptureOutput, CMSampleBuffer

### Community 186 - "DhtSubkey"
Cohesion: 0.32
Nodes (8): Clone, CrdtModel, DhtSubkey, Default, Hydrate, Reconcile, Send, Sized

### Community 189 - "Dictionary Training Pipeline"
Cohesion: 0.33
Nodes (6): Dictionary Training Pipeline, Stage 1: Pattern Extraction (`patterns.rs`), Stage 2: Sample Collection (`samples.rs`), Stage 3: Training Queue (`training_queue.rs`), Stage 4: Trainer (`trainer.rs`), Stage 5: Dictionary Swap (`codec.rs`)

### Community 190 - "Encryption Pipeline"
Cohesion: 0.33
Nodes (6): CompressionDomain, Encryption Pipeline, Read Path, SharedSecret Derivation, Store Variants, Write Path

## Knowledge Gaps
- **228 isolated node(s):** `PackageDescription`, `LocalAuthentication`, `ObjectiveC.runtime`, `AVFoundation`, `Vision` (+223 more)
  These have ≤1 connection - possible missing edges or undocumented components.
- **64 thin communities (<3 nodes) omitted from report** — run `graphify query` to explore isolated nodes.

## Suggested Questions
_Questions this graph is uniquely positioned to answer:_

- **Why does `report_nonfatal()` connect `storage.rs` to `AggregatedPatterns`, `UserCtx`, `modal_dialog.rs`, `IdentityContext`, `store.rs`, `QrScannerOverlay`, `SyncQueue`, `auth.rs`, `manager.rs`, `deep_link.rs`, `spawn`, `load_member_updates`, `report_overlay_error`, `conversation.rs`, `.drop`, `PendingOperation`, `build_local_user`, `ValueChangeIngress`, `do_send_message`, `rebuild.rs`, `dispatch.rs`, `SessionGuard`, `RecordKey`, `load_and_set_messages`, `MessagePage`, `ParticipantFeedMeta`, `snapshots_index.rs`, `write_archive_page`, `snapshots.rs`, `LatestAttemptController`, `pending_invites.rs`, `share_urls.rs`, `share_wasm.rs`, `password.rs`, `report_nonfatal`, `routes.rs`, `pending_archives.rs`, `routes_remote.rs`, `crypto_biometric.rs`, `send_prepared_signal`, `hydrate_conversation`, `use_message_reload_on_meta_change`, `refresh_sync_status`, `helpers.rs`, `share.rs`, `queries.rs`, `.setupUI`, `PasswordChange`, `ExportSection`?**
  _High betweenness centrality (0.247) - this node is a cross-community bridge._
- **Why does `RecordKey` connect `record.rs` to `UserCtx`, `IdentityContext`, `encryption.rs`, `recompression.rs`, `store.rs`, `PeerSignal`, `manager.rs`, `spawn`, `get_veilid_api`, `load_member_updates`, `report_overlay_error`, `SyncPointers`, `build_local_user`, `hooks.rs`, `ValueChangeIngress`, `wire_io.rs`, `dispatch.rs`, `add_contact`, `conv_target_and_local`, `RecordKey`, `load_and_set_messages`, `ParticipantFeedMeta`, `write_archive_page`, `pending_invites.rs`, `store_trait.rs`, `pending_archives.rs`, `send_prepared_signal`, `with_record_timeout`?**
  _High betweenness centrality (0.114) - this node is a cross-community bridge._
- **Why does `spawn()` connect `handle_add_contact_result` to `AggregatedPatterns`, `UserCtx`, `PinGate`, `modal_dialog.rs`, `samples.rs`, `SyncQueue`, `PeerSignal`, `manager.rs`, `spawn`, `load_member_updates`, `.drop`, `.new`, `hooks.rs`, `ValueChangeIngress`, `dispatch.rs`, `OnboardingDraft`, `RecordKey`, `snapshots.rs`, `LatestAttemptController`, `phase.rs`, `password.rs`, `MainActivity`, `startup.rs`, `refresh_sync_status`, `show_deep_link_toast`, `helpers.rs`, `queries.rs`, `spawn_blocking`, `PasswordChange`?**
  _High betweenness centrality (0.113) - this node is a cross-community bridge._
- **Are the 106 inferred relationships involving `report_nonfatal()` (e.g. with `App()` and `finalize_conversation_bootstrap()`) actually correct?**
  _`report_nonfatal()` has 106 INFERRED edges - model-reasoned connections that need verification._
- **What connects `PackageDescription`, `LocalAuthentication`, `ObjectiveC.runtime` to the rest of the system?**
  _249 weakly-connected nodes found - possible documentation gaps or missing edges._
- **Should `codec.rs` be split into smaller, more focused modules?**
  _Cohesion score 0.06591760299625468 - nodes in this community are weakly interconnected._
- **Should `AggregatedPatterns` be split into smaller, more focused modules?**
  _Cohesion score 0.050774526678141134 - nodes in this community are weakly interconnected._