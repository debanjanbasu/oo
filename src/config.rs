//! Centralized configuration constants.
//!
//! Tuning knobs, size limits, and timing values live here instead of being
//! scattered across individual modules. Import from `crate::config::*`.

// ── App identity ─────────────────────────────────────────────────────

pub mod app {
    /// Reverse-DNS application identifier (`Dioxus.toml` mirrors this).
    pub const APP_ID: &str = "com.oo";
    /// Subdirectory name for Veilid's on-disk state.
    pub const VEILID_SUBDIR: &str = ".veilid";
}

// ── Time helpers ─────────────────────────────────────────────────────

/// One hour in milliseconds — reusable constant for interval calculations.
pub const ONE_HOUR_MS: u64 = 3_600_000;

/// One hour in seconds.
pub const ONE_HOUR_SECS: u64 = 3600;

// ── Validation ───────────────────────────────────────────────────────

pub mod validation {
    /// Minimum username length.
    pub const USERNAME_MIN_LEN: usize = 3;
    /// Maximum username length.
    pub const USERNAME_MAX_LEN: usize = 256;
    /// Minimum password length.
    pub const PASSWORD_MIN_LEN: usize = 8;
    /// Maximum password length.
    pub const PASSWORD_MAX_LEN: usize = 256;
    /// Minimum PIN length (user PIN, not pairing).
    pub const PIN_MIN_LEN: usize = 6;
    /// Exact pairing PIN length.
    pub const PAIRING_PIN_EXACT_LEN: usize = 6;
    /// Maximum human age in years for DOB validation.
    pub const MAX_AGE_YEARS: i32 = 150;
    /// Minimum age in years for DOB validation.
    pub const MIN_AGE_YEARS: i32 = 13;
}

// ── Crypto ───────────────────────────────────────────────────────────

pub mod crypto {
    /// Standard cryptographic key length (Veilid uses 32-byte keys).
    /// Not exported as `pub const` by veilid-core; only available at runtime
    /// via `CryptoSystemGuard::shared_secret_length()`.
    pub const KEY_LEN: usize = 32;
    /// `CryptoKind` tag length on the wire — derived from the actual type size.
    pub const CRYPTO_KIND_LEN: usize = size_of::<veilid_core::CryptoKind>();
    /// Veilid `RecordKey` wire size: kind(4) + key(32).
    pub const RECORD_KEY_WIRE_LEN: usize = CRYPTO_KIND_LEN + KEY_LEN;
}

// ── Pairing ──────────────────────────────────────────────────────────

pub mod pairing {
    /// How long a pairing payload stays valid (5 minutes).
    pub const TTL_SECS: u64 = 300;
    /// Maximum base64-encoded payload size accepted.
    pub const MAX_BASE64_PAYLOAD_LEN: usize = 1024;
    /// Minimum decoded pairing payload length.
    pub const MIN_PAYLOAD_LEN: usize = 32;
    /// V1 plaintext layout: version(1) + expires(8) + kind(4) + dht(32) + pub(32) + sec(32).
    pub const V1_PLAINTEXT_LEN: usize = 1 + 8 + 4 + 32 + 32 + 32;
    /// Payload length after stripping the version byte.
    pub const V1_PAYLOAD_LEN: usize = V1_PLAINTEXT_LEN - 1;
}

// ── PIN gate / lockout ───────────────────────────────────────────────

pub mod pin_gate {
    /// Attempts before the first cooldown window triggers.
    pub const LOCKOUT_THRESHOLD: u32 = 5;
    /// Base cooldown duration in seconds (scales exponentially).
    pub const COOLDOWN_SECS: u64 = 30;
    /// Hard cap on cooldown duration (1 hour) — never permanently locked out.
    pub const MAX_COOLDOWN_SECS: u64 = super::ONE_HOUR_SECS;
}

// ── Chat / conversation ──────────────────────────────────────────────

