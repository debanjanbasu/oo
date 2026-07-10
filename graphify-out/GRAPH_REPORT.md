# Graph Report - oo  (2026-07-10)

## Corpus Check
- 241 files · ~125,384 words
- Verdict: corpus is large enough that graph structure adds value.

## Summary
- 3176 nodes · 6876 edges · 245 communities (181 shown, 64 thin omitted)
- Extraction: 89% EXTRACTED · 11% INFERRED · 0% AMBIGUOUS · INFERRED: 788 edges (avg confidence: 0.8)
- Token cost: 0 input · 0 output

## Graph Freshness
- Built from commit: `4fbb73c0`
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
- .generate
- sync_ops.rs
- UpdateIngress
- DhtSubkey
- activity_timeline_row.rs
- handler.rs
- Dictionary Training Pipeline
- Encryption Pipeline
- handle_conversation_change_inner
- Route
- GlitchText
- ErrorToast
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
1. `report_nonfatal()` - 115 edges
2. `RecordKey` - 90 edges
3. `PendingOperation` - 86 edges
4. `User` - 76 edges
5. `UserCtx` - 48 edges
6. `LocalConversation` - 43 edges
7. `spawn()` - 43 edges
8. `parse_record_key()` - 42 edges
9. `now_epoch_millis()` - 38 edges
10. `PeerSignal` - 36 edges

## Surprising Connections (you probably didn't know these)
- `use_typing_state()` --calls--> `typing_version_for()`  [INFERRED]
  src/chat/hooks.rs → src/chat/models/conversation.rs
- `hydrate_or_refresh_roster()` --calls--> `clear_unread_for_conversation()`  [INFERRED]
  src/chat/message_send_cold_open.rs → src/chat/message_send_flow.rs
- `do_send_message()` --calls--> `record_chat_sample()`  [INFERRED]
  src/chat/message_send_flow.rs → src/chat/models/feed.rs
- `touch_last_feed_update()` --calls--> `now_epoch_millis()`  [INFERRED]
  src/chat/models/conversation.rs → src/helpers/async_utils.rs
- `init_indexes()` --calls--> `seed_next_id()`  [INFERRED]
  src/sync/pending_ops/rebuild.rs → src/models/pending_operation.rs

## Import Cycles
- 1-file cycle: `src/helpers/crypto/hash.rs -> src/helpers/crypto/hash.rs`
- 2-file cycle: `src/components/overlays/post_register/mod.rs -> src/components/overlays/post_register/steps.rs -> src/components/overlays/post_register/mod.rs`

## Communities (245 total, 64 thin omitted)

### Community 0 - "codec.rs"
Cohesion: 0.07
Nodes (77): RwReadGuard, RwWriteGuard, activate_dict_version(), add_dict_version(), compress_blocking(), compress_plain_blocking(), compress_structured_blocking(), compress_structured_with_snapshot_blocking() (+69 more)

### Community 1 - "AggregatedPatterns"
Cohesion: 0.05
Nodes (70): Builder, Empty, MigrationFn, MigrationKey, Reader, AggregatedPatterns, HashMap, Result (+62 more)

### Community 2 - "UserCtx"
Cohesion: 0.05
Nodes (60): cancel_contact_queue_work(), canceled_contact_key(), cleanup_local_conversation_state(), clear_contact_work_cancellation(), contact_ready_for_bootstrap(), contact_work_canceled(), enqueue_invite_retry(), finalize_conversation_bootstrap() (+52 more)

### Community 3 - "PinGate"
Cohesion: 0.05
Nodes (56): FormEvent, MountedData, Rc, apply_pin_gate_view_state(), cooldown_remaining(), pending_user_matches(), PinError, PinGate() (+48 more)

### Community 4 - "modal_dialog.rs"
Cohesion: 0.15
Nodes (14): Account(), Element, close_modal_dialog(), eval_modal_script(), ModalDialog(), open_modal_dialog(), Element, EventHandler (+6 more)

### Community 5 - "qr_scanner_windows.rs"
Cohesion: 0.31
Nodes (12): MediaCapture, decode_qr(), init_capture(), plugin_can_scan(), plugin_scan(), QRScannerPlugin, Option, Result (+4 more)

