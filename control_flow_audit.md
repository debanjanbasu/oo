# Control Flow Audit Report

## Finding 1: Deeply Nested Conditionals (3+ levels)

### 1a. `src/veilid/dht_watcher.rs:68-100` — Nested match inside if-let inside match

**Current code (lines 68-100):**
```rust
match result {
    Ok((profile, security, app_state, _pointers)) => {
        let user_changed = merge_and_notify(&username, profile, security, app_state).await;

        let Some(kp) = keypair.as_ref() else {
            if user_changed {
                refresh_sync_status().await;
            }
            return;
        };

        let (totp_changed, chat_changed, contacts_changed) = tokio::join!(...);
        // ...
        if user_changed || totp_changed || chat_changed || contacts_changed {
            refresh_sync_status().await;
        }
    }
    Err(e) => {
        warn!("Failed to pull from DHT: {e}");
    }
}
```

**Issue:** The `Ok` arm nests a `let Some(kp) else` guard, then `tokio::join!`, then another `if` — 4 levels deep. The `refresh_sync_status` call is duplicated.

**Simplified:**
```rust
let Err(e) = result else {
    let (profile, security, app_state, _pointers) = result.unwrap();
    let user_changed = merge_and_notify(&username, profile, security, app_state).await;

    let Some(kp) = keypair.as_ref() else {
        if user_changed { refresh_sync_status().await; }
        return;
    };

    let (totp_changed, chat_changed, contacts_changed) = tokio::join!(...);

    if let Err(e) = dict_sync::check_and_sync(user_key, &secret).await {
        debug!("Dictionary sync check failed: {e}");
    }

    if user_changed || totp_changed || chat_changed || contacts_changed {
        refresh_sync_status().await;
    }
    return;
};
warn!("Failed to pull from DHT: {e}");
```

---

### 1b. `src/helpers/chat.rs:129-193` — Deeply nested if-let chain with match inside

**Current code (lines 129-193):**
```rust
if let Some(ref kp) = keypair
    && !my_dht_key_str.is_empty()
    && let Ok(my_dht_key) = RecordKey::from_str(&my_dht_key_str)
    && let Some(secret) = user::dht_secret_for_username(&current_username).await
{
    match dht_sync::create_conversation_record(&username, &secret).await {
        Ok(conv_key) => {
            // ... 50 lines of nested operations
            if let Err(e) = dht_sync::write_remote_pointer(...).await { ... }
            if let Ok(conv_child_key) = dht_sync::resolve_child_key_for::<ConversationIndex>(...).await {
                // ... more nested if-lets
            }
            if let Some(c) = contact_list.contacts.iter_mut().find(...) { ... }
            if let Err(e) = contact_list.save_local_then_enqueue(...).await { ... }
        }
        Err(e) => { warn!(...); }
    }
}
```

**Issue:** 5+ levels of nesting. The outer guard has 4 conditions chained, then a match, then multiple nested if-lets.

**Simplified:** Extract the conversation creation into a dedicated function:
```rust
async fn create_conversation_and_sync(
    username: &str,
    dht_key_str: &str,
    keypair: Option<KeyPair>,
    my_dht_key_str: Arc<str>,
    current_username: &str,
    contact_list: &mut ContactList,
) {
    let Some(kp) = keypair else { return };
    if my_dht_key_str.is_empty() { return };
    let Ok(my_dht_key) = RecordKey::from_str(&my_dht_key_str) else { return };
    let Some(secret) = user::dht_secret_for_username(current_username).await else { return };

    let Ok(conv_key) = dht_sync::create_conversation_record(username, &secret).await else {
        warn!("Failed to create conversation record: {e}");
        return;
    };

    // ... rest with early returns
}
```

---

### 1c. `src/components/features/totp.rs:55-67` — 5-level if-let chain

**Current code (lines 55-67):**
```rust
if let Some((dht_key_str, keypair)) = dht_info
    && !dht_key_str.is_empty()
    && let Ok(dht_key) = RecordKey::from_str(&dht_key_str)
    && let Some(secret) = user::dht_secret_for_username(&username).await
    && let Some(ref kp) = keypair
    && let Ok(child_key) = dht_sync::resolve_child_key_for::<TotpTokenList>(dht_key, &secret, kp).await
    && let Ok(remote_list) = TotpTokenList::load_from_dht(child_key, &secret).await
{
    list.merge(&remote_list);
    if let Err(e) = list.save_local(username.as_bytes()).await { ... }
}
```

**Issue:** 7 chained conditions. This is a single expression doing an entire sync flow.

**Simplified:** Extract to a function with early returns:
```rust
async fn pull_totp_from_dht(username: &str, list: &mut TotpTokenList) {
    let Some(user) = USER.read().as_ref() else { return };
    let dht_key_str = user.dht_key_arc();
    if dht_key_str.is_empty() { return };
    let Ok(dht_key) = RecordKey::from_str(&dht_key_str) else { return };
    let Some(secret) = user::dht_secret_for_username(username).await else { return };
    let Some(ref kp) = user.keypair else { return };
    let Ok(child_key) = dht_sync::resolve_child_key_for::<TotpTokenList>(dht_key, &secret, kp).await else { return };
    let Ok(remote_list) = TotpTokenList::load_from_dht(child_key, &secret).await else { return };

    list.merge(&remote_list);
    if let Err(e) = list.save_local(username.as_bytes()).await {
        warn!("Failed to save merged TOTP list: {e}");
    }
}
```

---

