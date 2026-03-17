---
description: Learnings about TOTP timer fix
label: totp_timer_fix
limit: 5000
read_only: false
---
## TOTP Timer Countdown Fix

**Problem**: Timer wasn't counting down during TOTP token generation because the adaptive timer was scheduling updates too infrequently (up to 30 seconds ahead).

**Root Cause**: The `use_future` loop used `timer.register_event(min_seconds_remaining * 1000)` which scheduled the next update at the token expiration time, not at 1-second intervals for UI updates.

**Solution**: 
1. Changed to use `sleep_ms(1000)` for 1-second update intervals using system timers
2. Added `COUNTDOWN_UPDATE_INTERVAL_MS` constant (1000ms) for clarity
3. Handled `u64::MAX` initial state in `TokenCard` component
4. Used cross-platform `sleep_ms()` which uses tokio on native and setTimeout on WASM

**Files Changed**:
- `src/components/features/totp.rs`: Timer loop and TokenCard component
- `src/helpers/async_utils.rs`: Already had cross-platform sleep implementation
