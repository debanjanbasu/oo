# Native Rendering Migration Plan

Migrate from webview-based rendering (`dioxus/desktop` + `dioxus/mobile`) to GPU-native rendering (`dioxus/native` via Blitz + Vello + WGPU). One `native` feature replaces both `desktop` and `mobile`.

## Architecture

```
┌──────────────────────────────────────────────────┐
│                  Dioxus VirtualDOM                │
├──────────────┬───────────────────────────────────┤
│  web feature │          native feature           │
│  (unchanged) │  (replaces desktop + mobile)      │
├──────────────┼───────────────────────────────────┤
│  dioxus-web  │  dioxus-native                    │
│  DOM/WASM    │  ├─ Blitz (Stylo CSS + Taffy)     │
│              │  ├─ Vello (GPU vector graphics)   │
│              │  ├─ WGPU (Metal/Vulkan/DX12)      │
│              │  ├─ winit (windowing)              │
│              │  └─ AccessKit (a11y)               │
└──────────────┴───────────────────────────────────┘
```

## Platform Matrix

| Feature  | Targets                          | Renderer         | WGPU | Camera       |
|----------|----------------------------------|------------------|------|--------------|
| `native` | macOS                            | Vello/Metal      | ✅   | nokhwa (AVF) |
| `native` | Windows                          | Vello/DX12       | ✅   | nokhwa (MSMF)|
| `native` | Linux                            | Vello/Vulkan     | ✅   | nokhwa (V4L2)|
| `native` | iOS device                       | Vello/Metal      | ✅   | nokhwa (AVF) |
| `native` | iOS simulator                    | Vello CPU        | ❌   | no camera    |
| `native` | Android device                   | Vello/Vulkan     | ✅   | nokhwa       |
| `native` | Android emulator                 | Vello/Vulkan¹    | ✅   | emulated     |
| `web`    | Browser (WASM)                   | DOM              | ❌   | getUserMedia |

¹ Requires Vulkan-capable emulator (API 30+, host GPU enabled).

iOS simulator uses a CPU fallback renderer — the full app works but `use_wgpu` / `CustomPaintSource` are unavailable (no live camera preview). All other features (layout, CSS, events, animations) work identically.

---

## Phase 1: Foundation — Feature flag + CSS fixes

**Goal**: Native desktop builds compile and render correctly.

### 1.1 Update `Cargo.toml`

Switch to the Dioxus fork (with latest `native-dom` from Blitz) and update features:

```toml
[dependencies]
dioxus = { git = "https://github.com/debanjanbasu/dioxus.git", features = ["router"] }
manganis = { git = "https://github.com/debanjanbasu/dioxus.git" }

[features]
default = ["native"]
web = ["dioxus/web", "veilid-core/default-wasm"]
native = ["dioxus/native", "veilid-core/default-tokio"]
# DELETE: desktop, mobile (replaced by native)
```

### 1.2 Remove `eval()` — theme switching (`main.rs`)

**Current**: `eval("document.documentElement.setAttribute('data-theme',…)")`

**Replace**: Set `data-theme` on a Dioxus-controlled root `div`. DaisyUI's `[data-theme]` works on any element.

```rust
// App() root:
div {
    "data-theme": match THEME.read().as_str() {
        "light" => "bumblebee",
        "dark" => "bumblebee-dark",
        _ => "",
    },
    class: "h-screen overflow-hidden",
    // rest of app…
}
```

Delete the `use_effect` + `eval` block (lines 140–148).

### 1.3 Remove `eval()` — chat scroll (`conversation_view.rs`)

**Current**: `eval("el.scrollTop = el.scrollHeight")`

**Replace**: CSS `flex-direction: column-reverse` pins scroll to bottom automatically.

```rust
div {
    id: "chat-messages",
    class: "flex-1 flex flex-col-reverse overflow-y-auto space-y-reverse space-y-2 p-2",
    // Render messages in reverse — newest first in DOM, column-reverse shows bottom-up
    for msg in messages.read().iter().rev() { /* bubble */ }
}
```

Delete the `use_effect` + `eval` block (lines 44–53).

### 1.4 Remove `showModal()` — delete modal + modal helper