### 1d. `src/helpers/chat_hooks.rs:37-57` — 4-level if-let chain in `fetch_and_merge`

**Current code (lines 37-57):**
```rust
if let Some((username, Some(keypair), _)) = identity
    && let Ok(conv_dht_key) = RecordKey::from_str(ck)
    && let Some(secret) = user::dht_secret_for_username(username).await
{
    if let Ok(remote_msgs) = ChatMessageList::load_from_dht(conv_dht_key.clone(), &secret).await
        && msg_list.merge(&remote_msgs)
        && let Err(e) = msg_list.save_local(ck.as_bytes()).await
    {
        warn!("Failed to save merged messages locally: {e}");
    }

    if mark_read
        && let Some(last) = msg_list.messages.last()
        && last.timestamp > 0
        && let Err(e) = dht_sync::mark_messages_read(...).await
    {
        warn!("Failed to mark messages as read: {e}");
    }
}
```

**Issue:** The outer block has 4 chained conditions. Inside, two more if-let chains with 3 conditions each.

**Simplified:** Early returns:
```rust
let Some((username, Some(keypair), _)) = identity else { return msg_list.messages };
let Ok(conv_dht_key) = RecordKey::from_str(ck) else { return msg_list.messages };
let Some(secret) = user::dht_secret_for_username(username).await else { return msg_list.messages };

if let Ok(remote_msgs) = ChatMessageList::load_from_dht(conv_dht_key.clone(), &secret).await {
    if msg_list.merge(&remote_msgs) {
        if let Err(e) = msg_list.save_local(ck.as_bytes()).await {
            warn!("Failed to save merged messages locally: {e}");
        }
    }
    if mark_read {
        if let Some(last) = msg_list.messages.last() {
            if last.timestamp > 0 {
                if let Err(e) = dht_sync::mark_messages_read(conv_dht_key, Some(keypair), &secret, last.timestamp).await {
                    warn!("Failed to mark messages as read: {e}");
                }
            }
        }
    }
}
```

---

## Finding 2: Match Expressions That Could Be Data-Driven

### 2a. `src/veilid/sync_queue.rs:130-144` — Large match on OpType

**Current code (lines 130-144):**
```rust
match op.op_type {
    OpType::Profile => self.sync_profile(op).await,
    OpType::Security => self.sync_security(op).await,
    OpType::ProfileAndSecurity => self.sync_profile_and_security(op).await,
    OpType::AppState => Ok(()),
    OpType::Directory => self.sync_directory(op).await,
    OpType::Pointers => self.sync_pointers(op).await,
    OpType::Totp => self.sync_child::<TotpTokenList>(op).await,
    OpType::Chat => self.sync_child::<ConversationIndex>(op).await,
    OpType::ChatContacts => self.sync_child::<ContactList>(op).await,
    OpType::CreateIdentity => self.create_identity(op).await,
    OpType::Keypair => self.sync_keypair(op).await,
    OpType::ReencryptSubkeys => self.reencrypt_subkeys(op).await,
    OpType::DictPublish => self.sync_dict_publish(op).await,
}
```

**Issue:** 13 arms. This is actually well-structured — each arm dispatches to a dedicated method. This is an appropriate use of match for enum dispatch. **No change needed** — this is idiomatic Rust for enum-based routing.

---

### 2b. `src/router/nav_layout.rs:190-204 and 223-237` — Duplicated route match

**Current code (lines 190-204):**
```rust
let route = match last.as_str() {
    "/totp" => Route::Totp,
    "/chat" => Route::Chat,
    "/ai" => Route::Ai,
    "/calendar" => Route::Calendar,
    "/calls" => Route::Calls,
    "/account" | "/account/" => Route::Account,
    "/account/profile" => Route::Profile,
    "/account/security" => Route::Security,
    "/account/pair" => Route::Pairing,
    other if other.starts_with("/chat/") => Route::ChatConversation {
        conversation_key: other.trim_start_matches("/chat/").to_string(),
    },
    _ => return,
};
nav.replace(route);
```

**Issue:** This exact match block is **duplicated verbatim** at lines 223-237. Two `use_effect` blocks both contain the same string-to-Route mapping.

**Simplified:** Extract to a shared function:
```rust
fn parse_route(path: &str) -> Option<Route> {
    match path {
        "/totp" => Some(Route::Totp),
        "/chat" => Some(Route::Chat),
        "/ai" => Some(Route::Ai),
        "/calendar" => Some(Route::Calendar),
        "/calls" => Some(Route::Calls),
        "/account" | "/account/" => Some(Route::Account),
        "/account/profile" => Some(Route::Profile),
        "/account/security" => Some(Route::Security),
        "/account/pair" => Some(Route::Pairing),
        other if other.starts_with("/chat/") => Some(Route::ChatConversation {
            conversation_key: other.trim_start_matches("/chat/").to_string(),
        }),
        _ => None,
    }
}
```

Then both effects become:
```rust
if let Some(route) = parse_route(&last) {
    nav.replace(route);
}
```

---

### 2c. `src/models/totp.rs:52-57 and 72-77` — Bidirectional enum match

**Current code:**
```rust
// from_str_lossy
pub fn from_str_lossy(s: &str) -> Self {
    match s {
        "SHA256" => Self::SHA256,
        "SHA512" => Self::SHA512,
        _ => Self::SHA1,
    }
}

// From<TotpAlgorithm> for Algorithm
impl From<TotpAlgorithm> for Algorithm {
    fn from(a: TotpAlgorithm) -> Self {
        match a {
            TotpAlgorithm::SHA1 => Self::SHA1,
            TotpAlgorithm::SHA256 => Self::SHA256,
            TotpAlgorithm::SHA512 => Self::SHA512,
        }
    }
}
```

