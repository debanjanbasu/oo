# Graph Report - oo  (2026-07-19)

## Corpus Check
- 241 files · ~125,875 words
- Verdict: corpus is large enough that graph structure adds value.

## Summary
- 3009 nodes · 6778 edges · 196 communities (173 shown, 23 thin omitted)
- Extraction: 89% EXTRACTED · 11% INFERRED · 0% AMBIGUOUS · INFERRED: 773 edges (avg confidence: 0.8)
- Token cost: 0 input · 0 output

## Graph Freshness
- Built from commit: `cd245618`
- Run `git rev-parse HEAD` and compare to check if the graph is stale.
- Run `graphify update .` after code changes (no API cost).

## Community Hubs (Navigation)
- Data Compression and Codecs
- Cap'n Proto Serialization
- Session and Auth State
- Chat Typing Indicators
- Conversation Archive Backfill
- Contact Bootstrap Management
- Cryptographic Key Derivation
- Veilid API and Updates
- Data Export and Retention
- Conversation Roster Hydration
- Local Conversation Models
- Android JNI Plugin
- Conversation Invite Processing
- User Storage Operations
- Build System Metadata
- DHT Schema and Routing
- Member Update Synchronization
- App State Sync
- Data Reconciliation Traits
- LruCache Sample Collection
- Module Build Inputs
- Activity Bar UI
- Database Cleanup Utilities
- DHT Record Keys
- Local Authentication Session
- Dead Letter Storage
- Operation Index Management
- Apple Native Build
- Operation Dispatch Registry
- Contact Share URLs
- Deep Link Routing
- Table Database Cache
- Conversation Metadata UI
- Conversation Watcher Updates
- TOTP Token Calculation
- Value Change Dispatcher
- Device Pairing Flow
- App Worker Spawning
- Index Rebuild Logic
- Session Guard Utilities
- Web QR Scanning
- Wire Protocol IO
- Android Biometric Plugin
- Value Change Ingress
- Peer Signal Verification
- Device ID and Routes
- Archive Page Rotation
- Native Share Plugin
- Sync Security Context
- Snapshot Index Management
- User Context Management
- Conversation Manifest Management
- Add Contact Logic
- Async Error Utilities
- Contact List Management
- Profile Validation UI
- Conversation Data Decoding
- iOS QR Capture
- Table Recompression Cycle
- Coalesced Job Queue
- Session Scoped Epochs
- Swift Target Dependencies
- Swift Plugin Descriptions
- Wasm Share Plugin
- Member Update Loading
- Zstd Dictionary Trainer
- TOTP UI Components
- iOS Deep Link Plugin
- Packed Operation Handling
- User Account Properties
- Sample Data Generation
- System Architecture Overview
- Windows QR Scanner
- Community 74
- Community 75
- Identity Context Management
- Identity Sync Operations
- Community 78
- Schema Build Script
- Network Activity Panels
- Community 81
- Dead Letter Resolution
- Linux QR Scanner
- App Startup Bootstrap
- Network Attachment Status
- Login and Signup UI
- Community 87
- Community 88
- Operation Queue Policy
- Navigation Layout UI
- Modal Dialog Management
- Training Metadata Management
- Hydration Progress Tracking
- macOS QR Scanner
- Chat Pattern Extraction
- Onboarding Data Validation
- Community 97
- Date and Time Formatting
- User Identity Models
- Dictionary DHT Sync
- Community 101
- helpers.rs
- feed_sync.rs
- report_overlay_error
- scan_loop
- IdentityContext
- Conversation Index Persistence
- load_member_updates
- iOS Biometric Plugin
- iOS Share Plugin
- Android Activity JNI
- hydrate_paired_conversations
- with_record_timeout
- startup.rs
- use_message_reload_on_meta_change
- dispatch.rs
- conv_target_and_local
- iOS Runtime Swizzling
- use_totp_second_tick
- create_identity
- map_bounded
- Chat List Filtering
- scroll_messages_to_bottom
- lib.rs
- config.rs
- placeholder.rs
- .generate
- crypto_biometric_android.rs
- UpdateIngress
- load_failed_hydrations
- TotpToken
- Frontend Dependencies
- .new
- queries.rs
- NSObject
- now_epoch_millis
- chat_list.rs
- ExportSection
- TotpAlgorithm
- hydrate_conversation
- BiometricToggle
- QrShareCard
- with_async_lock_recovery
- Route
- ChatConversation
- PageNotFound
- decode_rgba
- generate
- DeepLinkPlugin.kt
- QRScannerPlugin
- Android Build Config
- Module Root
- Swift Package Definition
- Module Root
- Module Root
- Module Root
- Module Root
- About Page Component
- Swift Bridge Header
- Module Root
- System Configuration
- Community 181
- Community 187
- Community 189
- Community 190
- Community 191
- Community 192
- Community 193
- Vec
- Community 195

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
- `hydrate_or_refresh_roster()` --calls--> `clear_unread_for_conversation()`  [INFERRED]
  src/chat/message_send_cold_open.rs → src/chat/message_send_flow.rs
- `touch_last_feed_update()` --calls--> `now_epoch_millis()`  [INFERRED]
  src/chat/models/conversation.rs → src/helpers/async_utils.rs
- `init_indexes()` --calls--> `seed_next_id()`  [INFERRED]
  src/sync/pending_ops/rebuild.rs → src/models/pending_operation.rs
- `download_bytes()` --calls--> `report_nonfatal()`  [INFERRED]
  src/platform/share_wasm.rs → src/storage/background_errors.rs

## Import Cycles
- 1-file cycle: `src/helpers/crypto/hash.rs -> src/helpers/crypto/hash.rs`

## Communities (196 total, 23 thin omitted)

