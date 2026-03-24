---
description: Timer and icon usage guidelines
label: timer_usage_guidelines
limit: 5000
read_only: false
---
## Timer Usage Guidelines

### Platform-Agnostic Timers
Use `sleep_ms(ms: u64)` from `helpers/async_utils.rs` for all async delays:
- **WASM**: Uses `js_sys::Promise` with `setTimeout`
- **Native**: Uses `tokio::time::sleep`

### Avoid
- `std::thread::sleep()` - blocking, not async-friendly
- `std::time::Instant` - panics on WASM
- `std::time::SystemTime::now()` - panics on WASM
- Direct `tokio::time::sleep()` - use `sleep_ms()` for consistency

### Countdown Timer Pattern
Use the `use_countdown` hook from `helpers/hooks.rs` instead of manual `use_future` loops:
```rust
use crate::helpers::hooks::use_countdown;

let mut remaining_secs = use_countdown(0); // starts paused at 0
remaining_secs.set(120); // starts counting down from 120
// reads as remaining_secs() -> u64
```

### Icons
Always use iconify icons for consistency. Two prefixes are available:
- **`line-md`**: Animated/general icons (loading, account, security, alerts)
- **`heroicons`**: Solid UI icons (arrows, links, trash, signals, etc.)

Examples:
- Loading/spinner: `icon-[line-md--loading-twotone-loop]`
- Account: `icon-[line-md--account-add]`
- Security: `icon-[line-md--security-twotone]`
- Alert: `icon-[line-md--alert-circle-twotone-loop]`
- Back arrow: `icon-[heroicons--arrow-left]`
- Network: `icon-[heroicons--wifi]` / `icon-[heroicons--signal-slash]`
- Delete: `icon-[heroicons--trash]`