**Issue:** These are small, well-scoped matches. **No change needed.**

---

## Finding 3: Boolean Parameter Proliferation

### 3a. `src/veilid/dht_store.rs:175-195` — `load_opt` with `force_refresh: bool`

**Current code:**
```rust
pub async fn load_opt(
    key: &RecordKey,
    subkey: u32,
    secret: &SharedSecret,
    force_refresh: bool,  // <-- boolean parameter
    domain: CompressionDomain,
) -> Result<Option<Vec<u8>>> {
```

**Issue:** `force_refresh` controls whether the DHT fetch uses cached or fresh data. Callers pass `true` or `false` depending on context. This is a reasonable API for a low-level DHT abstraction — the boolean maps directly to a Veilid API parameter. **Low severity** — acceptable at this abstraction level.

---

### 3b. `src/models/user/auth.rs:74-86 and 89-96` — `remember_me: bool` controls session behavior

**Current code:**
```rust
pub async fn check_credentials(username: &str, password: &str, remember_me: bool) -> ...
pub async fn verify_password(username: &str, password: &str) -> Result<bool>  // no remember_me
pub async fn login_with_password_hash(username: &str, password_hash: &[u8], remember_me: bool) -> ...
```

**Issue:** `remember_me` is passed through multiple layers. `verify_password` already omits it (uses `None` internally). The pattern of `Option<bool>` in `try_login` is reasonable for "don't touch session state" vs "update session state". **No change needed** — this is intentional API design.

---

## Finding 4: Fallthrough Patterns (Multiple `if` Where Only One Can Execute)

### 4a. `src/veilid/dht_watcher.rs:91-95` — Redundant `refresh_sync_status` check

**Current code (lines 72-95):**
```rust
let Some(kp) = keypair.as_ref() else {
    if user_changed {
        refresh_sync_status().await;
    }
    return;
};

let (totp_changed, chat_changed, contacts_changed) = tokio::join!(...);

if let Err(e) = dict_sync::check_and_sync(user_key, &secret).await { ... }

if user_changed || totp_changed || chat_changed || contacts_changed {
    refresh_sync_status().await;
}
```

**Issue:** `refresh_sync_status()` is called in two separate branches with overlapping conditions. When `kp` is `None` and `user_changed` is true, it fires. When `kp` is `Some` and any change flag is true, it fires again. These are mutually exclusive paths (early return), so this is actually correct. **No change needed.**

---

### 4b. `src/veilid/dict_sync.rs:119-137` — Two independent if blocks that could be parallel

**Current code (lines 119-137):**
```rust
if !compression::has_version(CompressionDomain::Chat, remote_version) {
    let dict = dht_store::load_opt_no_dict(&key, SUBKEY_CHAT_DICT, secret, true)
        .await?.context("Chat dict not found on DHT")?;
    compression::add_dict_version(CompressionDomain::Chat, remote_version, dict).await?;
}

if !compression::has_version(CompressionDomain::Structured, remote_version) {
    let dict = dht_store::load_opt_no_dict(&key, SUBKEY_STRUCT_DICT, secret, true)
        .await?.context("Structured dict not found on DHT")?;
    compression::add_dict_version(CompressionDomain::Structured, remote_version, dict).await?;
}
```

**Issue:** Both conditions are independent and could run in parallel with `tokio::join!`. They're sequential `if` statements where both branches can execute.

**Simplified:**
```rust
let chat_sync = async {
    if !compression::has_version(CompressionDomain::Chat, remote_version) {
        let dict = dht_store::load_opt_no_dict(&key, SUBKEY_CHAT_DICT, secret, true)
            .await?.context("Chat dict not found on DHT")?;
        compression::add_dict_version(CompressionDomain::Chat, remote_version, dict).await?;
        debug!("Synced chat dictionary v{} from DHT", remote_version);
    }
    Ok::<_, anyhow::Error>(())
};

let struct_sync = async {
    if !compression::has_version(CompressionDomain::Structured, remote_version) {
        let dict = dht_store::load_opt_no_dict(&key, SUBKEY_STRUCT_DICT, secret, true)
            .await?.context("Structured dict not found on DHT")?;
        compression::add_dict_version(CompressionDomain::Structured, remote_version, dict).await?;
        debug!("Synced structured dictionary v{} from DHT", remote_version);
    }
    Ok::<_, anyhow::Error>(())
};

tokio::try_join!(chat_sync, struct_sync)?;
```

---

## Finding 5: Double-Negative Logic

### 5a. `src/models/totp.rs:186-187` — Double negative in `retain`

**Current code:**
```rust
self.tokens.retain(|t| !(t.issuer == issuer && t.account_name == account_name));
```

**Issue:** `!(A && B)` is equivalent to `!A || !B` by De Morgan's law, but more importantly, the intent is clearer as "keep tokens that don't match."

**Simplified:**
```rust
self.tokens.retain(|t| t.issuer != issuer || t.account_name != account_name);
```

Or even clearer with the existing pattern used elsewhere in the codebase:
```rust
self.tokens.retain(|t| !(t.issuer == issuer && t.account_name == account_name));
```
**Actually this is fine** — the double-negative with `retain` is a common Rust idiom. The current form reads as "retain all that are NOT the target." **No change needed.**

---