### Community 0 - "Data Compression and Codecs"
Cohesion: 0.07
Nodes (77): RwReadGuard, RwWriteGuard, activate_dict_version(), add_dict_version(), compress_blocking(), compress_plain_blocking(), compress_structured_blocking(), compress_structured_with_snapshot_blocking() (+69 more)

### Community 1 - "Cap'n Proto Serialization"
Cohesion: 0.06
Nodes (56): cancel_contact_queue_work(), canceled_contact_key(), cleanup_local_conversation_state(), clear_contact_work_cancellation(), contact_ready_for_bootstrap(), contact_work_canceled(), enqueue_invite_retry(), finalize_conversation_bootstrap() (+48 more)

### Community 2 - "Session and Auth State"
Cohesion: 0.11
Nodes (23): AtomicU64, report_nonfatal_with_severity(), Display, clear_account_deleted(), deleted_account_tombstones(), execute_lane(), ExecuteOutcome, get_sync_queue() (+15 more)

### Community 3 - "Chat Typing Indicators"
Cohesion: 0.06
Nodes (58): add_contact(), add_contact_from_input(), ChatInputError, normalize_contact_parts(), parse_contact_input(), Error, Result, String (+50 more)

### Community 4 - "Conversation Archive Backfill"
Cohesion: 0.10
Nodes (54): cached_device_wrap_key(), cleanup_account_tables(), cleanup_device_rows_if_no_users_remain(), cleanup_nonfatal(), cleanup_username_tables(), delete_all_user_data(), delete_dual_format_rows_nonfatal(), delete_table_row_nonfatal() (+46 more)

### Community 5 - "Contact Bootstrap Management"
Cohesion: 0.06
Nodes (36): LatestAttemptController, FnOnce, Option, Signal, use_latest_attempt_controller(), Signal, use_countdown(), AuthStatus (+28 more)

### Community 6 - "Cryptographic Key Derivation"
Cohesion: 0.30
Nodes (20): AsyncCryptoSystemGuard, CryptoSystemGuard, app_pepper(), crypto_system_sync(), decrypt_with_nonce(), derive_conversation_secret(), derive_dht_secret_from_hash(), derive_dht_secret_from_password() (+12 more)

### Community 7 - "Veilid API and Updates"
Cohesion: 0.10
Nodes (42): collect_fields(), mark_account_deleted(), active_identity(), active_username(), admit_user(), apply_pending_local_auth(), apply_remembered_session_effect(), AuthOutcome (+34 more)

### Community 8 - "Data Export and Retention"
Cohesion: 0.05
Nodes (36): 1. Dioxus — New Features Available, 1A. `use_action` hook (HIGH PRIORITY), 1B. `use_set_compare` hook (MEDIUM PRIORITY), 1C. `dioxus-stores` package (MEDIUM PRIORITY), 1D. `use_waker` hook (LOW PRIORITY), 1E. `use_hook_did_run` (LOW — hook authors only), 1F. Other Notable Changes in Pinned Rev, 2. Veilid — New Features Available (+28 more)

### Community 9 - "Conversation Roster Hydration"
Cohesion: 0.10
Nodes (19): EncryptedKeypair, pack_user(), Arc, Bytes, Default, Into, KeyPair, Option (+11 more)

### Community 10 - "Local Conversation Models"
Cohesion: 0.14
Nodes (45): DHTRecordDescriptor, DHTRecordReport, DHTReportScope, DHTSchema, cached_routing_context(), clear_routing_context(), close_record(), compress_and_encrypt() (+37 more)

### Community 11 - "Android JNI Plugin"
Cohesion: 0.42
Nodes (9): JNIEnv, JValueOwned, call_string_no_args(), call_string_with_str_arg(), decode_string_result(), load_activity_plugin(), GlobalRef, Result (+1 more)

### Community 12 - "Conversation Invite Processing"
Cohesion: 0.23
Nodes (18): CryptoKind, encode_signal(), from_bytes(), key_from_wire(), key_to_wire(), public_key_from_wire(), public_key_to_wire(), KeyPair (+10 more)

### Community 13 - "User Storage Operations"
Cohesion: 0.05
Nodes (70): Builder, Empty, MigrationFn, MigrationKey, Reader, AggregatedPatterns, HashMap, Result (+62 more)

### Community 14 - "Build System Metadata"
Cohesion: 0.21
Nodes (11): AtomicUsize, lock_store(), LockRegistry, registry(), Arc, HashMap, Mutex, OwnedMutexGuard (+3 more)

### Community 15 - "DHT Schema and Routing"
Cohesion: 0.13
Nodes (21): PendingOperation, Arc, Option, String, DeadLetterLane, dedup_key_for(), Indexes, insert_username_id() (+13 more)

### Community 17 - "Member Update Synchronization"
Cohesion: 0.27
Nodes (10): JoinSet, await_hydration_results(), hydrate_all_conversations(), HydrationResult, Fn, FnOnce, HashSet, KeyPair (+2 more)

### Community 18 - "App State Sync"
Cohesion: 0.12
Nodes (31): accept_pending_invite_by_key(), clear_pending_invites(), deferred_pending_invites(), handle_conversation_invite(), handle_conversation_invite_ack(), insert_deduped(), insert_pending_invite_signal(), pending_invite_snapshot() (+23 more)

### Community 20 - "LruCache Sample Collection"
Cohesion: 0.09
Nodes (34): NonZeroUsize, ChatPattern, extract_chat_pattern(), extract_emojis(), extract_structured_pattern(), is_emoji_char(), is_emoji_modifier(), HashMap (+26 more)

### Community 21 - "Module Build Inputs"
Cohesion: 0.15
Nodes (26): cancel_all_watches(), cancel_and_close(), compute_remote_subkeys(), ConversationManager, open_and_watch(), read_manager(), reestablish_watches(), renew_watch() (+18 more)

