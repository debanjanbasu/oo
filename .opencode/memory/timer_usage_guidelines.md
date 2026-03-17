---
description: Timer usage guidelines and fixes
label: timer_usage_guidelines
limit: 5000
read_only: false
---
## Timer Usage Guidelines

### Platform-Agnostic Timers
Use `sleep_ms(ms: u64)` from `helpers/async_utils.rs` for all async delays:
- **WASM**: Uses `js_sys::Promise` with `setTimeout` (JavaScript's native timer)
- **Native**: Uses `tokio::time::sleep` (Rust's async runtime timer)

### Avoid
- `std::thread::sleep()` - blocking, not async-friendly
- `std::time::Instant` - panics on WASM
- `std::time::SystemTime::now()` - panics on WASM
- Direct `tokio::time::sleep()` - use `sleep_ms()` for consistency

### Countdown Timers Pattern
```rust
use_future(move || async move {
    loop {
        let secs = remaining_secs();
        
        if secs > 0 {
            let new_secs = secs.saturating_sub(1);
            if new_secs == 0 {
                // Timer expired
            } else {
                remaining_secs.set(new_secs);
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
- etc.

### Fixed Issues
1. **QR Scanner**: Changed `std::thread::sleep(250ms)` to `sleep_ms(250).await`
2. **Complete Setup Spinner**: Changed DaisyUI loading classes to `icon-[line-md--loading-alt-loop]`
3. **Offline Banner Spinner**: Changed DaisyUI loading classes to `icon-[line-md--loading-alt-loop]`