### Community 6 - "IdentityContext"
Cohesion: 0.17
Nodes (15): load_roster(), Result, SharedSecret, T, sync_conv_feed(), sync_conv_key_ring(), sync_conv_manifest(), sync_conv_owner_subkey() (+7 more)

### Community 7 - "encryption.rs"
Cohesion: 0.09
Nodes (51): AsyncCryptoSystemGuard, CryptoSystemGuard, DecodeError, app_pepper(), crypto_system_sync(), decrypt_with_nonce(), derive_conversation_secret(), derive_dht_secret_from_hash() (+43 more)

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
Cohesion: 0.15
Nodes (19): normalize_pairing_input(), pair_attempt_matches_current(), pair_device(), pair_error_message(), PairAttempt, PairDeviceError, Pairing(), PairingFields() (+11 more)

### Community 12 - "recompression.rs"
Cohesion: 0.07
Nodes (52): AutomergeError, BackupSections, ReconcileError, ImportMergeModal(), ImportPasswordModal(), ImportSection(), restore_identity(), restore_section() (+44 more)

### Community 13 - "store.rs"
Cohesion: 0.14
Nodes (44): DHTRecordDescriptor, DHTRecordReport, DHTReportScope, DHTSchema, cached_routing_context(), clear_routing_context(), close_record(), compress_and_encrypt() (+36 more)

### Community 14 - "now_epoch_millis"
Cohesion: 0.06
Nodes (51): decode_route_entries(), encode_route_entries(), load_routes_from_dht(), publish_route_to_dht(), RouteEntry, Arc, KeyPair, Option (+43 more)

### Community 15 - "User"
Cohesion: 0.09
Nodes (22): apply_pending_local_auth(), apply_remembered_session_effect(), EncryptedKeypair, pack_user(), Arc, Bytes, Default, Into (+14 more)

### Community 16 - "OpType"
Cohesion: 0.29
Nodes (15): HandlerFn, OpType, HandlerEntry, init_registry(), HashMap, collect_child_handlers(), collect_conv_handlers(), collect_identity_handlers() (+7 more)

### Community 17 - "QrScannerOverlay"
Cohesion: 0.10
Nodes (38): CanvasRenderingContext2d, Copy, Document, HtmlCanvasElement, KeyboardEvent, MediaStream, MouseEvent, QRScannerPlugin (+30 more)

### Community 18 - "Indexes"
Cohesion: 0.15
Nodes (15): DeadLetterLane, dedup_key_for(), Indexes, insert_username_id(), pending_entry(), PendingLane, remove_username_id(), Arc (+7 more)

### Community 19 - "SyncQueue"
Cohesion: 0.07
Nodes (39): AtomicU64, OnceLock, complete_admission(), BackgroundError, ErrorSeverity, new_background_error(), push_background_error(), push_with_severity() (+31 more)

### Community 20 - "storage.rs"
Cohesion: 0.15
Nodes (28): delete_all_for_user(), Result, complete(), enqueue(), move_to_dead_letter(), Result, update_op(), FnOnce (+20 more)

### Community 21 - "validation.rs"
Cohesion: 0.12
Nodes (19): Signal, use_countdown(), PairModeSection(), Element, Element, ShareModeSection(), PostRegister(), Profile() (+11 more)

### Community 22 - "auth.rs"
Cohesion: 0.13
Nodes (35): collect_fields(), active_identity(), active_username(), admit_user(), AuthOutcome, check_credentials(), classify_second_factor(), decrypt_keypair() (+27 more)

### Community 23 - "table_store.rs"
Cohesion: 0.07
Nodes (47): AtomicUsize, lock_store(), LockRegistry, registry(), Arc, HashMap, Mutex, OwnedMutexGuard (+39 more)

### Community 24 - "PeerSignal"
Cohesion: 0.15
Nodes (14): apply_typing_from_peer(), clear_typing_from_peer(), update_remote_read_up_to(), handle_conversation_invite_signal(), handle_new_data_signal(), handle_read_up_to_signal(), handle_stop_typing_signal(), handle_typing_signal() (+6 more)

### Community 25 - "manager.rs"
Cohesion: 0.15
Nodes (26): cancel_all_watches(), cancel_and_close(), compute_remote_subkeys(), ConversationManager, open_and_watch(), read_manager(), reestablish_watches(), renew_watch() (+18 more)