### Community 22 - "Activity Bar UI"
Cohesion: 0.18
Nodes (18): CryptoMap, clear_all_sessions(), clear_session_crypto(), get_session_crypto(), get_session_dht_secret(), read_map(), Drop, KeyPair (+10 more)

### Community 23 - "Database Cleanup Utilities"
Cohesion: 0.09
Nodes (22): apply_typing_from_peer(), bump_conversation_list_version(), clear_typing_from_peer(), ConversationEntry, ConversationIndex, ConversationMetaSnapshot, mutate_entry(), pack_conversation_index() (+14 more)

### Community 24 - "DHT Record Keys"
Cohesion: 0.12
Nodes (16): Err, Formatter, ChildPointer, FeatureId, Arc, Display, From, FromStr (+8 more)

### Community 25 - "Local Authentication Session"
Cohesion: 0.13
Nodes (27): CryptoSystem, PendingSlot, build_remembered_session_effect(), clear_pending_local_auth(), stage_local_auth(), clear_pending(), generate_account_id(), load_guest_theme_opt() (+19 more)

### Community 26 - "Dead Letter Storage"
Cohesion: 0.12
Nodes (25): delete_all_for_user(), Result, complete(), completion_marker(), dedup_lock_key(), delete_row(), delete_row_or_mark_cleanup(), enqueue() (+17 more)

### Community 27 - "Operation Index Management"
Cohesion: 0.16
Nodes (24): consume_pending_action(), DeepLinkAction, DeepLinkOwner, DeepLinkPlugin, DeepLinkRoute, has_pending_action(), parse_action(), pending_action_guard() (+16 more)

### Community 28 - "Apple Native Build"
Cohesion: 0.16
Nodes (20): debounce_notify(), DirtyChangeDispatcher, DispatchJob, enqueue(), handle_change(), init(), merge_pending_change(), needs_forced_resync() (+12 more)

### Community 29 - "Operation Dispatch Registry"
Cohesion: 0.09
Nodes (37): HandlerFn, LaneKey, DeadLetterActions(), DeadLetterTimelineRow(), format_scheduled(), PendingTimelineRow(), Cow, Element (+29 more)

### Community 31 - "Deep Link Routing"
Cohesion: 0.15
Nodes (24): apply_member_updates(), handle_conversation_change(), handle_conversation_change_inner(), handle_conversation_change_loaded(), load_owner_updates_for_change(), plan_member_changes(), Arc, HashMap (+16 more)

### Community 32 - "Table Database Cache"
Cohesion: 0.14
Nodes (29): cache_key_hash(), decode_dict_payload_blocking(), delete(), invalidate_write_cache(), is_cached_unchanged(), load_dict_opt(), load_opt(), lock_row() (+21 more)

### Community 33 - "Conversation Metadata UI"
Cohesion: 0.19
Nodes (16): BTreeMap, ConversationKeyRing, ConversationKind, ConversationManifest, ConversationRoster, ConvSubkey, KeyRingEntry, MemberEntry (+8 more)

### Community 34 - "Conversation Watcher Updates"
Cohesion: 0.28
Nodes (6): AppKit, AVFoundation, Foundation, LocalAuthentication, UIKit, Vision

### Community 35 - "TOTP Token Calculation"
Cohesion: 0.22
Nodes (10): now_epoch_secs(), pack_totp_list(), HashMap, Result, String, Vec, TotpTokenData, TotpTokenList (+2 more)

### Community 36 - "Value Change Dispatcher"
Cohesion: 0.12
Nodes (20): AppState, pack_app_state(), Result, String, Vec, unpack_app_state(), NavItemData, NavItemId (+12 more)

### Community 37 - "Device Pairing Flow"
Cohesion: 0.15
Nodes (19): mark_sync_processing_finished(), mark_sync_processing_started(), refresh_sync_status(), Self, SyncPhase, bulk_dead_letter_op(), dismiss_all_dead_letters(), dismiss_from_dead_letter() (+11 more)

### Community 39 - "Index Rebuild Logic"
Cohesion: 0.16
Nodes (23): insert_sorted_message(), FeedMessage, generate_msg_id(), hydrate(), message_dedup_key(), message_seq_bounds(), message_sort_key(), MessageDedupKey (+15 more)

### Community 40 - "Session Guard Utilities"
Cohesion: 0.15
Nodes (20): generate_share(), normalize_pairing_input(), pair_attempt_matches_current(), pair_device(), pair_error_message(), PairAttempt, PairDeviceError, Pairing() (+12 more)

### Community 41 - "Web QR Scanning"
Cohesion: 0.18
Nodes (20): RecvError, Self, handle_attachment(), handle_network(), F, Option, Receiver, Result (+12 more)

### Community 42 - "Wire Protocol IO"
Cohesion: 0.15
Nodes (19): ChatContact, ContactList, ContactStatus, hydrate(), pack_contact_list(), reconcile(), Arc, D (+11 more)

### Community 43 - "Android Biometric Plugin"
Cohesion: 0.31
Nodes (12): MediaCapture, decode_qr(), init_capture(), plugin_can_scan(), plugin_scan(), QRScannerPlugin, Option, Result (+4 more)

### Community 44 - "Value Change Ingress"
Cohesion: 0.17
Nodes (20): decode_route_entries(), encode_route_entries(), load_routes_from_dht(), publish_route_to_dht(), RouteEntry, Arc, KeyPair, Option (+12 more)

### Community 45 - "Peer Signal Verification"
Cohesion: 0.25
Nodes (20): cache_get(), cache_put(), cache_remove(), cache_remove_all_for_account(), delete_all_for_account(), delete_for_account(), load(), load_for_account() (+12 more)