**Current**: `account.rs` uses `<dialog>` + `<form method="dialog">` with `use_modal_opener` (`modal.rs`), which calls `showModal()` via `web-sys Reflect::get`. This won't work on native — no real JS DOM elements.

**Files to change**:
- `components/settings/modal.rs` — `use_modal_opener` helper (uses `Reflect::get` for `showModal`)
- `components/settings/account.rs:218–243` — `<dialog id="delete-confirm-modal">` + `<form method="dialog">`

**Replace both** with signal-driven modals (same pattern as `ActivityModal`):

```rust
let mut show_delete = use_signal(|| false);

// Trigger:
onclick: move |_| show_delete.set(true),

// Modal:
if show_delete() {
    div { class: "modal modal-open",
        onclick: move |_| show_delete.set(false),
        div { class: "modal-box",
            onclick: |e| e.stop_propagation(),
            // content + Cancel/Delete buttons with show_delete.set(false)
        }
    }
}
```

Audit all `use_modal_opener` call sites — if `modal.rs` is the only consumer, delete it entirely.

### 1.5 CSS fixes (`overrides.css` + `shared_widgets.rs`)

| File | Line | Change |
|------|------|--------|
| `overrides.css` | 10 | `height: 100dvh` → `height: 100vh` |
| `shared_widgets.rs` | 13 | `h-dvh` → `h-screen` |
| `nav_layout.rs` | 313 | `h-dvh` → `h-screen` |

The `:user-invalid` / `:has()` rules in `overrides.css` stay — they're progressive enhancement that works on webview and degrades gracefully (no-op) on native.

### 1.6 Verify

```bash
# Desktop native
dotenvx run -- dx build --platform native

# Web (regression check)
dotenvx run -- dx build --platform web
```

---

## Phase 2: Native clipboard

**Goal**: Copy/paste works on all native platforms using the same FFI pattern as biometrics and deep links.

### 2.1 Platform approach

| Platform | Approach | Implementation |
|----------|----------|----------------|
| iOS/macOS | `ClipboardPlugin` in Swift (`UIPasteboard`/`NSPasteboard`) | `manganis::ffi("native/apple")` |
| Android | `ClipboardPlugin` in Kotlin (`ClipboardManager`) | `manganis::ffi("native/android")` |
| Windows | `windows-rs` (`DataPackage` / `Clipboard`) | Already a dep |
| Linux | `arboard` (X11/Wayland) | Add as Linux-only dep |
| WASM | `navigator.clipboard` API | Already works |

No new cross-platform crate needed — reuse the existing `manganis::ffi` pattern for Apple/Android, `windows-rs` for Windows, and `arboard` only as a Linux fallback.

### 2.2 Add Swift clipboard plugin (`native/apple/ClipboardPlugin.swift`)

```swift
import Foundation
#if canImport(UIKit)
import UIKit
#elseif canImport(AppKit)
import AppKit
#endif

@objc public class ClipboardPlugin: NSObject {
    @objc public func copyText(_ text: String) {
        #if canImport(UIKit)
        UIPasteboard.general.string = text
        #elseif canImport(AppKit)
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(text, forType: .string)
        #endif
    }
}
```

### 2.3 Add Kotlin clipboard plugin (`native/android/ClipboardPlugin.kt`)

```kotlin
package com.oo.plugins

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context

class ClipboardPlugin(private val context: Context) {
    fun copyText(text: String) {
        val clipboard = context.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
        clipboard.setPrimaryClip(ClipData.newPlainText("oo", text))
    }
}
```

### 2.4 Add Linux-only `arboard` dependency

```toml
[target.'cfg(target_os = "linux")'.dependencies]
arboard = "3"
```

### 2.5 Update clipboard helper (`helpers/platform/share.rs`)