### Community 26 - "deep_link.rs"
Cohesion: 0.16
Nodes (24): consume_pending_action(), DeepLinkAction, DeepLinkOwner, DeepLinkPlugin, DeepLinkRoute, has_pending_action(), parse_action(), pending_action_guard() (+16 more)

### Community 27 - "spawn"
Cohesion: 0.13
Nodes (24): persist_theme_guest(), Element, ThemeDropdown(), spawn(), debounce_notify(), DirtyChangeDispatcher, DispatchJob, enqueue() (+16 more)

### Community 28 - "get_veilid_api"
Cohesion: 0.21
Nodes (13): attach_network(), create_config(), ensure_local_api(), get_veilid_api(), veilid_shutdown(), clear_update_ingress(), install_update_ingress(), report_try_send_failure() (+5 more)

### Community 29 - "load_member_updates"
Cohesion: 0.14
Nodes (24): MemberLoadResult, apply_owner_updates(), collect_member_updates(), decode_automerge(), load_member_updates(), load_owner_updates(), load_member_updates(), load_owner_updates() (+16 more)

### Community 30 - "report_overlay_error"
Cohesion: 0.24
Nodes (11): report_overlay_error(), Into, String, handle_dht_change(), merge_and_notify(), pull_identity_children(), KeyPair, Result (+3 more)

### Community 31 - "QRCaptureController"
Cohesion: 0.17
Nodes (12): AVCaptureSession, AVCaptureVideoDataOutputSampleBufferDelegate, AVCaptureVideoPreviewLayer, CGImage, QRCaptureController, QRScannerPlugin, ResultBox, String (+4 more)

### Community 32 - "mod.rs"
Cohesion: 0.16
Nodes (23): CryptoSystem, PendingSlot, clear_pending_local_auth(), signup(), clear_pending(), generate_account_id(), load_guest_theme_opt(), load_user() (+15 more)

### Community 33 - "conversation.rs"
Cohesion: 0.10
Nodes (19): bump_conversation_list_version(), ConversationEntry, ConversationIndex, ConversationMetaSnapshot, mutate_entry(), pack_conversation_index(), Arc, F (+11 more)

### Community 34 - "FeedMessage"
Cohesion: 0.12
Nodes (27): insert_sorted_message(), ArchiveIndex, FeedMessage, generate_msg_id(), hydrate(), message_dedup_key(), message_sort_key(), MessageDedupKey (+19 more)

### Community 35 - "SyncPointers"
Cohesion: 0.11
Nodes (19): Err, Formatter, sync_from_dht(), ChildPointer, FeatureId, Arc, Display, From (+11 more)

### Community 36 - "Upstream Crate Research — June 2025"
Cohesion: 0.05
Nodes (36): 1. Dioxus — New Features Available, 1A. `use_action` hook (HIGH PRIORITY), 1B. `use_set_compare` hook (MEDIUM PRIORITY), 1C. `dioxus-stores` package (MEDIUM PRIORITY), 1D. `use_waker` hook (LOW PRIORITY), 1E. `use_hook_did_run` (LOW — hook authors only), 1F. Other Notable Changes in Pinned Rev, 2. Veilid — New Features Available (+28 more)

### Community 37 - ".drop"
Cohesion: 0.24
Nodes (6): mark_sync_processing_finished(), mark_sync_processing_started(), Self, SyncPhase, ProcessingGuard, Drop

### Community 38 - ".new"
Cohesion: 0.18
Nodes (20): RecvError, Self, handle_attachment(), handle_network(), F, Option, Receiver, Result (+12 more)

### Community 39 - "crud.rs"
Cohesion: 0.25
Nodes (20): cache_get(), cache_put(), cache_remove(), cache_remove_all_for_account(), delete_all_for_account(), delete_for_account(), load(), load_for_account() (+12 more)

### Community 40 - "PendingOperation"
Cohesion: 0.13
Nodes (28): PendingOperation, Arc, Option, String, complete(), completion_marker(), dedup_lock_key(), delete_row() (+20 more)

### Community 41 - "build_local_user"
Cohesion: 0.24
Nodes (11): build_local_user(), clear_pending_device_login(), new_device_login(), NewDeviceLoginError, PendingDeviceLogin, Arc, Error, KeyPair (+3 more)