### Community 46 - "Device ID and Routes"
Cohesion: 0.38
Nodes (11): RouteCache, CachedRoute, clear_route_cache(), evict_routes_for_identity(), handle_dead_remote_routes(), release_route_ids(), resolve_peer_routes(), route_cache() (+3 more)

### Community 47 - "Archive Page Rotation"
Cohesion: 0.36
Nodes (5): AnyClass, IMP, DeepLinkRuntime, Bool, Selector

### Community 48 - "Native Share Plugin"
Cohesion: 0.23
Nodes (20): clear_unread_for_conversation(), ConversationLoadState, do_send_message(), enqueue_and_signal(), key_is_current(), load_all_feed_messages(), load_feed_messages_since(), load_peer_keys_for_conversation() (+12 more)

### Community 49 - "Sync Security Context"
Cohesion: 0.22
Nodes (17): should_squash(), build_rebuilt_indexes(), cleanup_rebuild_rows(), init_indexes(), prune_dedup_rebuild_rows(), prune_shadowed_rebuild_rows(), QueuedRow, RebuildState (+9 more)

### Community 50 - "Snapshot Index Management"
Cohesion: 0.39
Nodes (8): SharePlugin, copy_to_clipboard(), download_bytes(), init_share_plugin(), native_copy_text(), native_share_text_and_image(), Option, share_text_and_image()

### Community 51 - "User Context Management"
Cohesion: 0.16
Nodes (14): CoalescedEntry, CoalescedEntry<T>, CoalescedJob, CoalescedState, CoalescedState<K, T>, EnqueueResult, Default, FnOnce (+6 more)

### Community 52 - "Conversation Manifest Management"
Cohesion: 0.32
Nodes (8): Clone, CrdtModel, DhtSubkey, Default, Hydrate, Reconcile, Send, Sized

### Community 53 - "Add Contact Logic"
Cohesion: 0.27
Nodes (19): bump_watch_generation(), ChatStore, current_watch_generation(), do_send_typing(), local_identity_key(), Callback, Memo, Option (+11 more)

### Community 54 - "Async Error Utilities"
Cohesion: 0.19
Nodes (10): ErrorContext, ErrorToast(), Element, format_relative_time(), format_relative_time_at(), format_uptime(), js_sleep(), Cow (+2 more)

### Community 55 - "Contact List Management"
Cohesion: 0.29
Nodes (7): LoadFn, MergeFn, SaveFn, merge_under_lock(), Option, R, Result

### Community 56 - "Profile Validation UI"
Cohesion: 0.18
Nodes (18): CompleteSetupButton(), PostRegister(), PostRegisterCatchAll(), Element, Option, Signal, String, Vec (+10 more)

### Community 57 - "Conversation Data Decoding"
Cohesion: 0.13
Nodes (14): App(), FontFace(), Element, spawn_recompressor(), spawn_trainer(), Option, sync_root_data_theme(), advance_epoch() (+6 more)

### Community 58 - "iOS QR Capture"
Cohesion: 0.22
Nodes (9): AVCaptureSession, AVCaptureVideoDataOutputSampleBufferDelegate, AVCaptureVideoPreviewLayer, QRCaptureController, NSLayoutXAxisAnchor, NSLayoutYAxisAnchor, NSView, PlatformView (+1 more)

### Community 59 - "Table Recompression Cycle"
Cohesion: 0.20
Nodes (14): is_watched_conversation(), force_resync_value_change(), handle_value_change(), is_local_value_change(), Arc, HashMap, Mutex, Notify (+6 more)

### Community 60 - "Coalesced Job Queue"
Cohesion: 0.30
Nodes (16): backfill_conversation_archives(), load_archive_chain(), load_archive_messages(), merge_archive_messages(), merge_loaded_archive_messages(), HydrationBudget, Option, Result (+8 more)

### Community 61 - "Session Scoped Epochs"
Cohesion: 0.28
Nodes (18): create_directory_entry(), create_identity_record(), derive_dht_secret(), ensure_child_record(), reencrypt_subkeys(), resolve_child_key_for_id(), Bytes, KeyPair (+10 more)

### Community 62 - "Swift Target Dependencies"
Cohesion: 0.22
Nodes (17): DecodeError, decode_plaintext(), decrypt_pairing_payload(), encode_plaintext(), extract_pairing_payload(), generate_pairing_payload(), pairing_key_material(), PairingError (+9 more)

### Community 63 - "Swift Plugin Descriptions"
Cohesion: 0.33
Nodes (17): MessagePage, ParticipantFeedMeta, apply_member_update(), apply_member_update_in_place(), archive_backfill_needed(), decode_remote_page(), maybe_backfill_member_archives(), member_can_merge() (+9 more)

### Community 64 - "Wasm Share Plugin"
Cohesion: 0.22
Nodes (14): Blob, ShareResult, best_effort(), copy_to_clipboard(), download_blob(), download_bytes(), E, Option (+6 more)

### Community 65 - "Member Update Loading"
Cohesion: 0.27
Nodes (17): build_head_hydration(), collect_messages(), decode_feed_meta(), HeadHydration, hydrate_conversation_heads(), load_conversation_head_state(), load_member_head_state(), LoadedConversationHeadState (+9 more)

### Community 66 - "Zstd Dictionary Trainer"
Cohesion: 0.19
Nodes (10): handle_new_data_signal(), handle_read_up_to_signal(), handle_stop_typing_signal(), handle_typing_signal(), F, Option, spawn_authenticated_conversation_signal(), PeerSignal (+2 more)

### Community 67 - "TOTP UI Components"
Cohesion: 0.20
Nodes (14): data_key(), deserialize_index(), index_key(), load_index(), next_snapshot_timestamp(), Result, Vec, serialize_index() (+6 more)

