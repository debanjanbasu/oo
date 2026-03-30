# DaisyUI Component Integration Plan

## Context

The app (a local-first, decentralized P2P AI platform) already uses ~24 DaisyUI components extensively. DaisyUI v5.5.19 introduces several new/updated components and improvements. This plan integrates 10 DaisyUI components that improve UI consistency, reduce custom CSS, and add visual polish.

---

## Tier 1 — Quick Wins (class swaps, no logic change)

### 1. Replace `title` attr with `tooltip` on ActivityBar

**File**: `src/components/overlays/activity_bar.rs:74`

**Current**: `title: tooltip` native browser tooltip
**New**: DaisyUI `tooltip tooltip-bottom` wrapper with `data-tip` attribute

```rust
// Before (line 73-76):
div {
    class: "fixed top-[max(...)] right-2 z-50 ... cursor-pointer",
    title: tooltip,
    onclick: move |_| show_activity_modal(),
    ...
}

// After:
div {
    class: "tooltip tooltip-bottom fixed top-[max(...)] right-2 z-50 ... cursor-pointer",
    "data-tip": tooltip,
    onclick: move |_| show_activity_modal(),
    ...
}
```

Remove `title: tooltip,` and add `"data-tip": tooltip,` + `tooltip tooltip-bottom` to class string.

---

### 2. Replace manual progress bar with `progress` on TOTP TokenCard

**File**: `src/components/features/totp.rs:267-272`

**Current**: Manual `div` with inline `style: "width: {percentage}%"`
**New**: Native `<progress>` element with DaisyUI styling

```rust
// Before (lines 267-272):
div { class: "w-full bg-base-200 rounded-full h-2",
    div {
        class: "bg-primary h-2 rounded-full",
        style: "width: {percentage}%",
    }
}

// After:
progress {
    class: "progress progress-primary w-full",
    value: display_remaining,
    max: token.period,
}
```

This replaces 6 lines of manual CSS divs with a semantic `<progress>` element. The `progress` class is styled by DaisyUI automatically.

---

## Tier 2 — Moderate (structural RSX changes)

### 3. Replace accordion-based wizard with `Steps` component on PostRegister

**File**: `src/components/overlays/post_register.rs`

**Current**: 4 `StepCollapse` components using `collapse collapse-arrow join-item` with radio inputs
**New**: Add a horizontal `steps` indicator above the collapses, keep collapses for interaction

Add a step progress bar between the heading and the collapse group:

```rust
// Insert after line 103 (after the heading div), before line 104 (the join-vertical div):
ul { class: "steps steps-horizontal w-full mb-4 text-xs",
    li { class: class!("step", if draft.read().terms { "step-primary" }),
        "Terms"
    }
    li { class: class!("step", if draft.read().dob_confirmed { "step-primary" }),
        "Profile"
    }
    li { class: class!("step", if is_pin_valid() { "step-primary" }),
        "Security"
    }
    li { class: class!("step", if draft.read().biometric_verified { "step-primary" }),
        "Biometrics"
    }
}
```

Keep the existing `StepCollapse` accordion for interactive step content — the `steps` bar is a non-interactive progress indicator showing which steps are complete. This gives users a clear visual of their onboarding progress while preserving the existing expand/collapse behavior.

---

### 4. Add `Countdown` digits to TOTP remaining seconds

**File**: `src/components/features/totp.rs:273-276`

**Current**: Static text `"{display_remaining}s remaining"`
**New**: DaisyUI `countdown` with animated digit transitions

```rust
// Before (lines 273-276):
div { class: "flex justify-between text-[10px] mt-1 opacity-50",
    span { "{display_remaining}s remaining" }
    span { "{token.period}s cycle" }
}

// After:
div { class: "flex justify-between text-[10px] mt-1 opacity-50",
    div { class: "flex items-center gap-0.5",
        span { class: "countdown font-mono",
            span {
                style: format!("--value:{display_remaining};"),
                "aria-live": "polite",
                "aria-label": "{display_remaining}",
            }
        }
        span { "s remaining" }
    }
    span { "{token.period}s cycle" }
}
```

The `countdown` CSS class adds a smooth digit-flip transition when `--value` changes.

---

### 5. Use `Stat` blocks in ActivityModal summary section

**File**: `src/components/overlays/activity_modal.rs:82-113`

**Current**: Inline flex items with icons and text for network/sync/dead-letter status
**New**: Replace with `stats` container and `stat` blocks for key metrics

```rust
// Replace lines 82-113 with:
div { class: "stats stats-vertical shadow w-full mb-4 text-xs",
    div { class: "stat",
        div { class: "stat-title", "Connection" }
        div { class: class!("stat-value text-lg",
            if network.is_attached { "text-secondary" } else { "text-error" }
        ),
            "{connection_text}"
        }
        if sync.in_progress {
            div { class: "stat-desc",
                span { class: "icon-[line-md--loading-twotone-loop] text-primary size-3 inline" }
                " Syncing…"
            }
        }
    }
    div { class: "stat",
        div { class: "stat-title", "Pending" }
        div { class: "stat-value text-lg", "{sync.pending_count}" }
        div { class: "stat-desc", "queued operations" }
    }
    if sync.dead_letter_count > 0 {
        div { class: "stat",
            div { class: "stat-title text-error", "Failed" }
            div { class: "stat-value text-lg text-error", "{sync.dead_letter_count}" }
            div { class: "stat-desc text-error", "dead letter items" }
        }
    }
}
```