### Community 42 - "CoalescedState"
Cohesion: 0.16
Nodes (14): CoalescedEntry, CoalescedEntry<T>, CoalescedJob, CoalescedState, CoalescedState<K, T>, EnqueueResult, Default, FnOnce (+6 more)

### Community 43 - "ConversationRoster"
Cohesion: 0.17
Nodes (16): ConversationKeyRing, ConversationKind, ConversationManifest, ConversationRoster, ConvSubkey, KeyRingEntry, MemberEntry, MemberRole (+8 more)

### Community 44 - "session_crypto.rs"
Cohesion: 0.18
Nodes (18): CryptoMap, clear_all_sessions(), clear_session_crypto(), get_session_crypto(), get_session_dht_secret(), read_map(), Drop, KeyPair (+10 more)

### Community 45 - "hooks.rs"
Cohesion: 0.27
Nodes (19): bump_watch_generation(), ChatStore, current_watch_generation(), do_send_typing(), local_identity_key(), Callback, Memo, Option (+11 more)

### Community 46 - "ValueChangeIngress"
Cohesion: 0.20
Nodes (14): is_watched_conversation(), force_resync_value_change(), handle_value_change(), is_local_value_change(), Arc, HashMap, Mutex, Notify (+6 more)

### Community 47 - "do_send_message"
Cohesion: 0.26
Nodes (18): clear_unread_for_conversation(), ConversationLoadState, do_send_message(), enqueue_and_signal(), key_is_current(), load_all_feed_messages(), load_feed_messages_since(), load_peer_keys_for_conversation() (+10 more)

### Community 48 - "rebuild.rs"
Cohesion: 0.22
Nodes (17): should_squash(), build_rebuilt_indexes(), cleanup_rebuild_rows(), init_indexes(), prune_dedup_rebuild_rows(), prune_shadowed_rebuild_rows(), QueuedRow, RebuildState (+9 more)

### Community 49 - "wire_io.rs"
Cohesion: 0.23
Nodes (18): CryptoKind, encode_signal(), from_bytes(), key_from_wire(), key_to_wire(), public_key_from_wire(), public_key_to_wire(), KeyPair (+10 more)

### Community 50 - "App"
Cohesion: 0.13
Nodes (14): App(), FontFace(), Element, spawn_recompressor(), spawn_trainer(), Option, sync_root_data_theme(), advance_epoch() (+6 more)

### Community 51 - "SessionGuard"
Cohesion: 0.30
Nodes (16): backfill_conversation_archives(), load_archive_chain(), load_archive_messages(), merge_archive_messages(), merge_loaded_archive_messages(), HydrationBudget, Option, Result (+8 more)

### Community 52 - "OnboardingDraft"
Cohesion: 0.22
Nodes (16): CompleteSetupButton(), OnboardingDraft, PostRegisterCatchAll(), Element, Option, Signal, String, Vec (+8 more)

### Community 53 - "RecordKey"
Cohesion: 0.14
Nodes (29): accept_pending_invite_by_key(), clear_pending_invites(), deferred_pending_invites(), handle_conversation_invite(), handle_conversation_invite_ack(), insert_deduped(), insert_pending_invite_signal(), pending_invite_snapshot() (+21 more)

### Community 54 - "load_and_set_messages"
Cohesion: 0.27
Nodes (15): ColdOpenBackfill, has_archive_backfill(), hydrate_cold_open_conversation(), hydrate_or_refresh_roster(), load_and_set_messages(), OpenSignals, refresh_local_roster(), Memo (+7 more)

### Community 55 - "MessagePage"
Cohesion: 0.23
Nodes (21): message_seq_bounds(), MessagePage, estimated_automerge_size(), RotationResult, Option, split_for_rotation(), apply_member_update(), apply_member_update_in_place() (+13 more)

### Community 56 - "ParticipantFeedMeta"
Cohesion: 0.27
Nodes (18): ParticipantFeedMeta, build_head_hydration(), collect_messages(), decode_feed_meta(), HeadHydration, hydrate_conversation_heads(), load_conversation_head_state(), load_member_head_state() (+10 more)

