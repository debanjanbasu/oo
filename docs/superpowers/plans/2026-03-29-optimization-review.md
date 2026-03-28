# Code Optimization and Feature Enhancement Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Identify and implement code optimizations, enable beneficial library features, and add performance benchmarks to improve application efficiency while maintaining greenfield/local-first principles and multi-platform support.

**Architecture:** This plan focuses on three main areas: 1) Enabling useful disabled features in dependencies, 2) Identifying and fixing code inefficiencies (unnecessary cloning, allocations), 3) Implementing missing automerge 0.8.0 performance optimizations and adding benchmarks. All optimizations consider the greenfield nature of the project and must maintain compatibility across macOS, Linux, iOS, Android, Web, and Windows platforms.

**Tech Stack:** Rust, Dioxus, Veilid, Automere, Recapn, various optimization crates

---

## Task 1: Enable Beneficial Library Features

**Files:**
- Modify: `Cargo.toml`

- [ ] **Step 1: Research useful Veilid features**
  - Check what features are available in veilid-core that could benefit our use case
  - Focus on crypto features, compression features, and runtime optimizations
  - Consider multi-platform compatibility (ensure features work on all target platforms)
  - Prioritize features that enhance local-first capabilities (offline first, efficient sync)

- [ ] **Step 2: Enable appropriate Veilid features**
  - Modify veilid-core dependency to enable useful features like:
    - Specific crypto algorithms we actually use (consider WASM compatibility)
    - Compression features if beneficial (ensure zstd level 22 works everywhere)
    - Runtime features appropriate for our targets (tokio vs async-std considerations)
  - Verify all enabled features work across macOS, Linux, iOS, Android, Web, and Windows

- [ ] **Step 3: Research and enable recapn features**
  - Check what features are available in recapn
  - Enable any that could improve Cap'n Proto performance
  - Ensure features are compatible with all target platforms

- [ ] **Step 4: Research and enable automerge features**
  - Check what features are available in automerge
  - Enable features that could improve CRDT performance
  - Consider how features affect local-first sync efficiency

- [ ] **Step 5: Test that all features work correctly**
  - Run `cargo check` to ensure no compilation issues
  - Run basic tests to ensure functionality is preserved
  - Test on multiple platforms if possible (at least verify no compilation errors for each target)

## Task 2: Fix Unnecessary Cloning in Hot Paths

**Files:**
- Modify: `src/models/chat/message.rs`
- Modify: `src/models/chat/conversation.rs`
- Modify: `src/models/chat/contact.rs`
- Modify: `src/models/totp.rs`
- Modify: `src/models/sync.rs`
- Modify: `src/models/user/onboarding.rs`
- Modify: `src/models/user/auth.rs`
- Modify: `src/models/user/session_crypto.rs`
- Modify: `src/models/user/pairing.rs`
- Modify: `src/models/app_state.rs`

- [ ] **Step 1: Optimize message cloning in chat/message.rs**
  - Replace `self.add_message(msg.clone())` with `self.add_message(msg)` if ownership can be transferred
  - Or modify add_message to take a reference if appropriate
  - Consider impact on all platforms (especially WASM where cloning might be more expensive)

- [ ] **Step 2: Optimize ID cloning in chat/message.rs**
  - Replace `|m| m.id.clone()` with `|m| m.id()` if returning a reference is sufficient
  - Or consider storing IDs as Arc<str> to make cloning cheap (Arc is efficient across platforms)
  - Verify Arc<str> works correctly on WASM

- [ ] **Step 3: Optimize conversation record key cloning in chat/conversation.rs**
  - Replace `|e| e.conversation_record_key.clone()` with reference if possible
  - Or consider Arc<str> for record keys
  - Ensure solution works across all target platforms

- [ ] **Step 4: Optimize contact ID cloning in chat/contact.rs**
  - Replace `|c| c.id.clone()` with reference or Arc<str>
  - Consider platform-specific implications of reference counting

