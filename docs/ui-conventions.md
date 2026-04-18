# UI Conventions

This document centralizes UI implementation rules for Tailwind, DaisyUI, CSS-first interaction patterns, and page sizing.

## Tailwind CSS (Current Best Practices)

Reference: [Tailwind CSS Documentation](https://tailwindcss.com)

Current Tailwind is CSS-first. Prefer configuring in CSS and avoid legacy `tailwind.config.js` unless migrating old code.

### Setup

See `tailwind.css` for the full config. Key plugins:

- `@tailwindcss/typography`
- `daisyui` (`bumblebee` light + `bumblebee-dark` OLED dark theme with `--prefersdark`)
- `@iconify/tailwind4` (line-md, heroicons)

Source scanning: `@source "./src/**/*.{rs,html,css}"`.

Theme preference (`"system"` / `"light"` / `"dark"`) is stored in `THEME`, persisted in `AppState`, and synced via DHT.

### Guidance

- Use `@import "tailwindcss";` not legacy `@tailwind base/components/utilities`.
- Keep class names statically detectable — avoid dynamic class-string construction from fragments.
- Use `@source` when classes come from external folders or generated strings.
- Use `@iconify/tailwind4` for icons (`icon-[line-md--alert-circle-twotone-loop]`).
- Use important suffix syntax (`class="font-bold!"`) when needed.
- Use `prose` (`@tailwindcss/typography`) for text-heavy containers.

---

## DaisyUI (Current Best Practices)

Reference: [DaisyUI Documentation](https://daisyui.com)

- Configure via CSS `@plugin` blocks, not JS config.
- Switch themes via `data-theme`, not arbitrary class names.
- Prefer semantic tokens (`primary`, `base-*`, `info`) for cross-theme consistency.
- Prefer semantic radius (`rounded-box`, `rounded-field`, `rounded-selector`).
- Avoid `@apply` for DaisyUI modifier classes; prefer component structure and theme tokens.
- Let `prose` handle heading sizes — avoid manual `text-2xl`, `font-bold` inside `prose`.

---

## Native CSS & HTML First

Prefer native browser capabilities over Rust-side UI state management. Reserve Dioxus signals for business logic and async state.

### Patterns to prefer

- Hidden checkbox + `:checked` + sibling/descendant selectors for show/hide toggles and animation triggers (e.g., `peer-checked:`, `#id:checked ~ *`).
- HTML `<details>`/`<summary>` for accordions and collapsible sections.
- Radio inputs for mutually-exclusive accordion steps (DaisyUI `collapse` with `name` group).
- CSS `::before`/`::after` with `:has()` for conditional indicators.
- `:valid` / `:invalid` / `:placeholder-shown` with `pattern` / `required` for validation hints.
- CSS `@keyframes` + class toggles for animations.
- Tailwind inline classes in RSX for styling. Use `overrides.css` only when DaisyUI `@layer` specificity blocks utilities.

### When Rust signals are appropriate

- Async operation state (loading, fetch results).
- Business logic derived from storage/network responses.
- Drag-and-drop reorder logic.
- Cross-component shared state via Context API.

### Anti-patterns to avoid

- Per-element boolean signals for visual-only class toggles.
- `format!`-assembled class strings for visual state.
- `use_signal` show/hide toggles where checkbox/`peer-checked`/`<details>` is enough.

---

## Dialogs & Overlays

For true modal UI, prefer the shared `components/shared/modal_dialog.rs` shell over ad-hoc fixed overlays.

- Use native `<dialog>` semantics for backdrop handling, Escape close, focus handoff, and focus return.
- Put `autofocus` on the intended starting control inside the modal body; the shared shell handles the surrounding modal behavior.
- Reserve custom fixed-position overlays for non-modal UI (toasts, passive banners, decorative layers) that should not trap focus.

---

## Page Text Sizing Convention

All full-page content rendered inside `CenteredPage` follows a shared sizing pattern. Avoid explicit `-xs`/`-sm` sizing classes on components (`btn`, `input`, `badge`, `checkbox`, `toggle`, `loading`, `prose`) and text (`text-xs`, `text-sm`) unless intentionally exceptional.

### Standard pattern

```rust
rsx! {
    CenteredPage {
        div { class: "w-full max-w-md",
            h1 { class: "text-base font-bold text-center mb-4", "Page Title" }
            // … page content …
        }
    }
}
```