### Community 57 - "AppState"
Cohesion: 0.12
Nodes (20): AppState, pack_app_state(), Result, String, Vec, unpack_app_state(), NavItemData, NavItemId (+12 more)

### Community 58 - "snapshots_index.rs"
Cohesion: 0.20
Nodes (14): data_key(), deserialize_index(), index_key(), load_index(), next_snapshot_timestamp(), Result, Vec, serialize_index() (+6 more)

### Community 59 - "DeepLinkPlugin"
Cohesion: 0.19
Nodes (10): connectionOptionURLString(), DeepLinkPlugin, firstURLString(), oo_notify_app_activity_changed(), oo_notify_deep_link_changed(), String, Void, NSObjectProtocol (+2 more)

### Community 60 - "write_archive_page"
Cohesion: 0.53
Nodes (8): archive_page_already_written(), create_archive_record(), create_archive_record_for_rotation(), load_archive_index(), KeyPair, Result, SharedSecret, write_archive_page()

### Community 61 - "snapshots.rs"
Cohesion: 0.21
Nodes (16): apply_retention_policy(), build_identity_section(), create_model_snapshot(), format_age(), format_bytes(), load_and_pack(), RetentionConfirmModal(), Element (+8 more)

### Community 62 - "RetentionPolicy"
Cohesion: 0.18
Nodes (14): retention_rank(), append_snapshot_entry(), apply_retention(), create_manual_snapshot(), delete_all_for_account(), delete_matching_keys(), list_snapshots(), maybe_compact() (+6 more)

### Community 63 - "LatestAttemptController"
Cohesion: 0.13
Nodes (9): AVCaptureConnection, AVCaptureOutput, CMSampleBuffer, LatestAttemptController, FnOnce, Option, Signal, use_latest_attempt_controller() (+1 more)

### Community 64 - "SharePlugin"
Cohesion: 0.17
Nodes (10): BiometricPlugin, SendableBox, Bool, String, SendableStringBox, SharePlugin, String, NSObject (+2 more)

### Community 65 - "LoginSignup"
Cohesion: 0.13
Nodes (17): AuthStatus, LoginSignup(), LoginSignupCatchAll(), reset_signup_state(), Cow, Element, Option, Signal (+9 more)

### Community 66 - "pending_invites.rs"
Cohesion: 0.35
Nodes (12): account_prefix(), decode_value(), delete_all_pending_invites_for_account(), delete_pending_invite_for_account(), encode_value(), load_pending_invites_for_account(), Result, String (+4 more)

### Community 67 - "SubModelCache"
Cohesion: 0.30
Nodes (15): CachedEntry, pack_feed_meta(), pack_key_ring(), pack_local_conversation(), pack_manifest(), pack_message_page_parts(), pack_roster(), pack_with_cache() (+7 more)

### Community 68 - "phase.rs"
Cohesion: 0.21
Nodes (11): abandon_second_factor(), clear_session(), clear_user_scoped_ui_state(), enter_biometric(), enter_second_factor(), mutate_authenticated_user(), Arc, FnOnce (+3 more)

### Community 69 - "record.rs"
Cohesion: 0.29
Nodes (15): create_directory_entry(), create_identity_record(), derive_dht_secret(), ensure_child_record(), reencrypt_subkeys(), resolve_child_key_for_id(), Bytes, KeyPair (+7 more)

### Community 70 - "share_urls.rs"
Cohesion: 0.31
Nodes (17): canonical_share_url(), extract_contact_share_token(), extract_pairing_share_token(), extract_share_token(), hex_value(), maybe_percent_decode(), parse_contact_deep_link(), parse_contact_path() (+9 more)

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
Cohesion: 0.28
Nodes (13): change_password(), exponential_cooldown_secs(), hash_pin(), PasswordChangeError, pin_status(), pin_status_from_state(), PinStatus, PinVerifyResult (+5 more)

### Community 78 - "report_nonfatal"
Cohesion: 0.27
Nodes (14): hydration_key(), load_failed_hydrations(), retry_failed_hydrations(), Result, String, Vec, store_failed_hydrations(), verify_pending_archive() (+6 more)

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
Cohesion: 0.08
Nodes (24): Bundle, Context, Intent, String, SharePlugin, MainActivity, compare_improvement(), enqueue_dict_publish() (+16 more)