### Community 68 - "iOS Deep Link Plugin"
Cohesion: 0.20
Nodes (9): description, features, links, automerge, dioxus, veilid, zstd, tagline (+1 more)

### Community 69 - "Packed Operation Handling"
Cohesion: 0.29
Nodes (14): ColdOpenBackfill, has_archive_backfill(), hydrate_cold_open_conversation(), hydrate_or_refresh_roster(), load_and_set_messages(), OpenSignals, refresh_local_roster(), Memo (+6 more)

### Community 70 - "User Account Properties"
Cohesion: 0.22
Nodes (16): ArchiveIndex, String, Vec, SeqRange, archive_page_already_written(), create_archive_record(), create_archive_record_for_rotation(), estimated_automerge_size() (+8 more)

### Community 71 - "Sample Data Generation"
Cohesion: 0.15
Nodes (14): clear_deep_link_toast(), DeepLinkToast(), DeepLinkToastData, Arc, Element, String, show_deep_link_toast(), persist_theme_guest() (+6 more)

### Community 72 - "System Architecture Overview"
Cohesion: 0.04
Nodes (47): Anti-patterns to avoid, DaisyUI (Current Best Practices), Dialogs & Overlays, Guidance, Native CSS & HTML First, Page Text Sizing Convention, Patterns to prefer, Setup (+39 more)

### Community 73 - "Windows QR Scanner"
Cohesion: 0.10
Nodes (38): CanvasRenderingContext2d, Copy, Document, HtmlCanvasElement, KeyboardEvent, MediaStream, MouseEvent, QRScannerPlugin (+30 more)

### Community 74 - "Community 74"
Cohesion: 0.21
Nodes (16): apply_retention_policy(), build_identity_section(), create_model_snapshot(), format_age(), format_bytes(), load_and_pack(), RetentionConfirmModal(), Element (+8 more)

### Community 75 - "Community 75"
Cohesion: 0.39
Nodes (4): SendableStringBox, SharePlugin, String, UIViewController

### Community 76 - "Identity Context Management"
Cohesion: 0.19
Nodes (13): retention_rank(), append_snapshot_entry(), create_manual_snapshot(), delete_all_for_account(), delete_matching_keys(), list_snapshots(), maybe_compact(), RetentionPolicy (+5 more)

### Community 77 - "Identity Sync Operations"
Cohesion: 0.07
Nodes (52): AutomergeError, BackupSections, ReconcileError, ImportMergeModal(), ImportPasswordModal(), ImportSection(), restore_identity(), restore_section() (+44 more)

### Community 78 - "Community 78"
Cohesion: 0.29
Nodes (14): BackupSection, decode_payload(), decode_str(), encode_payload(), encode_str(), export_backup(), IdentityBackup, import_backup() (+6 more)

### Community 79 - "Schema Build Script"
Cohesion: 0.32
Nodes (12): compile_schemas(), hash_samples(), is_cached(), load_binary_samples(), load_samples(), main(), Option, Path (+4 more)

### Community 80 - "Network Activity Panels"
Cohesion: 0.30
Nodes (15): CachedEntry, pack_feed_meta(), pack_key_ring(), pack_local_conversation(), pack_manifest(), pack_message_page_parts(), pack_roster(), pack_with_cache() (+7 more)

### Community 81 - "Community 81"
Cohesion: 0.19
Nodes (10): connectionOptionURLString(), DeepLinkPlugin, firstURLString(), oo_notify_app_activity_changed(), oo_notify_deep_link_changed(), String, Void, NSObjectProtocol (+2 more)

### Community 82 - "Dead Letter Resolution"
Cohesion: 0.18
Nodes (26): report_nonfatal(), complete(), enqueue(), move_to_dead_letter(), Result, update_op(), FnOnce, R (+18 more)

### Community 83 - "Linux QR Scanner"
Cohesion: 0.22
Nodes (15): compute_requires_rewrite(), decode_submodel(), normalize_message_order(), Fn, FnOnce, Option, Result, T (+7 more)

### Community 84 - "App Startup Bootstrap"
Cohesion: 0.14
Nodes (13): confirm_password_error(), PasswordChange(), Element, Option, ReadSignal, String, confirm_pin_error(), PinChange() (+5 more)

### Community 85 - "Network Attachment Status"
Cohesion: 0.06
Nodes (39): AttachmentState, ActivityBar(), ActivityIcon, ActivitySummary, network_icon_class(), NetworkIcon, read_activity_summary(), Element (+31 more)

### Community 86 - "Login and Signup UI"
Cohesion: 0.17
Nodes (13): abandon_second_factor(), clear_session(), clear_user_scoped_ui_state(), complete_admission(), enter_biometric(), enter_second_factor(), mutate_authenticated_user(), Arc (+5 more)

### Community 87 - "Community 87"
Cohesion: 0.23
Nodes (15): build_local_user(), new_device_login(), NewDeviceLoginError, PendingDeviceLogin, persist_paired_app_state(), post_pairing_hydration(), pull_paired_child_records(), Arc (+7 more)

### Community 88 - "Community 88"
Cohesion: 0.20
Nodes (8): KeyPair, PublicKey, Result, Self, Signature, SenderProof, SignalTag, TryFrom

### Community 89 - "Operation Queue Policy"
Cohesion: 0.24
Nodes (7): DecodedLocalConversation, LocalConversation, Default, From, Self, SharedSecret, Vec

### Community 90 - "Navigation Layout UI"
Cohesion: 0.24
Nodes (13): BareMemberId, bootstrap_conversation_dht(), build_local_conversation(), KeyPair, Result, String, full_conversation_subkeys(), identity_to_member_id() (+5 more)

### Community 91 - "Modal Dialog Management"
Cohesion: 0.22
Nodes (12): normalize_ffi_result_string(), parse_ffi_bool_result(), E, Result, String, plugin_can_scan(), plugin_scan(), QRScannerPlugin (+4 more)