- [ ] **Step 5: Optimize TOTP secret cloning in totp.rs**
  - Replace `let secret = Secret::Encoded(self.secret.clone())` with reference if possible
  - Optimize `self.add_token(data.clone())` similarly
  - Consider WASM performance implications

- [ ] **Step 6: Optimize TOTP issuer/account cloning in totp.rs**
  - Replace `|t| (t.issuer.clone(), t.account_name.clone())` with references or Arc<str>
  - Choose solution that works efficiently on all platforms

- [ ] **Step 7: Optimize sync.rs key_string cloning**
  - Replace `.insert(id.as_str().to_string(), key_string.clone())` with more efficient approach
  - Consider if key_string needs to be owned or if reference suffices
  - Test approach on all target platforms

- [ ] **Step 8: Optimize user keypair cloning in onboarding.rs and auth.rs**
  - Replace `get_session_crypto(username).map(|s| s.keypair.clone())` with reference if possible
  - Replace `keypair: Some(keypair.clone())` with direct assignment if ownership can be transferred
  - Ensure solution works in greenfield/local-first context (clean state assumptions)

- [ ] **Step 9: Optimize session crypto cloning in session_crypto.rs**
  - Replace `keypair: session.keypair.clone()` and `dht_secret: session.dht_secret.clone()` with references or Arc
  - Consider platform-specific performance characteristics

- [ ] **Step 10: Optimize app_state cloning in app_state.rs**
  - Replace `state: self.clone()` with more efficient state update mechanism
  - Consider if state can be updated in-place or if references suffice
  - Ensure solution maintains local-first principles

## Task 3: Fix Unnecessary String Allocations

**Files:**
- Modify: `src/models/chat/message.rs`
- Modify: `src/models/chat/conversation.rs`
- Modify: `src/bin/sample_generator.rs`

- [ ] **Step 1: Optimize String allocations in chat/message.rs**
  - Replace `sender_username: sender.to_string()` with direct assignment if sender is already String
  - Or consider Arc<str> for username storage (efficient across platforms)
  - Replace `content: content.to_string()` similarly
  - Replace `id: msg.id().get().as_str()?.to_string()` with direct assignment if possible
  - Replace `sender_username: msg.sender_username().get().as_str()?.to_string()` with reference
  - Replace `content: msg.content().get().as_str()?.to_string()` with reference
  - Consider WASM performance when choosing between String and Arc<str>

- [ ] **Step 2: Optimize String allocations in chat/conversation.rs**
  - Replace `title: other_username.to_string()` with direct assignment or Arc<str>
  - Replace `participants: vec![other_username.to_string()]` with direct assignment or Arc<str>
  - Ensure solution works well on all target platforms
  - Consider memory usage implications for local-first storage

- [ ] **Step 3: Optimize String allocations in sample_generator.rs**
  - Replace `buf.extend_from_slice(digits.to_string().as_bytes())` with `digits.as_bytes()` if digits is already string slice
  - Or use `itoa` crate for integer to bytes conversion (more efficient than String allocation)
  - Apply same optimization to period and dob conversions
  - Ensure solution works across all platforms (including WASM where crate selection matters)

## Task 4: Implement Missing Automerege 0.8.0 Optimizations

**Files:**
- Modify: `src/models/user/mod.rs` (or wherever User model is defined)
- Modify: `src/veilid/dht_sync.rs`
- Modify: `src/models/chat/message.rs` (if not already done)
- Modify: `src/models/chat/conversation.rs` (if not already done)

- [ ] **Step 1: Implement batch creation support for User model**
  - Add schemaVersion field to User Cap'n Proto schema
  - Implement batch creation methods for efficient User object creation
  - Follow the pattern from commit 64a34e7

- [ ] **Step 2: Implement init_root_from_hydrate optimization in dht_sync.rs**
  - Modify `write_initial` function to use `AutoCommit::init_root_from_hydrate()`
  - Add `autosurgeon::Hydrate` trait bound
  - Create AutoCommit document and initialize root from hydrate value
  - Follow the pattern from commit 3f1a7d1