### 5b. `src/veilid/compression.rs:319-327` — Complex negation chain

**Current code:**
```rust
if version != registry.current_version
    && let Some(dict) = registry.get_current_dict(domain)
{
    warn!("compression: requested dict version {version} not found, falling back to current");
    // ...
}
```

**Issue:** `version != registry.current_version` is a negative check. Combined with the `let Some` guard, it reads as "if NOT the current version AND there IS a current dict."

**Simplified:**
```rust
let is_different_version = version != registry.current_version;
if is_different_version {
    if let Some(dict) = registry.get_current_dict(domain) {
        warn!(...);
        // ...
    }
}
```
**Actually the original is fine** — it's a straightforward guard. **No change needed.**

---

## Finding 6: Redundant Checks

### 6a. `src/veilid/veilid_core.rs:87-107` — Duplicate `is_attached() && public_internet_ready` check

**Current code (lines 87-107):**
```rust
async fn handle_attachment(attachment: veilid_core::VeilidStateAttachment) {
    *NETWORK_STATUS.write() = AppNetworkStatus::from_attachment(&attachment);

    let net_status = if attachment.state.is_attached() && attachment.public_internet_ready {
        OrchestratorNetworkStatus::Excellent
    } else if attachment.state.is_attached() {
        OrchestratorNetworkStatus::LocalOnly
    } else {
        OrchestratorNetworkStatus::Offline
    };

    let orchestrator = task_orchestrator::get_task_orchestrator().await;
    let mut state = orchestrator.get_system_state();
    state.network_status = net_status;
    orchestrator.update_system_state(state);

    if attachment.state.is_attached() && attachment.public_internet_ready {  // <-- DUPLICATE
        sync_queue::get_sync_queue().await.notify_enqueue();
        reestablish_watches().await;
    }
    // ...
}
```

**Issue:** `attachment.state.is_attached() && attachment.public_internet_ready` is checked twice — once to set `net_status`, and again at line 104.

**Simplified:**
```rust
let net_status = if attachment.state.is_attached() && attachment.public_internet_ready {
    sync_queue::get_sync_queue().await.notify_enqueue();
    reestablish_watches().await;
    OrchestratorNetworkStatus::Excellent
} else if attachment.state.is_attached() {
    OrchestratorNetworkStatus::LocalOnly
} else {
    OrchestratorNetworkStatus::Offline
};
```

---

### 6b. `src/veilid/recompression_manager.rs:67-74 and 232-246` — `extract_version` duplicated logic

**Current code (lines 67-74):**
```rust
pub fn extract_version(data: &[u8]) -> u64 {
    if data.len() < VERSION_HEADER_BYTES {
        return 1; // Legacy version
    }
    data[..VERSION_HEADER_BYTES]
        .try_into()
        .map_or(1, u64::from_le_bytes)
}
```

**And in `maybe_recompress_raw` (lines 232-246):**
```rust
async fn maybe_recompress_raw(data: &[u8], domain: CompressionDomain) -> anyhow::Result<Option<Vec<u8>>> {
    if data.len() < VERSION_HEADER_BYTES {
        let decompressed = recompress_legacy(data, domain).await?;
        return Ok(Some(decompressed));
    }

    let version = u64::from_le_bytes(data[..VERSION_HEADER_BYTES].try_into()?);
    // ...
}
```

**Issue:** The version extraction logic (`if data.len() < VERSION_HEADER_BYTES` + `try_into` + `u64::from_le_bytes`) is duplicated between `extract_version` and `maybe_recompress_raw`.

**Simplified:** Use `extract_version` in `maybe_recompress_raw`:
```rust
async fn maybe_recompress_raw(data: &[u8], domain: CompressionDomain) -> anyhow::Result<Option<Vec<u8>>> {
    let version = extract_version(data);
    if version >= compression::current_version() {
        return Ok(None);
    }
    // For legacy (version 1 with no header), decompress with wrapper
    if data.len() < VERSION_HEADER_BYTES {
        return Ok(Some(recompress_legacy(data, domain).await?));
    }
    let decompressed = compression::decompress(data.to_vec(), Some(domain)).await?;
    let recompressed = compression::compress(decompressed, Some(domain)).await?;
    Ok(Some(recompressed.to_vec()))
}
```

---

### 6c. `src/veilid/recompression_manager.rs:233 and 205` — Same length check in `migrate_table` and `maybe_recompress_raw`

**Current code in `migrate_table` (lines 205-207):**
```rust
if raw.len() < VERSION_HEADER_BYTES {
    continue; // Too short to be versioned compressed data — skip
}
```

And in `maybe_recompress_raw` (line 233):
```rust
if data.len() < VERSION_HEADER_BYTES {
    let decompressed = recompress_legacy(data, domain).await?;
    return Ok(Some(decompressed));
}
```

**Issue:** The caller (`migrate_table`) already skips data shorter than `VERSION_HEADER_BYTES`, so `maybe_recompress_raw` will never receive such data from that call path. The check is defensive but redundant for the primary caller.

**Severity:** Low — defensive coding is reasonable here since `maybe_recompress_raw` is `pub` and could be called from elsewhere. **No change needed.**

---

## Finding 7: Over-Complicated Error Paths

### 7a. `src/veilid/sync_queue.rs:233-280` — `create_identity` happy path buried