```rust
// ---------------------------------------------------------------------------
// iOS / macOS – Swift via ObjC runtime
// ---------------------------------------------------------------------------
#[cfg(any(target_os = "ios", target_os = "macos"))]
#[manganis::ffi("native/apple")]
extern "Swift" {
    pub type ClipboardPlugin;
    pub fn copyText(this: &ClipboardPlugin, text: String);
}

// ---------------------------------------------------------------------------
// Android – Kotlin via JNI
// ---------------------------------------------------------------------------
#[cfg(target_os = "android")]
#[manganis::ffi("native/android")]
extern "Kotlin" {
    pub type ClipboardPlugin;
    pub fn copyText(this: &ClipboardPlugin, text: String);
}

// ---------------------------------------------------------------------------
// WASM – navigator.clipboard (keep existing implementation)
// ---------------------------------------------------------------------------
#[cfg(target_arch = "wasm32")]
pub async fn copy_to_clipboard(text: &str) {
    // Keep existing web-sys navigator.clipboard implementation
    // Remove the eval("execCommand('copy')") fallback
}

// ---------------------------------------------------------------------------
// Native – dispatch by platform
// ---------------------------------------------------------------------------
#[cfg(not(target_arch = "wasm32"))]
pub async fn copy_to_clipboard(text: &str) {
    let text = text.to_string();
    crate::helpers::spawn_blocking(move || {
        // Apple (iOS/macOS)
        #[cfg(any(target_os = "ios", target_os = "macos"))]
        {
            if let Ok(plugin) = ClipboardPlugin::new() {
                let _ = copyText(&plugin, text);
            }
        }
        // Android
        #[cfg(target_os = "android")]
        {
            if let Ok(plugin) = ClipboardPlugin::new() {
                let _ = copyText(&plugin, text);
            }
        }
        // Windows
        #[cfg(target_os = "windows")]
        {
            // Use windows-rs Clipboard API
            // (implementation TBD — similar to biometric.rs Windows block)
        }
        // Linux
        #[cfg(target_os = "linux")]
        {
            if let Err(e) = arboard::Clipboard::new().and_then(|mut cb| cb.set_text(&text)) {
                dioxus::logger::tracing::warn!("Clipboard copy failed: {e}");
            }
        }
    });
}
```

---

## Phase 3: Unified QR scanner with `nokhwa`

**Goal**: Replace 5 platform-specific camera implementations with one Rust crate.

### 3.1 Current state (what gets replaced)

| Platform | Current implementation | Lines |
|----------|----------------------|-------|
| iOS/macOS | Swift FFI via `#[manganis::ffi]` | ~10 |
| Android | Kotlin FFI via `#[manganis::ffi]` | ~8 |
| Windows | `MediaCapture` + `rqrr` | ~90 |
| WASM | `getUserMedia` + canvas + `rqrr` | ~100 |
| Linux | no-op fallback | ~15 |

### 3.2 New native camera backend

Add to `Cargo.toml`:

```toml
[target.'cfg(not(target_arch = "wasm32"))'.dependencies]
nokhwa = { version = "0.10", features = ["input-native"] }
```

Replace all non-WASM paths in `qr_scanner.rs` with:

```rust
#[cfg(not(target_arch = "wasm32"))]
pub fn can_scan() -> bool {
    nokhwa::query(nokhwa::utils::ApiBackend::Auto)
        .map(|devices| !devices.is_empty())
        .unwrap_or(false)
}

#[cfg(not(target_arch = "wasm32"))]
pub async fn scan_async() -> String {
    spawn_blocking(|| {
        let index = nokhwa::utils::CameraIndex::Index(0);
        let requested = nokhwa::utils::RequestedFormat::new::<nokhwa::pixel_format::LumaFormat>(
            nokhwa::utils::RequestedFormatType::AbsoluteHighestResolution,
        );
        let mut camera = nokhwa::Camera::new(index, requested).ok()?;
        camera.open_stream().ok()?;

        for _ in 0..120 {  // ~60s at 2fps
            if let Ok(frame) = camera.frame() {
                let (w, h) = (frame.resolution().width() as usize, frame.resolution().height() as usize);
                let pixels = frame.buffer();
                if let Some(code) = decode_greyscale(pixels, w, h) {
                    return Some(code);
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(500));
        }
        None
    }).await.unwrap_or_default().unwrap_or_default()
}

fn decode_greyscale(pixels: &[u8], w: usize, h: usize) -> Option<String> {
    let mut img = rqrr::PreparedImage::prepare_from_greyscale(w, h, |x, y| {
        pixels.get(y * w + x).copied().unwrap_or(0)
    });
    img.detect_grids()
        .into_iter()
        .find_map(|g| g.decode().ok().map(|(_, content)| content))
}
```