### Community 92 - "Training Metadata Management"
Cohesion: 0.24
Nodes (12): BackgroundError, ErrorSeverity, new_background_error(), push_background_error(), push_with_severity(), Future, Into, Option (+4 more)

### Community 93 - "Hydration Progress Tracking"
Cohesion: 0.28
Nodes (13): change_password(), exponential_cooldown_secs(), hash_pin(), PasswordChangeError, pin_status(), pin_status_from_state(), PinStatus, PinVerifyResult (+5 more)

### Community 94 - "macOS QR Scanner"
Cohesion: 0.34
Nodes (13): generate_structured_samples(), main(), Path, Result, String, Vec, sample_account_id(), sample_user_nonce() (+5 more)

### Community 95 - "Chat Pattern Extraction"
Cohesion: 0.83
Nodes (3): AVCaptureConnection, AVCaptureOutput, CMSampleBuffer

### Community 96 - "Onboarding Data Validation"
Cohesion: 0.07
Nodes (23): Bundle, Context, Intent, SharePlugin, MainActivity, compare_improvement(), enqueue_dict_publish(), load_base_samples() (+15 more)

### Community 97 - "Community 97"
Cohesion: 0.30
Nodes (12): parse_ffi_bool(), authenticate(), authenticate_async(), authenticate_sync(), BiometricPlugin, can_check(), canCheck(), plugin_authenticate() (+4 more)

### Community 98 - "Date and Time Formatting"
Cohesion: 0.33
Nodes (10): NaiveDate, age_years(), date_to_input(), date_to_yyyymmdd(), format_local_ymdhm_from_millis(), input_to_date(), Option, String (+2 more)

### Community 99 - "User Identity Models"
Cohesion: 0.30
Nodes (12): fetch_remote(), load_from_dht(), load_local(), merge_remote_into_local(), pull_and_merge(), Bytes, KeyPair, Result (+4 more)

### Community 100 - "Dictionary DHT Sync"
Cohesion: 0.34
Nodes (13): currentness_meta_key(), ensure_automerge_current(), load_automerge_current_marker(), load_snapshot_with_migration(), load_user_retention_policy(), queue_stale_snapshot_rewrite(), Option, Result (+5 more)

### Community 102 - "helpers.rs"
Cohesion: 0.17
Nodes (9): RouterConfig, ActiveRouter(), Element, GlitchText(), Element, ReadSignal, String, route_update_config() (+1 more)

### Community 103 - "feed_sync.rs"
Cohesion: 0.29
Nodes (12): build_head_page(), load_roster(), resolve_head_and_meta(), KeyPair, Result, SharedSecret, T, sync_conv_feed() (+4 more)

### Community 104 - "report_overlay_error"
Cohesion: 0.22
Nodes (12): handle_conversation_invite_signal(), report_overlay_error(), Into, String, handle_dht_change(), merge_and_notify(), pull_identity_children(), KeyPair (+4 more)

### Community 105 - "scan_loop"
Cohesion: 0.28
Nodes (11): decode_qr(), plugin_can_scan(), plugin_scan(), QRScannerPlugin, Option, Result, Self, String (+3 more)

### Community 106 - "IdentityContext"
Cohesion: 0.27
Nodes (6): IdentityContext, Arc, KeyPair, Result, Self, SharedSecret

### Community 107 - "Conversation Index Persistence"
Cohesion: 0.20
Nodes (8): CGImage, QRScannerPlugin, ResultBox, String, Void, Sendable, Task, VNDetectBarcodesRequest

### Community 108 - "load_member_updates"
Cohesion: 0.27
Nodes (11): MemberLoadResult, collect_member_updates(), decode_automerge(), load_member_updates(), load_owner_updates(), Bytes, HashMap, Option (+3 more)

### Community 109 - "iOS Biometric Plugin"
Cohesion: 0.35
Nodes (11): prepare_outbound_signal(), prepare_outbound_signal_for_sender(), prepare_signal_bytes(), Arc, KeyPair, Option, Result, Vec (+3 more)

### Community 110 - "iOS Share Plugin"
Cohesion: 0.08
Nodes (41): FormEvent, Rc, apply_pin_gate_view_state(), cooldown_remaining(), pending_user_matches(), PinError, PinGate(), PinGateViewState (+33 more)

### Community 111 - "Android Activity JNI"
Cohesion: 0.21
Nodes (7): intern_model_id(), Bytes, Into, Result, Self, Vec, seed_next_id()

### Community 112 - "hydrate_paired_conversations"
Cohesion: 0.26
Nodes (9): clear_hydration_status(), HydrationProgress, HydrationState, increment_hydration_completed(), increment_hydration_failed(), Option, set_hydration_started(), set_hydration_timed_out() (+1 more)

### Community 113 - "with_record_timeout"
Cohesion: 0.30
Nodes (11): read_subkey(), Bytes, Duration, F, KeyPair, Option, Result, SharedSecret (+3 more)

### Community 114 - "startup.rs"
Cohesion: 0.33
Nodes (10): AppBootstrapState, bootstrap_app(), hydrate_app_state_signals(), Display, Result, run_app_init(), run_local_init(), run_network_attach() (+2 more)

### Community 115 - "use_message_reload_on_meta_change"
Cohesion: 0.47
Nodes (10): Callback, Memo, Option, Signal, String, Vec, use_initial_messages_load(), use_message_reload_on_meta_change() (+2 more)

### Community 116 - "dispatch.rs"
Cohesion: 0.38
Nodes (9): NodeId, authenticate_conversation_signal(), AuthenticatedConversationSignal, derive_sender_identity(), handle_app_message(), Arc, Option, verify_claimed_signal_identity() (+1 more)