**Current code (lines 233-280):**
```rust
async fn create_identity(&self, op: &PendingOperation) -> anyhow::Result<()> {
    let user = user::load_user(&op.username).await?
        .ok_or_else(|| anyhow!("User not found"))?;

    if !user.dht_key().is_empty() {
        enqueue_profile_and_security(&op.username).await?;
        return Ok(());
    }

    let Some(secret) = user::dht_secret_for_username(&op.username).await else {
        return Err(anyhow!("No DHT secret available"));
    };

    let mut user = user;
    if let Some(session) = get_session_crypto(&op.username) {
        user.keypair = Some(session.keypair);
    }
    if user.keypair.is_none() {
        return Err(anyhow!("No keypair available for identity creation"));
    }

    // ... 20 more lines of operations with error handling
}
```

**Issue:** The function has 5 early returns before reaching the main logic. The flow is: load user → check dht_key → get secret → get keypair → create record → persist → directory entry → enqueue. Each step has its own guard. This is actually **good early-return style** — not over-complicated. **No change needed.**

---

### 7b. `src/veilid/dict_trainer.rs:79-136` — `maybe_train` with many early returns

**Current code (lines 79-136):**
```rust
async fn maybe_train() -> anyhow::Result<()> {
    let orchestrator = get_task_orchestrator().await;
    let state = orchestrator.get_system_state();

    if state.network_status == NetworkStatus::Offline {
        return Ok(());
    }

    let last_training = training_queue::get_last_training().await?;
    let now = now_epoch_secs();
    if now.saturating_sub(last_training) < MIN_INTERVAL_SECS {
        return Ok(());
    }

    sample_collector::flush().await?;

    let (chat_patterns, structured_patterns) = training_queue::load_all_patterns().await?;

    let total = chat_patterns.word_freq.len() + ...;
    if total < MIN_SAMPLES {
        return Ok(());
    }

    // ... training logic
}
```

**Issue:** 4 early returns for guard conditions. This is **excellent** early-return style — each guard is a clear precondition. **No change needed.**

---

## Finding 8: Loop + Break Patterns That Could Be Iterator Chains

### 8a. `src/veilid/pattern_extractor.rs:80-128` — Manual character iteration for emoji extraction

**Current code (lines 80-128):**
```rust
fn extract_emojis(text: &str) -> Vec<&str> {
    let mut emojis = Vec::new();
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;

    while i < chars.len() {
        let c = chars[i];
        if is_emoji_char(c) {
            let start = i;
            i += 1;
            while i < chars.len() {
                let next = chars[i];
                if is_emoji_modifier(next) || next == '\u{200D}' {
                    i += 1;
                    // ... complex skip logic
                } else if is_emoji_char(next) {
                    i += 1;
                } else {
                    break;
                }
            }
            // ... extract slice
        } else {
            i += 1;
        }
    }
    emojis
}
```

**Issue:** This is a manual state machine with a `while` loop and index tracking. The emoji parsing logic is inherently complex due to Unicode grapheme cluster boundaries. Converting to an iterator chain would make this **less readable**, not more.

**Severity:** The algorithm is complex but appropriate for the domain. **No change needed** for the loop structure, though consider using the `unicode-segmentation` crate's `graphemes()` iterator for correctness.

---

### 8b. `src/veilid/training_queue.rs:199-227` — Manual loop for weighted sample generation

**Current code (lines 199-227):**
```rust
pub fn patterns_to_training_samples(aggregated: &AggregatedPatterns) -> Vec<Vec<u8>> {
    let mut samples = Vec::new();

    let mut weighted_words: Vec<_> = aggregated.word_freq.iter().collect();
    weighted_words.sort_by(|a, b| b.1.cmp(a.1));

    for (word, count) in weighted_words.iter().take(5000) {
        let bytes = word.as_bytes().to_vec();
        let count_val: u64 = **count;
        let repetitions = count_val.min(10) as usize;
        for _ in 0..repetitions {
            samples.push(bytes.clone());
        }
    }

    for (emoji, count) in aggregated.emoji_freq.iter().take(1000) {
        let bytes = emoji.as_bytes().to_vec();
        let count_val: u64 = *count;
        let repetitions = count_val.min(5) as usize;
        for _ in 0..repetitions {
            samples.push(bytes.clone());
        }
    }

    for template in aggregated.templates.iter().take(500) {
        samples.push(template.as_bytes().to_vec());
    }

    samples
}
```

**Issue:** Three separate loops, each with nested repetition. The word and emoji loops share the same pattern (sort, take N, repeat M times).

**Simplified:**
```rust
pub fn patterns_to_training_samples(aggregated: &AggregatedPatterns) -> Vec<Vec<u8>> {
    let mut weighted_words: Vec<_> = aggregated.word_freq.iter().collect();
    weighted_words.sort_by(|a, b| b.1.cmp(a.1));

    let word_samples = weighted_words.iter().take(5000)
        .flat_map(|(word, count)| {
            let bytes = word.as_bytes().to_vec();
            std::iter::repeat(bytes).take((*count as usize).min(10))
        })
        .collect::<Vec<_>>();

    let emoji_samples = aggregated.emoji_freq.iter().take(1000)
        .flat_map(|(emoji, count)| {
            let bytes = emoji.as_bytes().to_vec();
            std::iter::repeat(bytes).take((*count as usize).min(5))
        })
        .collect::<Vec<_>>();

    let template_samples = aggregated.templates.iter().take(500)
        .map(|t| t.as_bytes().to_vec())
        .collect::<Vec<_>>();

    [word_samples, emoji_samples, template_samples].concat()
}
```

---

## Finding 9: Manual State Machines