WASM path stays unchanged.

### 3.3 Delete platform FFI code

Remove from `qr_scanner.rs`:
- iOS Swift FFI block (`#[manganis::ffi("native/apple")]`)
- Android Kotlin FFI block (`#[manganis::ffi("native/android")]`)
- Windows `MediaCapture` module (`windows_impl`)
- Linux fallback module

The `native/apple/` and `native/android/` directories stay — they're shared across biometrics, deep links, and clipboard. Only remove the QR-specific classes if they exist as separate files.

---

## Phase 4: GPU camera preview via `use_wgpu`

**Goal**: Live camera viewfinder rendered as a WGPU texture inside `<canvas>`.

### 4.1 Create `CameraPreviewSource`

```rust
// src/helpers/platform/camera_preview.rs
#[cfg(all(not(target_arch = "wasm32"), not(all(target_os = "ios", target_abi = "sim"))))]
use anyrender_vello::{CustomPaintCtx, CustomPaintSource, TextureHandle};

pub struct CameraPreviewSource {
    camera: nokhwa::Camera,
    qr_callback: Arc<Mutex<Option<String>>>,
    // texture state…
}

impl CustomPaintSource for CameraPreviewSource {
    fn render(&mut self, ctx: CustomPaintCtx<'_>, width: u32, height: u32, _scale: f64) -> Option<TextureHandle> {
        let frame = self.camera.frame().ok()?;
        // Upload frame pixels to WGPU texture
        let texture = self.upload_frame(&ctx, &frame, width, height);
        // Async QR decode
        self.try_decode_qr(&frame);
        Some(texture)
    }
}
```

### 4.2 Update `QrScannerOverlay` component

```rust
#[cfg(all(not(target_arch = "wasm32"), not(all(target_os = "ios", target_abi = "sim"))))]
{
    let canvas_id = use_wgpu(|| CameraPreviewSource::new(qr_result.clone()));
    rsx! {
        canvas {
            "data-custom-paint-source": "{canvas_id}",
            style: "width: 100%; height: 100%;",
        }
    }
}
#[cfg(target_arch = "wasm32")]
{
    // Existing getUserMedia + HTML video + canvas path (unchanged)
}
#[cfg(all(target_os = "ios", target_abi = "sim"))]
{
    // File picker only (no live preview on iOS sim)
}
```

---

## Phase 5: Mobile builds

**Goal**: iOS and Android build and run with native renderer.

### 5.1 Build commands

```bash
# iOS device
dotenvx run -- dx build --platform native --target aarch64-apple-ios

# iOS simulator
dotenvx run -- dx build --platform native --target aarch64-apple-ios-sim

# Android
dotenvx run -- dx build --platform native --target aarch64-linux-android
```

### 5.2 Platform-specific adjustments