pub mod chat {
    /// Maximum raw contact-input length accepted (deep-link, paste, QR).
    pub const MAX_CONTACT_INPUT_LEN: usize = 4096;
    /// Maximum chars in a conversation preview snippet.
    pub const PREVIEW_MAX_CHARS: usize = 50;
    /// Maximum automerge payload size before archive rotation.
    pub const PAGE_SIZE_THRESHOLD: usize = 24_000;
    /// Maximum data subkeys in an archive DFLT(16) record (subkey 0 = index).
    pub const ARCHIVE_MAX_PAGES: u32 = 15;
    /// Safety bound for archive chain traversal.
    pub const MAX_ARCHIVE_CHAIN_DEPTH: usize = 64;
    /// Maximum concurrent conversation hydration tasks.
    pub const MAX_HYDRATE_CONCURRENCY: usize = 4;
    /// Overall timeout for post-pairing conversation hydration (seconds).
    pub const HYDRATION_TIMEOUT_SECS: u64 = 120;
    /// Maximum concurrent peer signal fanout tasks.
    pub const MAX_SIGNAL_FANOUT: usize = 8;
    /// Maximum concurrent DHT watch re-registration tasks.
    pub const MAX_REWATCH_CONCURRENCY: usize = 6;
}

// ── Typing indicators ────────────────────────────────────────────────

pub mod typing {
    /// Typing indicator expiry (5 seconds).
    pub const EXPIRY_MS: u64 = 5000;
    /// Typing indicator considered stale after this (2× expiry).
    pub const STALE_MS: u64 = EXPIRY_MS * 2;
}

// ── Sync queue ───────────────────────────────────────────────────────

pub mod sync {
    /// Maximum concurrent lanes executing at once.
    pub const MAX_CONCURRENT_LANES: usize = 8;
    /// Maximum retry attempts before dead-letter.
    pub const MAX_RETRIES: u8 = 5;
    /// Base delay for exponential backoff (1 second).
    pub const BACKOFF_BASE_MS: u64 = 1_000;
    /// Maximum backoff delay (1 hour).
    pub const MAX_BACKOFF_MS: u64 = super::ONE_HOUR_MS;
    /// Bulk operation concurrency (`retry_all` / `dismiss_all`).
    pub const BULK_OP_CONCURRENCY: usize = 8;

    /// Invite signal retry: base delay (1 minute).
    pub const INVITE_BACKOFF_BASE_MS: u64 = 60_000;
    /// Invite signal retry: maximum backoff (2 hours).
    pub const INVITE_MAX_BACKOFF_MS: u64 = 2 * super::ONE_HOUR_MS;
}

// ── Routes / peer signaling ──────────────────────────────────────────

pub mod route {
    /// Maximum age (ms) of a route entry before it is considered stale.
    pub const FRESHNESS_MS: u64 = 120_000;
    /// Per-route send attempt timeout (ms). Keeps fan-out fast when one
    /// device is unreachable.
    pub const SEND_TIMEOUT_MS: u64 = 500;
    /// Maximum route entries stored in a single subkey. Well within the
    /// 32 KB DHT value limit (~300 bytes per entry × 16 = ~5 KB).
    pub const MAX_ENTRIES: usize = 16;
    /// Cache TTL for resolved peer routes (ms).
    pub const CACHE_TTL_MS: u64 = 120_000;
}

// ── Change dispatcher ────────────────────────────────────────────────

pub mod dispatcher {
    /// Channel buffer capacity for coalescing DHT value changes.
    pub const CHANNEL_CAPACITY: usize = 256;
    /// Maximum concurrent change handlers.
    pub const MAX_CONCURRENT_HANDLERS: usize = 4;
    /// Time window (ms) for coalescing burst events before dispatching.
    /// Only applied when a key already has in-flight or pending state;
    /// fresh keys dispatch immediately with zero added latency.
    pub const COALESCE_WINDOW_MS: u64 = 25;
}

// ── Compression ──────────────────────────────────────────────────────