### Community 117 - "conv_target_and_local"
Cohesion: 0.38
Nodes (9): conv_sync_preamble(), conv_target_and_local(), conversation_secret(), ConvSyncCtx, F, KeyPair, Result, SharedSecret (+1 more)

### Community 118 - "iOS Runtime Swizzling"
Cohesion: 0.47
Nodes (9): account_prefix(), decode_value(), delete_all_pending_invites_for_account(), encode_value(), load_pending_invites_for_account(), Result, Vec, storage_key() (+1 more)

### Community 119 - "use_totp_second_tick"
Cohesion: 0.24
Nodes (9): Element, EventHandler, Memo, Option, Signal, shared_period(), TokenCard(), Totp() (+1 more)

### Community 120 - "create_identity"
Cohesion: 0.31
Nodes (9): create_identity(), dht_secret_for_username(), enqueue_create_identity(), reencrypt_subkeys(), Option, Result, SharedSecret, sync_pointers() (+1 more)

### Community 121 - "map_bounded"
Cohesion: 0.36
Nodes (8): I, map_bounded(), map_bounded_with_semaphore(), Arc, F, R, Semaphore, Vec

### Community 123 - "scroll_messages_to_bottom"
Cohesion: 0.28
Nodes (8): MountedData, ConversationView(), MessageBubble(), Arc, Element, Option, String, scroll_messages_to_bottom()

### Community 124 - "lib.rs"
Cohesion: 0.39
Nodes (7): Java_dev_dioxus_main_MainActivity_notifyAppActivityChanged(), Java_dev_dioxus_main_MainActivity_notifyDeepLinkChanged(), notify_activity_changed(), oo_notify_app_activity_changed(), oo_notify_deep_link_changed(), EnvUnowned, JObject

### Community 125 - "config.rs"
Cohesion: 0.39
Nodes (8): PathBuf, android_app_files_dir(), android_runtime_files_dir(), get_base_dir(), resolve_base_dir(), Option, Path, String

### Community 126 - "placeholder.rs"
Cohesion: 0.22
Nodes (6): Calendar(), Element, Calls(), Element, Placeholder(), Element

### Community 127 - ".generate"
Cohesion: 0.36
Nodes (7): render_webp(), Bytes, Result, Self, String, Vec, ShareableQrData

### Community 128 - "crypto_biometric_android.rs"
Cohesion: 0.36
Nodes (7): authenticate(), BiometricPlugin, canCheck(), GlobalRef, Result, Self, String

### Community 129 - "UpdateIngress"
Cohesion: 0.22
Nodes (9): Arc, AtomicBool, Option, Sender, VeilidAppMessage, VeilidRouteChange, VeilidStateAttachment, VeilidStateNetwork (+1 more)

### Community 130 - "load_failed_hydrations"
Cohesion: 0.50
Nodes (7): hydration_key(), load_failed_hydrations(), retry_failed_hydrations(), Result, String, Vec, store_failed_hydrations()

### Community 131 - "TotpToken"
Cohesion: 0.43
Nodes (7): parse_totp_uri(), Error, Result, String, TotpToken, TotpUriValidationError, validate_totp_uri_full()

### Community 132 - "Frontend Dependencies"
Cohesion: 0.20
Nodes (9): daisyui, @iconify-json/heroicons, @iconify-json/line-md, @iconify/tailwind4, devDependencies, daisyui, @iconify-json/heroicons, @iconify-json/line-md (+1 more)

### Community 133 - ".new"
Cohesion: 0.36
Nodes (6): DeepLinkPlugin, pendingUrl(), GlobalRef, Result, Self, String

### Community 134 - "queries.rs"
Cohesion: 0.43
Nodes (6): list_dead_letter(), list_pending(), list_ready_pending(), Option, Result, Vec

### Community 135 - "NSObject"
Cohesion: 0.33
Nodes (5): BiometricPlugin, SendableBox, Bool, String, NSObject

### Community 136 - "now_epoch_millis"
Cohesion: 0.29
Nodes (3): Self, Self, now_epoch_millis()

### Community 137 - "chat_list.rs"
Cohesion: 0.43
Nodes (6): ChatList(), ContactAvatar(), ContactFilter, matches_filter(), Arc, Element

### Community 138 - "ExportSection"
Cohesion: 0.29
Nodes (6): ExportMode, ExportSection(), Element, Option, Signal, String

### Community 139 - "TotpAlgorithm"
Cohesion: 0.52
Nodes (4): Algorithm, From, Self, TotpAlgorithm

### Community 140 - "hydrate_conversation"
Cohesion: 0.40
Nodes (5): hydrate_conversation(), Arc, KeyPair, Result, Semaphore

### Community 141 - "BiometricToggle"
Cohesion: 0.33
Nodes (5): BiometricToggle(), Element, Memo, ReadSignal, String

### Community 142 - "QrShareCard"
Cohesion: 0.40
Nodes (5): QrShareCard(), Bytes, Element, Option, String

### Community 143 - "with_async_lock_recovery"
Cohesion: 0.40
Nodes (5): LockResult, MutexGuard, T, with_async_lock_recovery(), with_lock_recovery()

### Community 144 - "Route"
Cohesion: 0.60
Nodes (5): AuthRoute, OnboardingRoute, Route, String, Vec

### Community 145 - "ChatConversation"
Cohesion: 0.50
Nodes (4): Chat(), ChatConversation(), Element, String

### Community 146 - "PageNotFound"
Cohesion: 0.40
Nodes (4): PageNotFound(), Element, String, Vec

### Community 147 - "decode_rgba"
Cohesion: 0.70
Nodes (4): decode_rgba(), pick_file_and_decode(), Option, String

### Community 148 - "generate"
Cohesion: 0.50
Nodes (3): generate(), Path, Result