### Community 83 - "routes.rs"
Cohesion: 0.30
Nodes (11): create_local_route(), handle_dead_routes(), local_route(), LocalRoute, publish_local_route(), release_local_route(), Option, Result (+3 more)

### Community 84 - "pending_archives.rs"
Cohesion: 0.30
Nodes (14): clear_pending_archive_if_complete(), decode_value(), delete_pending_archive_for_account(), encode_value(), get_or_create_archive_key(), load_archive_index_for_verification(), load_pending_archive_for_account(), KeyPair (+6 more)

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
Cohesion: 0.27
Nodes (11): normalize_message_order(), Option, Result, T, seed_cache_entry(), unpack_feed_meta(), unpack_key_ring(), unpack_local_conversation() (+3 more)

### Community 91 - ".new"
Cohesion: 0.24
Nodes (6): intern_model_id(), Bytes, Into, Result, Self, Vec

### Community 92 - "post_pairing_hydration"
Cohesion: 0.26
Nodes (9): clear_hydration_status(), HydrationProgress, HydrationState, increment_hydration_completed(), increment_hydration_failed(), Option, set_hydration_started(), set_hydration_timed_out() (+1 more)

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
Cohesion: 0.16
Nodes (15): JoinSet, await_hydration_results(), hydrate_all_conversations(), HydrationResult, Fn, FnOnce, HashSet, KeyPair (+7 more)

### Community 99 - "startup.rs"
Cohesion: 0.33
Nodes (10): AppBootstrapState, bootstrap_app(), hydrate_app_state_signals(), Display, Result, run_app_init(), run_local_init(), run_network_attach() (+2 more)

### Community 100 - "use_message_reload_on_meta_change"
Cohesion: 0.47
Nodes (10): Callback, Memo, Option, Signal, String, Vec, use_initial_messages_load(), use_message_reload_on_meta_change() (+2 more)

### Community 101 - "refresh_sync_status"
Cohesion: 0.33
Nodes (13): refresh_sync_status(), bulk_dead_letter_op(), dismiss_all_dead_letters(), dismiss_from_dead_letter(), dismiss_from_dead_letter_inner(), resolve_ownership_conflict(), retry_all_dead_letters(), retry_from_dead_letter() (+5 more)

### Community 102 - "show_deep_link_toast"
Cohesion: 0.36
Nodes (7): clear_deep_link_toast(), DeepLinkToast(), DeepLinkToastData, Arc, Element, String, show_deep_link_toast()

### Community 103 - "queue_policy.rs"
Cohesion: 0.19
Nodes (11): LaneKey, seed_next_id(), lane_key(), op_family(), OpFamily, prioritize_ready_ops(), retry_decision(), retry_params() (+3 more)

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
Cohesion: 0.18
Nodes (8): RouterConfig, ActiveRouter(), Element, route_update_config(), Callback, use_persist_app_state(), NavLayout(), Element

### Community 108 - "QRScannerPlugin.swift"
Cohesion: 0.28
Nodes (6): AppKit, AVFoundation, Foundation, LocalAuthentication, UIKit, Vision

### Community 109 - "map_bounded"
Cohesion: 0.36
Nodes (8): I, map_bounded(), map_bounded_with_semaphore(), Arc, F, R, Semaphore, Vec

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
Cohesion: 0.23
Nodes (11): generate_share(), AddContact(), Element, compact_identity(), contact_deep_link(), contact_share_url(), pairing_deep_link(), pairing_share_url() (+3 more)

### Community 119 - ".new"
Cohesion: 0.36
Nodes (6): DeepLinkPlugin, pendingUrl(), GlobalRef, Result, Self, String

### Community 120 - "queries.rs"
Cohesion: 0.43
Nodes (6): list_dead_letter(), list_pending(), list_ready_pending(), Option, Result, Vec

### Community 121 - "DHT Record Architecture"
Cohesion: 0.11
Nodes (18): Adding a New Feature with DHT Storage, Conversation Records — SMPL Architecture, Design Principles, DHT Record Architecture, Identity Record — `DFLT(16)`, Key Source Files, Overview, Record Lifecycle (+10 more)

