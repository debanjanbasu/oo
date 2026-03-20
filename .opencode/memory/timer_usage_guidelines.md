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
```rust
use_future(move || async move {
    loop {
        let secs = remaining_secs();
        if secs > 0 {
            let new_secs = secs.saturating_sub(1);
            remaining_secs.set(new_secs);
            if new_secs == 0 {
                // Timer expired
            }
        }
        sleep_ms(1000).await;
    }
});
```

### Icons
Always use iconify icons (line-md) for consistency:
- Loading/spinner: `icon-[line-md--loading-twotone-loop]`
- Account: `icon-[line-md--account-add]`
- Security: `icon-[line-md--security-twotone]`
- Alert: `icon-[line-md--alert-circle-twotone-loop]`