pub mod compression {
    /// Maximum zstd compression level.
    pub const ZSTD_LEVEL: i32 = 22;
    /// Maximum dictionary versions kept in memory.
    pub const MAX_DICT_VERSIONS: usize = 8;
    /// Maximum decompressed size for any single blob (10 MB).
    pub const MAX_DECOMPRESSED_BYTES: usize = 10 * 1024 * 1024;
    /// Minimum samples before training can occur.
    pub const MIN_TRAINING_SAMPLES: usize = 1000;
    /// Minimum interval between training runs.
    pub const MIN_TRAINING_INTERVAL_SECS: u64 = super::ONE_HOUR_SECS;
    /// Fallback training check interval.
    pub const TRAINING_INTERVAL_MS: u64 = super::ONE_HOUR_MS;
    /// Dictionary size for training.
    pub const DICT_SIZE: usize = 16_384;
    /// Minimum improvement percentage to swap dictionary.
    pub const MIN_IMPROVEMENT_PERCENT: f64 = 1.0;
    /// Recompression check interval.
    pub const RECOMPRESSION_INTERVAL_MS: u64 = super::ONE_HOUR_MS;
    /// Minimum number of old-version items to trigger recompression.
    pub const MIN_OLD_ITEMS_FOR_RECOMPRESSION: usize = 50;
    /// Maximum entries in each LRU sample cache.
    pub const SAMPLE_LRU_CAPACITY: usize = 10_000;
    /// Threshold of pending samples before automatic flush.
    pub const SAMPLE_FLUSH_THRESHOLD: usize = 100;
    /// Maximum n-gram length for word sequences.
    pub const MAX_NGRAM_LEN: usize = 3;
    /// Blobs smaller than this are stored as plain bytes; larger blobs are
    /// compressed before being written to the local table store.
    pub const INLINE_COMPRESS_THRESHOLD: usize = 1024;
}

// ── Storage / snapshots ──────────────────────────────────────────────

pub mod storage {
    /// Default compaction threshold in bytes (16 KB).
    pub const COMPACTION_THRESHOLD: usize = 16_384;
    /// Maximum number of snapshots to keep per model per user.
    pub const MAX_SNAPSHOTS: usize = 100;
    /// Maximum background errors retained.
    pub const MAX_BACKGROUND_ERRORS: usize = 20;
    /// `TableDB` name for per-device identity and label rows.
    pub const DEVICE_TABLE: &str = "oo_device";
}

// ── DHT / Veilid ─────────────────────────────────────────────────────

pub mod dht {
    use std::time::Duration;

    /// Default timeout for DHT record operations.
    pub const RECORD_TIMEOUT: Duration = Duration::from_secs(30);

    /// Automerge compaction threshold in bytes.
    ///
    /// Documents exceeding this size are compacted on the next reconcile-write
    /// by discarding CRDT history and writing a fresh document with only the
    /// current state. Safe because the SMPL record model guarantees
    /// single-writer-per-subkey.
    pub const AUTOMERGE_COMPACTION_THRESHOLD: usize = 8192;
}

// ── QR scanner ───────────────────────────────────────────────────────

// Used by platform-specific scanner implementations (Linux, Windows, WASM).
#[cfg_attr(
    not(any(target_arch = "wasm32", target_os = "linux", target_os = "windows")),
    allow(dead_code)
)]
pub mod qr {
    /// Scanner timeout duration in seconds.
    #[cfg(any(target_os = "linux", target_os = "windows"))]
    pub const SCAN_TIMEOUT_SECS: u64 = 60;
    /// Linux scanner polling interval in milliseconds.
    #[cfg(target_os = "linux")]
    pub const POLL_INTERVAL_MS: u64 = 100;
    /// BT.601 luma coefficient for red channel.
    pub const LUMA_R: u16 = 77;
    /// BT.601 luma coefficient for green channel.
    pub const LUMA_G: u16 = 150;
    /// BT.601 luma coefficient for blue channel.
    pub const LUMA_B: u16 = 29;
}

// ── Deep links ───────────────────────────────────────────────────────

pub mod deep_link {
    /// URL scheme prefix for chat deep links.
    pub const CHAT_SCHEME: &str = "oo://chat?";
    /// URL scheme prefix for pairing deep links.
    pub const PAIR_SCHEME: &str = "oo://pair?";
}