- **iOS entitlements**: Camera usage description already in `Entitlements.plist` / `Info.plist`
- **Android permissions**: Camera permission already requested. `nokhwa` uses V4L2 on Android — verify it works or fall back to Camera2 API
- **Safe area insets**: `env(safe-area-inset-*)` in CSS — verify Blitz handles these (may need winit's `safe_area_insets` API instead)
- **Deep links**: Verify `oo://` scheme works with native renderer's `NavigationProvider`

### 5.3 Touch events

Blitz roadmap 0.3 includes touch events. If not available yet:
- Basic tap works via pointer events (already implemented)
- Swipe gestures and multi-touch may not work initially
- Verify scroll/fling behavior (Blitz has `ScrollAnimationState` with fling physics)

---

## Phase 6: Cleanup + docs

### 6.1 Remove dead code

- Remove QR-specific FFI blocks from `qr_scanner.rs` (replaced by `nokhwa`)
- Keep `native/apple/` and `native/android/` — still used for biometrics, deep links, and clipboard
- Keep `windows` crate — still used for biometrics (Windows Hello) and clipboard
- Remove `windows::Media::Capture` features from `Cargo.toml` (replaced by `nokhwa`)
- Remove `rqrr` from WASM-only dep if now used cross-platform (move to general deps)

### 6.2 Update documentation

- **`README.md`**: Update build commands, remove desktop/mobile feature references
- **`AGENTS.md`**: Update feature table, platform matrix, build commands
- **`Dioxus.toml`**: Verify native platform config

### 6.3 Update `Cargo.toml` cleanup

Remove features that no longer apply:
```toml
# REMOVE:
# desktop = [...]
# mobile = [...]

# Remove MediaCapture-specific Windows features (keep Security_Credentials_UI for biometrics):
# windows = { version = "0.62", features = [
#     "Security_Credentials_UI",  # KEEP — Windows Hello biometrics
#     "Foundation",               # KEEP — needed by Security_Credentials_UI
#     # REMOVE: "Graphics_Imaging", "Media", "Media_Capture", "Storage_Streams"
# ] }

# rqrr moves from wasm-only to general deps:
[dependencies]
rqrr = { version = "0.10", default-features = false }
# REMOVE from [target.'cfg(any(target_os = "windows", target_arch = "wasm32"))'.dependencies]
```

---

## Dioxus fork status

We maintain a Dioxus fork at `github.com/debanjanbasu/dioxus` with the following changes over upstream (`DioxusLabs/dioxus`):

### Already completed

- ✅ **`packages/native-dom/`**: Synced from latest Blitz (`dioxus-native-dom`) — adds `onmounted`, pointer/scroll/wheel events, `NodeHandle` + `RenderedElementBacking`
- ✅ **`packages/native/`**: Updated for winit 0.31 + latest Blitz APIs (`BlitzShellProxy`, `proxy_wake_up`, `&dyn ActiveEventLoop`, non-generic `NetProvider`/`NetHandler`)
- ✅ **Workspace `Cargo.toml`**: `anyrender*` switched from git to crates.io (0.8) to match Blitz; `blitz-*` deps point at `DioxusLabs/blitz.git`; `data-uri` feature added to `dioxus-native`

### Still unimplemented in Blitz (will panic if triggered)

- ❌ `convert_drag_data` — `ondragstart/ondrop/ondragover/ondragend`
- ❌ `convert_touch_data` — `ontouchstart/ontouchmove/ontouchend/ontouchcancel`
- ❌ `convert_clipboard_data` — clipboard events
- ❌ `convert_animation_data` — CSS animation events
- ❌ `convert_composition_data` — IME composition
- ❌ `convert_cancel_data`, `convert_image_data`, `convert_media_data`, `convert_selection_data`, `convert_toggle_data`

**Guard drag/touch in `nav_layout.rs`** to prevent runtime panics:

```rust
// nav_layout.rs — disable drag/touch reordering on native
#[cfg(not(feature = "native"))]
ondragstart: { /* ... */ },
#[cfg(not(feature = "native"))]
ontouchstart: { /* ... */ },
// etc.
```

## Deep link handling

The native renderer uses `MemoryHistory` for routing (no browser URL bar). Deep links (`oo://pair?data=...`) currently use platform FFI (`DeepLinkPlugin` via Swift/Kotlin). Under native rendering:

- **Desktop**: Deep links work via OS URL scheme registration. The `Dioxus.toml` `[deep_links] schemes = ["oo"]` config tells `dx` to register the scheme. The app receives the URL via OS-level mechanisms (not the webview). **You may need to wire winit's activation URL into your `pending_url()` function.**
- **iOS/Android**: Deep links work the same way — OS delivers the URL to the app process. The FFI plugins should still work since they use `target_os` cfg, not renderer cfg.
- **Web**: Uses `window.location` parsing (unchanged).

## Navigation: external links

The `link_handler.rs` in dioxus-native uses `webbrowser::open()` for `http`/`https`/`mailto` links. Your "About" section has external links to Veilid/Automerge/Dioxus/Zstd URLs — these will open in the system browser. This is correct behavior for a native app.

## File dialog

Blitz-shell includes `rfd` (Rust File Dialog) behind the `file_dialog` feature. This is available for native desktop only (not iOS/Android). Could replace the WASM file-picker approach for QR image upload on desktop — but `nokhwa` camera is a better solution anyway.

## Accessibility

Blitz builds a full AccessKit accessibility tree from the DOM (`blitz-dom/src/accessibility.rs`). It maps HTML elements to AccessKit roles:
- `button` → `Role::Button`
- `a` → `Role::Link`
- `input` → `Role::TextInput`
- Text nodes → `Role::StaticText` with `set_value(text_content())`

This gives your app native screen reader support (VoiceOver, Narrator, Orca) for free. The webview renderer delegates to the webview's built-in a11y, which is inconsistent. **No code changes needed** — just ensure semantic HTML elements are used (you already do this).

## Known compatibility issues in this codebase

Issues found in a full codebase audit that interact with Blitz limitations:

| Issue | Files | Impact | Workaround |
|-------|-------|--------|------------|
| `<select>` dropdowns | `account.rs:104`, `snapshots.rs:93` | Won't render — Blitz doesn't implement `<select>` | Replace with custom DaisyUI dropdown component |
| `type="password"` inputs (10 places) | `login_signup.rs`, `pin_gate.rs`, `pairing.rs`, `password_change.rs`, `pin_change.rs` | Text visible — Blitz doesn't mask password inputs | Custom masking component or wait for upstream |
| `backdrop-blur-sm` | `activity_bar.rs:128`, `qr_scanner_overlay.rs:58` | Blur invisible — `backdrop-filter` not rendered | Replace with solid `bg-base-200/90` or `bg-black/50` |
| `use_modal_opener` (showModal via Reflect) | `modal.rs:21`, `account.rs` | Crashes — no JS DOM on native | Signal-driven modal (Phase 1.4) |

## Known limitations (Blitz pre-alpha)

These are upstream Blitz issues that affect UX but don't block the migration:

| Issue | Impact | Workaround |
|-------|--------|------------|
| `:valid`/`:invalid`/`:user-invalid` → `false` | Form validation CSS-only hints invisible | Signal-driven `validator-error` class (already the pattern) |
| `:focus-within`/`:focus-visible` → `false` | Focus ring/glow effects missing | Explicit `:focus` styling (which works) |
| `:placeholder-shown` → `false` | Floating label patterns break | Avoid floating labels |
| `backdrop-filter` not rendered | Modal backdrop blur missing | Solid `bg-black/50` overlay |
| Password input not masked | Credentials visible | Custom masking component or wait for upstream |
| `<select>` dropdown not implemented | Dropdowns don't render | Custom dropdown component |
| `overscroll-behavior` ignored | No rubber-band suppression | `overflow: hidden` on root (already have) |
| Drag & Drop events missing | Nav reordering non-functional | Disable reordering on native |
| Programmatic `scroll_to` → `NotSupported` | Can't scroll to element | CSS `flex-col-reverse` for chat; avoid `scroll_to` |

## What works well on Blitz (verified from source)

- ✅ `:has()` selector (Stylo relational selector matching fully wired)
- ✅ `::before`/`::after` pseudo-elements (real DOM nodes created from `content`)
- ✅ `@keyframes` + `animation` (Stylo animation engine with tick loop)
- ✅ `transition` (state tracking with Pending/Running/Finished)
- ✅ `transform` 2D (translate/rotate/scale/matrix via `stylo_to_kurbo.rs`)
- ✅ `@layer` cascade (Stylo native)
- ✅ CSS custom properties / variables
- ✅ `oklch()` colors
- ✅ `:hover`/`:active`/`:focus`/`:checked` (wired to ElementState)
- ✅ Flexbox, Grid, Block, Inline layout (Taffy)
- ✅ `box-shadow` (inset + outset with blur)
- ✅ Gradients (linear, radial)
- ✅ SVG rendering (usvg)
- ✅ `opacity` layers
- ✅ `z-index` stacking contexts
- ✅ Checkbox/Radio custom rendering
- ✅ Text input/textarea
- ✅ Border-collapse tables
- ✅ Floats
- ✅ AccessKit accessibility