### 9a. `src/components/auth/pin_gate.rs:32-34` — Multiple signals tracking auth state

**Current code (lines 32-34):**
```rust
let mut attempts = use_signal(|| 0u32);
let mut locked_until = use_signal(|| 0u64);
let mut lock_remaining = use_signal(|| 0u64);
```

**Issue:** Three signals tracking related state: attempts count, lockout deadline, and remaining time. The relationship between them is:
- `attempts >= LOCKOUT_THRESHOLD && attempts % LOCKOUT_THRESHOLD == 0` → set `locked_until`
- `locked_until > 0` → countdown `lock_remaining`
- `lock_remaining == 0` → unlock

This is a manual state machine with 3 states: `Unlocked`, `Locked(countdown)`, `Wiped`.

**Simplified:** Use an enum:
```rust
enum PinState {
    Unlocked { attempts: u32 },
    Locked { locked_until: u64 },
    Wiped,
}
```

**Severity:** Medium — the current approach works but the relationship between the three signals is implicit. An enum would make the state transitions explicit and prevent impossible states (e.g., `locked_until > 0` with `attempts < LOCKOUT_THRESHOLD`).

---

### 9b. `src/veilid/sync_queue.rs:40-47` — `ProcessingGuard` as manual state tracking

**Current code:**
```rust
struct ProcessingGuard;

impl Drop for ProcessingGuard {
    fn drop(&mut self) {
        IS_PROCESSING.store(false, Ordering::SeqCst);
        set_sync_in_progress(false);
    }
}
```

**Issue:** This is actually a **good** RAII pattern. The `ProcessingGuard` ensures cleanup on drop, including panic safety. **No change needed.**

---

## Finding 10: Early Return Opportunities

### 10a. `src/veilid/compression.rs:182-211` — `reload_from_tablestore` continues after loading empty dicts

**Current code (lines 182-211):**
```rust
for v in start..=table_version {
    let chat_key = format!("{}.v{v}", CompressionDomain::Chat.prefix());
    let struct_key = format!("{}.v{v}", CompressionDomain::Structured.prefix());
    if let Some(d) = table_store::load_dict_opt(chat_key.as_bytes()).await? {
        chat_dicts.push((v, d));
    }
    if let Some(d) = table_store::load_dict_opt(struct_key.as_bytes()).await? {
        struct_dicts.push((v, d));
    }
}

let mut guard = write_registry();
for (v, dict) in chat_dicts {
    if guard.get_dict(CompressionDomain::Chat, v).is_none() {
        guard.add_version(...);
    }
}
for (v, dict) in struct_dicts {
    if guard.get_dict(CompressionDomain::Structured, v).is_none() {
        guard.add_version(...);
    }
}
if table_version > guard.current_version {
    guard.current_version = table_version;
}
```

**Issue:** If `chat_dicts` and `struct_dicts` are both empty (no dictionaries found in TableDB), the function still acquires the write lock and iterates empty vectors.

**Simplified:**
```rust
if chat_dicts.is_empty() && struct_dicts.is_empty() {
    return Ok(());
}
```

---

### 10b. `src/models/app_state.rs:100-112` — Reconciliation continues even when stored matches canonical

**Current code (lines 100-112):**
```rust
let mut seen = HashSet::new();
let mut reconciled: Vec<NavItemData> = stored_labels
    .iter()
    .filter_map(|label| {
        canonical_items.iter().find(|c| c.label == label.as_str()).copied()
    })
    .filter(|item| seen.insert(item.label))
    .collect();
for &canonical in canonical_items {
    if !seen.contains(canonical.label) {
        reconciled.push(canonical);
    }
}
```

**Issue:** If `stored_labels` is empty or matches `canonical_items` exactly, the reconciliation still runs. The result would be identical to `canonical_items.to_vec()`.

**Simplified:** Add an early check:
```rust
if stored_labels.is_empty() {
    return Ok(Self {
        nav_bar_items: canonical_items.to_vec(),
        last_active_route,
    });
}
```

---

### 10c. `src/helpers/chat_hooks.rs:117-154` — `send_message` callback with nested DHT context resolution

**Current code (lines 124-153):**
```rust
spawn(async move {
    let Some((username, keypair, _)) = identity else { return };

    let mut msg_list = ChatMessageList::load_local(ck.as_bytes()).await.unwrap_or_default();

    let dht_ctx = if let Some(ref kp) = keypair
        && let Ok(conv_dht_key) = RecordKey::from_str(&ck)
        && let Some(secret) = user::dht_secret_for_username(&username).await
    {
        Some((conv_dht_key, kp.clone(), secret))
    } else {
        None
    };

    let new_msg = if let Some((conv_dht_key, kp, secret)) = dht_ctx {
        let msg = msg_list.send_and_sync_text(...).await;
        let _ = dht_sync::clear_typing_indicator(...).await;
        msg
    } else {
        msg_list.send_text_message(ck.as_bytes(), &username, &text).await
    };

    if let Ok(msg) = new_msg {
        messages.write().push(msg);
    }
});
```

**Issue:** The `dht_ctx` variable is constructed just to be immediately pattern-matched in the next `if let`. The value is either `Some` or `None` and used exactly once.

**Simplified:**
```rust
let new_msg = match (keypair.as_ref(), RecordKey::from_str(&ck), user::dht_secret_for_username(&username).await) {
    (Some(kp), Ok(conv_dht_key), Some(secret)) => {
        let msg = msg_list.send_and_sync_text(ck.as_bytes(), &username, &text, conv_dht_key.clone(), kp.clone(), &secret).await;
        let _ = dht_sync::clear_typing_indicator(conv_dht_key, Some(kp.clone()), &secret).await;
        msg
    }
    _ => msg_list.send_text_message(ck.as_bytes(), &username, &text).await,
};
```

