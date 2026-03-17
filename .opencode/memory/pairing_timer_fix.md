---
description: Learnings about pairing timer fix
label: pairing_timer_fix
limit: 5000
read_only: false
---
## Pairing Timer Countdown Fix

**Problem**: The QR code pairing timer was stuck at 5:00 and not counting down.

**Root Cause**: The `use_future` loop was checking `if remaining_secs() == 0 { return; }` on line 102. Since `remaining_secs` was initialized to 0, the future would return immediately on component mount. Even though `remaining_secs` was later set to 300 seconds when the QR code was generated, the `use_future` had already exited and wouldn't run again (since `use_future` only runs once).

**Solution**: Changed the timer logic to:
1. Continuously loop in `use_future` instead of exiting early
2. Wait for `remaining_secs` to become non-zero before starting countdown
3. Count down every second using `sleep_ms(1000)`
4. Reset the timer when it reaches 0

**Files Changed**:
- `src/components/auth/pairing.rs`: Fixed countdown timer loop logic

**Verification**: Timer now counts down correctly from 5:00 to 4:41 to 4:30 over 3 seconds.