### Community 122 - "spawn_blocking"
Cohesion: 0.20
Nodes (11): IoError, block_on_winrt(), Duration, F, Option, Output, R, Result (+3 more)

### Community 123 - ".setupUI"
Cohesion: 0.48
Nodes (3): NSLayoutXAxisAnchor, NSLayoutYAxisAnchor, PlatformView

### Community 124 - "time.rs"
Cohesion: 0.33
Nodes (10): NaiveDate, age_years(), date_to_input(), date_to_yyyymmdd(), format_local_ymdhm_from_millis(), input_to_date(), Option, String (+2 more)

### Community 125 - "PasswordChange"
Cohesion: 0.33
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
Cohesion: 0.38
Nodes (9): NodeId, authenticate_conversation_signal(), AuthenticatedConversationSignal, derive_sender_identity(), handle_app_message(), Arc, Option, verify_claimed_signal_identity() (+1 more)

### Community 179 - "add_contact"
Cohesion: 0.49
Nodes (9): add_contact(), add_contact_from_input(), ChatInputError, normalize_contact_parts(), parse_contact_input(), Error, Result, String (+1 more)

### Community 180 - "conv_target_and_local"
Cohesion: 0.38
Nodes (9): conv_sync_preamble(), conv_target_and_local(), conversation_secret(), ConvSyncCtx, F, KeyPair, Result, SharedSecret (+1 more)

### Community 181 - "handle_add_contact_result"
Cohesion: 0.31
Nodes (8): contact_input_error_message(), dismiss_add_contact(), handle_add_contact_result(), EventHandler, Option, Result, Signal, String

### Community 182 - "async_utils.rs"
Cohesion: 0.31
Nodes (7): format_relative_time(), format_relative_time_at(), format_uptime(), js_sleep(), Cow, String, sleep_ms()

### Community 183 - ".generate"
Cohesion: 0.36
Nodes (7): render_webp(), Bytes, Result, Self, String, Vec, ShareableQrData

### Community 184 - "sync_ops.rs"
Cohesion: 0.31
Nodes (8): dht_secret_for_username(), enqueue_create_identity(), reencrypt_subkeys(), Option, Result, SharedSecret, sync_pointers(), sync_profile_and_security()

### Community 185 - "UpdateIngress"
Cohesion: 0.22
Nodes (9): Arc, AtomicBool, Option, Sender, VeilidAppMessage, VeilidRouteChange, VeilidStateAttachment, VeilidStateNetwork (+1 more)

### Community 186 - "DhtSubkey"
Cohesion: 0.32
Nodes (8): Clone, CrdtModel, DhtSubkey, Default, Hydrate, Reconcile, Send, Sized

### Community 187 - "activity_timeline_row.rs"
Cohesion: 0.39
Nodes (7): DeadLetterActions(), DeadLetterTimelineRow(), format_scheduled(), PendingTimelineRow(), Cow, Element, String

### Community 188 - "handler.rs"
Cohesion: 0.38
Nodes (5): CtxRequirement, dispatch(), OpExecCtx, Option, Result

### Community 189 - "Dictionary Training Pipeline"
Cohesion: 0.33
Nodes (6): Dictionary Training Pipeline, Stage 1: Pattern Extraction (`patterns.rs`), Stage 2: Sample Collection (`samples.rs`), Stage 3: Training Queue (`training_queue.rs`), Stage 4: Trainer (`trainer.rs`), Stage 5: Dictionary Swap (`codec.rs`)

### Community 190 - "Encryption Pipeline"
Cohesion: 0.33
Nodes (6): CompressionDomain, Encryption Pipeline, Read Path, SharedSecret Derivation, Store Variants, Write Path

### Community 191 - "handle_conversation_change_inner"
Cohesion: 0.67
Nodes (5): handle_conversation_change(), handle_conversation_change_inner(), handle_conversation_change_loaded(), Arc, ValueSubkeyRangeSet

### Community 192 - "Route"
Cohesion: 0.60
Nodes (5): AuthRoute, OnboardingRoute, Route, String, Vec

### Community 194 - "GlitchText"
Cohesion: 0.40
Nodes (4): GlitchText(), Element, ReadSignal, String

### Community 195 - "ErrorToast"
Cohesion: 0.50
Nodes (3): ErrorContext, ErrorToast(), Element