### Community 152 - "Android Build Config"
Cohesion: 0.50
Nodes (3): Java_dev_dioxus_main_MainActivity_initVeilidAndroid(), EnvUnowned, JObject

### Community 162 - "Swift Bridge Header"
Cohesion: 0.27
Nodes (12): OnceLock, create_local_route(), handle_dead_routes(), local_route(), LocalRoute, publish_local_route(), release_local_route(), Option (+4 more)

### Community 172 - "System Configuration"
Cohesion: 0.20
Nodes (11): IoError, block_on_winrt(), Duration, F, Option, Output, R, Result (+3 more)

### Community 181 - "Community 181"
Cohesion: 0.23
Nodes (13): attach_network(), create_config(), ensure_local_api(), get_veilid_api(), veilid_shutdown(), clear_update_ingress(), install_update_ingress(), report_try_send_failure() (+5 more)

## Knowledge Gaps
- **93 isolated node(s):** `PackageDescription`, `LocalAuthentication`, `ObjectiveC.runtime`, `AVFoundation`, `Vision` (+88 more)
  These have ≤1 connection - possible missing edges or undocumented components.
- **23 thin communities (<3 nodes) omitted from report** — run `graphify query` to explore isolated nodes.

## Suggested Questions
_Questions this graph is uniquely positioned to answer:_

- **Why does `report_nonfatal()` connect `Dead Letter Resolution` to `Cap'n Proto Serialization`, `load_failed_hydrations`, `Chat Typing Indicators`, `Session and Auth State`, `Contact Bootstrap Management`, `Conversation Archive Backfill`, `Veilid API and Updates`, `chat_list.rs`, `ExportSection`, `User Storage Operations`, `Build System Metadata`, `Member Update Synchronization`, `App State Sync`, `Module Build Inputs`, `Database Cleanup Utilities`, `Local Authentication Session`, `Dead Letter Storage`, `Operation Index Management`, `Apple Native Build`, `Deep Link Routing`, `Swift Bridge Header`, `Device Pairing Flow`, `Value Change Ingress`, `Device ID and Routes`, `Native Share Plugin`, `Sync Security Context`, `Snapshot Index Management`, `Conversation Data Decoding`, `Table Recompression Cycle`, `Coalesced Job Queue`, `Swift Plugin Descriptions`, `Wasm Share Plugin`, `Member Update Loading`, `TOTP UI Components`, `Packed Operation Handling`, `User Account Properties`, `Sample Data Generation`, `Windows QR Scanner`, `Community 74`, `Identity Sync Operations`, `App Startup Bootstrap`, `Community 87`, `Training Metadata Management`, `Community 97`, `report_overlay_error`, `IdentityContext`, `load_member_updates`, `iOS Biometric Plugin`, `hydrate_paired_conversations`, `use_message_reload_on_meta_change`, `iOS Runtime Swizzling`, `create_identity`?**
  _High betweenness centrality (0.282) - this node is a cross-community bridge._
- **Why does `RecordKey` connect `Session Scoped Epochs` to `Cap'n Proto Serialization`, `Local Conversation Models`, `hydrate_conversation`, `Conversation Invite Processing`, `App State Sync`, `Module Build Inputs`, `DHT Record Keys`, `Local Authentication Session`, `Apple Native Build`, `Module Root`, `Deep Link Routing`, `Session Guard Utilities`, `Value Change Ingress`, `Add Contact Logic`, `Table Recompression Cycle`, `Swift Target Dependencies`, `Member Update Loading`, `Zstd Dictionary Trainer`, `Packed Operation Handling`, `User Account Properties`, `Identity Sync Operations`, `Community 87`, `User Identity Models`, `feed_sync.rs`, `report_overlay_error`, `IdentityContext`, `load_member_updates`, `iOS Biometric Plugin`, `hydrate_paired_conversations`, `with_record_timeout`, `dispatch.rs`, `conv_target_and_local`, `iOS Runtime Swizzling`?**
  _High betweenness centrality (0.140) - this node is a cross-community bridge._
- **Why does `spawn()` connect `Sample Data Generation` to `Cap'n Proto Serialization`, `Session and Auth State`, `Chat Typing Indicators`, `Contact Bootstrap Management`, `User Storage Operations`, `App State Sync`, `LruCache Sample Collection`, `Module Build Inputs`, `Apple Native Build`, `Device Pairing Flow`, `Web QR Scanning`, `System Configuration`, `Add Contact Logic`, `Async Error Utilities`, `Profile Validation UI`, `Conversation Data Decoding`, `Table Recompression Cycle`, `Zstd Dictionary Trainer`, `Community 74`, `Identity Sync Operations`, `App Startup Bootstrap`, `Login and Signup UI`, `Training Metadata Management`, `Onboarding Data Validation`, `report_overlay_error`, `iOS Share Plugin`, `startup.rs`, `map_bounded`, `scroll_messages_to_bottom`?**
  _High betweenness centrality (0.132) - this node is a cross-community bridge._
- **Are the 106 inferred relationships involving `report_nonfatal()` (e.g. with `App()` and `finalize_conversation_bootstrap()`) actually correct?**
  _`report_nonfatal()` has 106 INFERRED edges - model-reasoned connections that need verification._
- **What connects `PackageDescription`, `LocalAuthentication`, `ObjectiveC.runtime` to the rest of the system?**
  _93 weakly-connected nodes found - possible documentation gaps or missing edges._
- **Should `Data Compression and Codecs` be split into smaller, more focused modules?**
  _Cohesion score 0.06591760299625468 - nodes in this community are weakly interconnected._
- **Should `Cap'n Proto Serialization` be split into smaller, more focused modules?**
  _Cohesion score 0.061971830985915494 - nodes in this community are weakly interconnected._