- [ ] **Step 3: Verify splice optimizations are in place**
  - Confirm `add_messages` and `add_entries` methods exist in message.rs and conversation.rs
  - If not, implement them for efficient batch operations
  - Follow the pattern from commit e9ec6fc

## Task 5: Add Performance Benchmarks

**Files:**
- Create: `benches/automerge_benchmarks.rs`
- Modify: `Cargo.toml`

- [ ] **Step 1: Create benchmarks directory**
  - Create `benches/` directory if it doesn't exist

- [ ] **Step 2: Create automerge benchmarks file**
  - Implement benchmarks for:
    * Identity record creation performance comparison
    * Old approach vs new approach with init_root_from_hydrate
    * Batch object creation benchmark
  - Follow the pattern from commit 833e402

- [ ] **Step 3: Configure benchmark harness in Cargo.toml**
  - Add `[[bench]]` section to Cargo.toml
  - Configure any necessary dependencies for benchmarks

## Task 6: Review and Optimize Vec Usage Patterns

**Files:**
- Modify: `src/bin/sample_generator.rs`
- Modify: `src/models/chat/message.rs`
- Modify: `src/models/chat/conversation.rs`
- Modify: `src/models/user/sync.rs`

- [ ] **Step 1: Optimize Vec allocations in sample_generator.rs**
  - Pre-allocate Vec capacity when possible
  - Reuse Vec buffers instead of creating new ones in loops
  - Consider using smallvec for small vectors

- [ ] **Step 2: Optimize Vec allocations in chat/message.rs**
  - Pre-allocate capacity for new_messages Vec when size is known
  - Consider reusing buffers

- [ ] **Step 3: Optimize Vec allocations in chat/conversation.rs**
  - Pre-allocate capacity for new_entries Vec when size is known

- [ ] **Step 4: Optimize Vec allocations in user/sync.rs**
  - Consider if Vec::new() is necessary or if empty slice could be used
  - Look for patterns where Vec is created and immediately passed to constructor

## Task 7: Review Arc Usage for Optimization Opportunities

**Files:**
- Modify: `src/models/user/mod.rs`
- Modify: `src/veilid/sync_queue.rs`
- Modify: `src/veilid/task_orchestrator.rs`
- Modify: `src/veilid/veilid_core.rs`

- [ ] **Step 1: Review Arc::clone usage in user/mod.rs**
  - Determine if Arc::clone(&self.dht_key) is necessary or if reference would suffice

- [ ] **Step 2: Review Arc usage in sync_queue.rs**
  - Evaluate if AtomicBool and Notify really need to be wrapped in Arc
  - Consider if they can be stored directly in the struct

- [ ] **Step 3: Review Arc usage in task_orchestrator.rs**
  - Determine if TaskOrchestrator really needs to be Arc-wrapped
  - Consider if it can be stored directly or referenced differently

- [ ] **Step 4: Review Arc usage in veilid_core.rs**
  - Evaluate if the update_callback really needs to be Arc-wrapped
  - Consider alternative callback mechanisms

## Task 8: Optimize Locking Patterns

**Files:**
- Identify and modify files with RwLock/Mutex usage based on earlier search

- [ ] **Step 1: Identify where locks are held longer than necessary**
  - Use tracing or profiling to identify long-held locks
  - Restructure code to hold locks for minimal time

- [ ] **Step 2: Consider lock-free alternatives where appropriate**
  - For simple state, consider using Atomic types instead ofMutex
  - For read-heavy workloads, ensure RwLock is used appropriately

- [ ] **Step 3: Optimize lock granularity**
  - Use multiple locks for different resources instead of one large lock
  - Consider striped locks for high-contention scenarios

## Task 9: Optimize Enum Usage

**Files:**
- Identify and modify files with enum matching based on earlier search