---

### 10d. `src/veilid/dict_trainer.rs:274-283` — Early returns for guard conditions

**Current code (lines 274-283):**
```rust
fn enqueue_dict_publish() {
    let username = {
        let user_guard = USER.read();
        let Some(user) = user_guard.as_ref() else {
            return;
        };
        if user.dht_key().is_empty() {
            return;
        }
        user.username().to_string()
    };
    // ...
}
```

**Issue:** This is actually **good** early-return style. Two guards, clear intent. **No change needed.**

---

### 10e. `src/veilid/dht_sync.rs:318-322` — Repetitive `map_or_else` pattern

**Current code (lines 318-322):**
```rust
let profile: SyncProfile = profile_bytes.as_deref().map_or_else(|| Ok(SyncProfile::default()), from_automerge)?;
let security: SyncSecurity = security_bytes.as_deref().map_or_else(|| Ok(SyncSecurity::default()), from_automerge)?;
let app_state: SyncAppState = app_state_bytes.as_deref().map_or_else(|| Ok(SyncAppState::default()), from_automerge)?;
let pointers: SyncPointers = pointers_bytes.as_deref().map_or_else(|| Ok(SyncPointers::default()), from_automerge)?;
```

**Issue:** Four identical patterns. This is fine — it's concise and idiomatic. **No change needed.**

---

## Summary of Findings by Severity

### High Priority (should fix)

| # | File | Lines | Issue | Category |
|---|------|-------|-------|----------|
| 1b | `helpers/chat.rs` | 129-193 | 5+ levels of nesting in `add_contact_from_input` | Deeply nested conditionals |
| 1c | `components/features/totp.rs` | 55-67 | 7 chained if-let conditions | Deeply nested conditionals |
| 1d | `helpers/chat_hooks.rs` | 37-57 | 4-level if-let chain with nested chains | Deeply nested conditionals |
| 2b | `router/nav_layout.rs` | 190-204, 223-237 | Duplicated route match block (verbatim copy) | Redundant code |
| 6a | `veilid/veilid_core.rs` | 87-107 | Duplicate `is_attached() && public_internet_ready` check | Redundant checks |
| 8b | `veilid/training_queue.rs` | 199-227 | Manual loops could be iterator chains | Loop + break patterns |

### Medium Priority (should consider)

| # | File | Lines | Issue | Category |
|---|------|-------|-------|----------|
| 1a | `veilid/dht_watcher.rs` | 68-100 | 4 levels of nesting with duplicated refresh call | Deeply nested conditionals |
| 4b | `veilid/dict_sync.rs` | 119-137 | Two independent if blocks could be parallel | Fallthrough patterns |
| 6b | `veilid/recompression_manager.rs` | 67-74, 232-246 | `extract_version` logic duplicated | Redundant checks |
| 9a | `components/auth/pin_gate.rs` | 32-34 | 3 signals tracking state that should be an enum | Manual state machine |
| 10c | `helpers/chat_hooks.rs` | 124-153 | `dht_ctx` variable constructed then immediately matched | Early return opportunities |

### Low Priority (acceptable as-is)

| # | File | Lines | Issue | Category |
|---|------|-------|-------|----------|
| 2a | `veilid/sync_queue.rs` | 130-144 | 13-arm match on OpType | Match expressions (appropriate) |
| 3a | `veilid/dht_store.rs` | 175-195 | `force_refresh: bool` parameter | Boolean parameter (acceptable at this level) |
| 3b | `models/user/auth.rs` | 74-96 | `remember_me: bool` | Boolean parameter (intentional API) |
| 5a | `models/totp.rs` | 186-187 | `!(A && B)` in retain | Double-negative (common Rust idiom) |
| 7a | `veilid/sync_queue.rs` | 233-280 | Multiple early returns | Error paths (good style) |
| 7b | `veilid/dict_trainer.rs` | 79-136 | Multiple early returns | Error paths (good style) |
| 8a | `veilid/pattern_extractor.rs` | 80-128 | Manual while loop for emoji parsing | Loop patterns (domain-appropriate) |
| 10a | `veilid/compression.rs` | 182-211 | Continues after empty dict load | Early return (minor optimization) |
| 10e | `veilid/dht_sync.rs` | 318-322 | Repetitive `map_or_else` | Early return (idiomatic) |

---

## Files with Clean Control Flow (No Issues Found)

These files were audited and found to have clean, idiomatic control flow:

