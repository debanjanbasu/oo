---
description: Learnings about DHT signup optimization
label: dht_signup_optimization
limit: 5000
read_only: false
---
## Post-Signup DHT Optimization

**Problem**: During signup, clicking "Complete Setup" was slow because DHT identity creation was synchronous and blocked the UI.

**Optimizations Applied**:

1. **Loading State** (post_register.rs):
   - Added `is_completing` signal to show spinner during DHT operations
   - Button shows "Setting up..." with spinner while identity is being created

2. **Background Directory Entry Creation** (onboarding.rs):
   - Spawned `create_directory_entry` as background task via `dioxus::prelude::spawn()`
   - Directory entry is not critical for immediate app use, can complete later

3. **Optimized Initial Identity Write** (dht_sync.rs):
   - Created `write_profile_initial`, `write_security_initial`, `write_app_state_initial`
   - These skip `dht_store::load_opt()` calls which are unnecessary for initial creation
   - Uses `reconcile_to_automerge(None, &data)` directly for new documents

**Files Changed**:
- `src/components/overlays/post_register.rs`: Loading state for Complete Setup button
- `src/models/user/onboarding.rs`: Background task for directory entry
- `src/veilid/dht_sync.rs`: Optimized initial creation write functions