- [ ] **Step 1: Optimize enum matching with if let where appropriate**
  - Replace `match x::Variant { ... }` with `if let x::Variant(val) = x { ... }` when only one variant is handled
  - This can improve performance by avoiding exhaustive matching

- [ ] **Step 2: Consider storing enum discriminants separately**
  - For frequently accessed enum states, consider storing the discriminant separately
  - This can avoid expensive pattern matching in hot paths

## Task 10: Verify and Test All Changes

**Files:**
- Various test files as needed

- [ ] **Step 1: Run cargo check to ensure no compilation issues**
  - Verify all changes compile correctly

- [ ] **Step 2: Run unit tests to ensure functionality is preserved**
  - Run `cargo test` to ensure no regressions

- [ ] **Step 3: Perform manual testing of critical paths**
  - Test user authentication, pairing, messaging, etc. to ensure functionality works

- [ ] **Step 4: Commit changes in logical groups**
  - Group related changes together in commits with descriptive messages

## Task 11: Investigate File Restructuring and Deduplication Opportunities

**Files:**
- Various files across src/ directory

- [ ] **Step 1: Analyze directory structure for simplification opportunities**
  - Review current organization: src/models/, src/components/, src/helpers/, src/veilid/
  - Consider if current grouping makes sense for a greenfield local-first project
  - Look for opportunities to consolidate related functionality

- [ ] **Step 2: Identify duplicated logic across files**
  - Look for similar validation patterns (we saw validate_username, validate_password used in multiple places)
  - Look for similar constructor patterns (fn new methods in multiple model files)
  - Look for similar store/DHT patterns (load_opt, store_encrypted, with_record usage)
  - Look for similar compression usage patterns

- [ ] **Step 3: Identify opportunities for better abstraction**
  - Consider creating common traits for store operations
  - Consider creating common utilities for DHT interactions
  - Consider creating common validation modules
  - Consider creating common constructor patterns

- [ ] **Step 4: Review module organization**
  - Check if current mod.rs files are optimally organized
  - Consider if some modules could be flattened or restructured
  - Look for opportunities to reduce nesting where it doesn't add clarity

- [ ] **Step 5: Implement high-impact restructuring changes**
  - Focus on changes that improve maintainability without breaking functionality
  - Prioritize changes that reduce cognitive overhead for developers
  - Ensure all changes work across all target platforms
  - Verify changes align with greenfield/local-first principles

## Task 12: Review and Update Documentation, Memories, and Other Artifacts

**Files:**
- Documentation files in docs/ directory
- Memory blocks (via memory tools)
- Other documentation and comments throughout codebase

- [ ] **Step 1: Review existing documentation for accuracy**
  - Review all .md files in docs/ directory
  - Check if documentation matches current implementation after optimizations
  - Identify outdated information that needs updating
  - Look for missing documentation that should be added

- [ ] **Step 2: Review and update memory blocks**
  - Use memory_list to see all current memory blocks
  - Review each memory block for accuracy and relevance
  - Update memory blocks that contain outdated information
  - Add new memory blocks for important architectural decisions made during optimization
  - Remove memory blocks that are no longer relevant

- [ ] **Step 3: Review code comments and documentation**
  - Check for outdated comments throughout the codebase
  - Update comments that no longer match the implementation
  - Add comments where complex optimizations were implemented
  - Ensure TODO/FIXME comments are addressed or updated appropriately

- [ ] **Step 4: Update plan documentation based on implementation results**
  - Update this optimization review plan with lessons learned
  - Document what optimizations were actually implemented vs. planned
  - Note any unexpected challenges or discoveries
  - Update recommendations for future optimization work

- [ ] **Step 5: Verify all documentation is consistent and accurate**
  - Cross-reference documentation with actual implementation
  - Ensure all public-facing documentation is correct
  - Verify that architecture documents reflect the current state
  - Make sure getting started guides are still accurate