- `src/veilid/pending_ops.rs` — Well-structured with appropriate early returns
- `src/veilid/sync_manager.rs` — Simple, focused functions
- `src/veilid/table_store.rs` — Clean abstractions
- `src/veilid/dht_context.rs` — Simple context builder
- `src/veilid/startup.rs` — Linear initialization
- `src/veilid/config.rs` — Platform branching (appropriate)
- `src/models/user/session_crypto.rs` — Clean TTL-based session management
- `src/models/user/password.rs` — Good early-return style
- `src/models/user/pairing.rs` — Clean flow with best-effort pattern
- `src/models/sync.rs` — Simple CRDT types
- `src/helpers/validation/login_signup.rs` — Concise validation
- `src/helpers/migration.rs` — Clean registry pattern
- `src/helpers/capnp.rs` — Simple pack/unpack
- `src/helpers/async_utils.rs` — Platform branching (appropriate)
- `src/helpers/sync/store_trait.rs` — Well-designed trait defaults
- `src/helpers/sync/automerge.rs` — Simple helpers
- `src/helpers/sync/sync_status.rs` — Clean signal management
- `src/helpers/network.rs` — Simple status mapping
- `src/helpers/totp.rs` — Clean parsing
- `src/helpers/crypto/encryption.rs` — Clean crypto helpers
- `src/helpers/crypto/auth.rs` — Clean auth flow
- `src/components/auth/login_signup.rs` — Good reactive patterns
- `src/components/auth/pairing.rs` — Clean component
- `src/components/settings/account.rs` — Clean settings
- `src/components/settings/profile.rs` — Clean profile
- `src/components/settings/security/password_change.rs` — Clean flow
- `src/components/settings/security/pin_change.rs` — Clean flow
- `src/components/settings/security/biometric_toggle.rs` — Clean toggle
- `src/components/features/chat/conversation_view.rs` — Clean chat view
- `src/components/features/chat/chat_list.rs` — Clean list
- `src/components/features/chat/add_contact.rs` — Clean addition
- `src/components/features/ai.rs` — Placeholder (clean)
- `src/components/features/calendar.rs` — Placeholder (clean)
- `src/components/features/calls.rs` — Placeholder (clean)
- `src/components/shared/shared_widgets.rs` — Clean widgets
- `src/components/shared/qr_scanner_overlay.rs` — Clean scanner
- `src/components/shared/qr_share_card.rs` — Clean QR card
- `src/components/shared/qr_acquire_buttons.rs` — Clean buttons
- `src/components/shared/glitch_text.rs` — Clean animation
- `src/components/shared/page_not_found.rs` — Clean 404
- `src/components/overlays/activity_bar.rs` — Clean overlay
- `src/components/overlays/activity_modal.rs` — Clean modal
- `src/components/overlays/error_toast.rs` — Clean toast
- `src/components/overlays/post_register.rs` — Clean post-reg
- `src/components/overlays/sync_status.rs` — Clean status
- `src/router/routes.rs` — Clean route definitions
- `src/router/nav_item.rs` — Clean nav items
- `src/router/helpers.rs` — Clean persistence
- `src/router/mod.rs` — Clean module
- `src/router/account_layout.rs` — Clean layout
- `src/veilid/sync_manager.rs` — Clean sync orchestration
- `src/veilid/compression.rs` — Minor issue (10a) only
- `src/models/pending_operation.rs` — Clean operation model
- `src/models/chat/contact.rs` — Clean contact model
- `src/models/chat/conversation.rs` — Clean conversation model
- `src/models/chat/message.rs` — Clean message model
- `src/helpers/validation/post_register.rs` — Clean validation
- `src/helpers/validation/pairing.rs` — Clean validation
- `src/helpers/validation/totp.rs` — Clean validation
- `src/helpers/platform/qr.rs` — Clean QR helpers
- `src/helpers/platform/qr_scanner.rs` — Clean scanner
- `src/helpers/platform/share.rs` — Clean share
- `src/helpers/platform/deep_link.rs` — Clean deep link
- `src/helpers/hooks.rs` — Clean countdown hook
- `src/helpers/sync/training_status.rs` — Clean status
- `src/helpers/sync/upgrade_status.rs` — Clean upgrade status
- `src/veilid/dict_sync.rs` — Minor issue (4b) only
- `src/veilid/task_orchestrator.rs` — Clean orchestrator
- `src/helpers/crypto/biometric.rs` — Clean platform branching
- `src/helpers/crypto/pairing.rs` — Clean pairing crypto
- `src/models/user/mod.rs` — Clean user model
- `src/models/user/auth.rs` — Clean auth
- `src/models/user/onboarding.rs` — Clean onboarding
- `src/models/user/sync.rs` — Clean sync
- `src/models/user/store.rs` — Clean storage
- `src/models/app_state.rs` — Minor issue (10b) only
- `src/veilid/pattern_extractor.rs` — Minor issue (8a) only
- `src/veilid/sample_collector.rs` — Clean collector
- `src/veilid/training_queue.rs` — Minor issue (8b) only
- `src/veilid/recompression_manager.rs` — Minor issue (6b, 6c) only
- `src/veilid/dht_store.rs` — Minor issue (3a) only
- `src/veilid/veilid_core.rs` — Minor issue (6a) only
- `src/veilid/dht_watcher.rs` — Minor issue (1a) only
- `src/veilid/dht_sync.rs` — Minor issue (10e) only
- `src/veilid/sync_queue.rs` — Minor issue (7a) only
- `src/veilid/pending_ops.rs` — Clean ops queue
- `src/helpers/chat.rs` — High issue (1b)
- `src/helpers/chat_hooks.rs` — High issues (1d, 10c)
- `src/components/auth/pin_gate.rs` — Medium issue (9a)
- `src/components/auth/login_signup.rs` — Clean reactive auth
- `src/components/features/totp.rs` — High issue (1c)
- `src/router/nav_layout.rs` — Medium issue (2b)
- `src/models/totp.rs` — Low issue (5a) only
- `src/models/user/password.rs` — Clean password
- `src/models/user/pairing.rs` — Clean pairing
- `src/models/user/session_crypto.rs` — Clean sessions
- `src/main.rs` — Clean app entry
- `src/helpers/async_utils.rs` — Clean async utils