## Knowledge Gaps
- **228 isolated node(s):** `PackageDescription`, `LocalAuthentication`, `ObjectiveC.runtime`, `AVFoundation`, `Vision` (+223 more)
  These have ≤1 connection - possible missing edges or undocumented components.
- **64 thin communities (<3 nodes) omitted from report** — run `graphify query` to explore isolated nodes.

## Suggested Questions
_Questions this graph is uniquely positioned to answer:_

- **Why does `report_nonfatal()` connect `report_nonfatal` to `AggregatedPatterns`, `UserCtx`, `IdentityContext`, `store.rs`, `recompression.rs`, `now_epoch_millis`, `User`, `QrScannerOverlay`, `SyncQueue`, `storage.rs`, `auth.rs`, `PeerSignal`, `manager.rs`, `deep_link.rs`, `spawn`, `load_member_updates`, `report_overlay_error`, `mod.rs`, `conversation.rs`, `PendingOperation`, `build_local_user`, `ValueChangeIngress`, `do_send_message`, `rebuild.rs`, `App`, `SessionGuard`, `RecordKey`, `load_and_set_messages`, `MessagePage`, `ParticipantFeedMeta`, `handle_add_contact_result`, `snapshots_index.rs`, `write_archive_page`, `snapshots.rs`, `RetentionPolicy`, `LoginSignup`, `pending_invites.rs`, `share_wasm.rs`, `routes.rs`, `pending_archives.rs`, `routes_remote.rs`, `crypto_biometric.rs`, `send_prepared_signal`, `post_pairing_hydration`, `hydrate_conversation`, `use_message_reload_on_meta_change`, `refresh_sync_status`, `helpers.rs`, `share.rs`, `PasswordChange`, `ExportSection`?**
  _High betweenness centrality (0.257) - this node is a cross-community bridge._
- **Why does `RecordKey` connect `RecordKey` to `IdentityContext`, `encryption.rs`, `pairing.rs`, `recompression.rs`, `store.rs`, `now_epoch_millis`, `PeerSignal`, `manager.rs`, `spawn`, `get_veilid_api`, `load_member_updates`, `report_overlay_error`, `SyncPointers`, `build_local_user`, `hooks.rs`, `ValueChangeIngress`, `wire_io.rs`, `dispatch.rs`, `conv_target_and_local`, `load_and_set_messages`, `ParticipantFeedMeta`, `write_archive_page`, `LoginSignup`, `pending_invites.rs`, `record.rs`, `store_trait.rs`, `report_nonfatal`, `pending_archives.rs`, `send_prepared_signal`, `post_pairing_hydration`, `with_record_timeout`, `hydrate_conversation`?**
  _High betweenness centrality (0.102) - this node is a cross-community bridge._
- **Why does `spawn()` connect `spawn` to `AggregatedPatterns`, `UserCtx`, `PinGate`, `samples.rs`, `recompression.rs`, `SyncQueue`, `validation.rs`, `PeerSignal`, `manager.rs`, `.drop`, `.new`, `hooks.rs`, `ValueChangeIngress`, `App`, `add_contact`, `RecordKey`, `async_utils.rs`, `snapshots.rs`, `LoginSignup`, `ErrorToast`, `report_nonfatal`, `MainActivity`, `startup.rs`, `show_deep_link_toast`, `helpers.rs`, `map_bounded`, `spawn_blocking`, `PasswordChange`?**
  _High betweenness centrality (0.101) - this node is a cross-community bridge._
- **Are the 111 inferred relationships involving `report_nonfatal()` (e.g. with `App()` and `finalize_conversation_bootstrap()`) actually correct?**
  _`report_nonfatal()` has 111 INFERRED edges - model-reasoned connections that need verification._
- **What connects `PackageDescription`, `LocalAuthentication`, `ObjectiveC.runtime` to the rest of the system?**
  _249 weakly-connected nodes found - possible documentation gaps or missing edges._
- **Should `codec.rs` be split into smaller, more focused modules?**
  _Cohesion score 0.06591760299625468 - nodes in this community are weakly interconnected._
- **Should `AggregatedPatterns` be split into smaller, more focused modules?**
  _Cohesion score 0.050774526678141134 - nodes in this community are weakly interconnected._