---

### 6. Use `Status` indicator on ActivityBar network dot

**File**: `src/components/overlays/activity_bar.rs:72-82`

**Current**: Uses icon spans for network quality (heroicons wifi/signal/signal-slash)
**New**: Add a `status` dot alongside the icon for quick at-a-glance color

```rust
// In the rsx block (line 72-82), after {network_icon}:
span {
    class: class!("status status-xs",
        match network.attachment_quality {
            AttachmentQuality::FullyAttached | AttachmentQuality::OverAttached => "status-success",
            AttachmentQuality::Strong | AttachmentQuality::Good => "status-success",
            AttachmentQuality::Weak => "status-warning",
            AttachmentQuality::Unknown => "status-error animate-ping",
        }
    ),
}
```

Insert this between `{network_icon}` and the activity icon check. Add `status status-sm` with appropriate color modifier. Only animate-ping when offline to indicate disconnection.

---

### 7. Add `Skeleton` loading states

**Files**:
- `src/components/features/totp.rs` — TOTP card loading
- `src/components/features/chat/chat_list.rs` — Contact list loading
- `src/components/settings/account.rs` — Account header loading

**Pattern**: Add `skeleton` divs when data is loading/uninitialized.

**TOTP** (`totp.rs`): Before tokens are loaded, render 2 skeleton cards:
```rust
// When tokens list is empty and loading:
div { class: "space-y-4",
    for _ in 0..2 {
        div { class: "card bg-base-100 shadow",
            div { class: "card-body p-4",
                div { class: "skeleton h-4 w-24 mb-2" }
                div { class: "skeleton h-3 w-32 mb-4" }
                div { class: "skeleton h-8 w-full mb-2" }
                div { class: "skeleton h-2 w-full" }
            }
        }
    }
}
```

**ChatList** (`chat_list.rs`): When contacts are loading:
```rust
// Before contacts load, render skeleton rows:
div { class: "space-y-1",
    for _ in 0..3 {
        div { class: "flex items-center gap-3 p-3",
            div { class: "skeleton w-10 h-10 rounded-full shrink-0" }
            div { class: "flex-1",
                div { class: "skeleton h-4 w-24 mb-1" }
                div { class: "skeleton h-3 w-16" }
            }
        }
    }
}
```

Implementation: Add a `loading` signal that's true until the first data fetch completes. Show skeletons when `loading && contacts.is_empty()`.

---

## Tier 3 — Feature Additions (new functionality)

### 8. Add `Timeline` to ActivityModal for operation history

**File**: `src/components/overlays/activity_modal.rs`

Add a new section between "Pending Queue" and "Dead Letter Queue" showing recent completed operations as a compact timeline:

```rust
// New section after pending queue (after line 141):
div { class: "mb-4",
    h4 { class: "text-xs font-semibold mb-2 text-base-content/70", "History" }
    ul { class: "timeline timeline-compact timeline-vertical",
        // Show last 5 items from pending_items + dl_items, sorted by created_at
        for op in recent_ops.iter() {
            li {
                div { class: "timeline-start text-[10px] text-base-content/50",
                    "{format_time(op.created_at)}"
                }
                div { class: "timeline-middle",
                    span { class: class!("status status-xs",
                        if op.last_error.is_empty() { "status-success" } else { "status-error" }
                    ) }
                }
                div { class: "timeline-end timeline-box text-xs",
                    "{op_type_name(op.op_type)}"
                }
                hr {}
            }
        }
    }
}
```

This provides a quick visual scan of what happened recently without reading through the full queue lists.

---

### 9. Add `Filter` to ChatList for contact filtering

**File**: `src/components/features/chat/chat_list.rs`

Add a filter bar between the heading and the contacts list:

```rust
// Insert after line 53 (after the alert div), before line 62:
let mut filter = use_signal(|| "all");

div { class: "join mb-3",
    input {
        class: "btn btn-xs join-item",
        r#type: "radio",
        name: "contact-filter",
        "aria-label": "All",
        checked: filter() == "all",
        onchange: move |_| filter.set("all"),
    }
    input {
        class: "btn btn-xs join-item",
        r#type: "radio",
        name: "contact-filter",
        "aria-label": "Pending",
        checked: filter() == "pending",
        onchange: move |_| filter.set("pending"),
    }
}
```

Then filter the contacts iteration:
```rust
// In the contacts loop (line 75):
for contact in contacts.read().iter().filter(|c| {
    match filter().as_str() {
        "pending" => c.conversation_record_key.is_empty(),
        _ => true,
    }
}) {
```

This uses the project's existing `join` pattern for radio button groups — no new component needed, just DaisyUI's filter styling with `btn` radio inputs.

---

## Implementation Order

1. **Tier 1**: tooltip on activity bar, progress on TOTP (10 min total)
2. **Tier 2**: steps indicator on post-register, countdown on TOTP, stat on activity modal, status on activity bar, skeleton loaders (30 min total)
3. **Tier 3**: timeline in activity modal, filter on chat list (20 min total)

## Verification

- Run `cargo clippy --all-features` after each tier to ensure no lint violations
- Visual check: onboarding steps bar should highlight progressively as steps complete
- TOTP countdown should animate digit transitions on each second tick
- Activity modal stat blocks should show connection/pending/failed counts with semantic styling
- Network status dot should pulse red when offline
- Skeleton placeholders should show briefly before data loads
- Chat filter should toggle between All and Pending views
