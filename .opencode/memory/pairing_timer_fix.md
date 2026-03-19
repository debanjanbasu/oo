---
description: Available for reuse
label: pairing_timer_fix
limit: 5000
read_only: false
---
## Page Text Sizing Convention (CenteredPage)
- Outer wrapper: `w-full max-w-md text-xs` (always include `text-xs`)
- Page heading (h1): `text-base font-bold` (never `text-xl`+)
- Section headings (h2): `text-sm font-semibold` (never `card-title`)
- Body text: inherit `text-xs` from wrapper
- Inputs/buttons: `-sm` variants (`input-sm`, `btn-sm`)
- AVOID DaisyUI `card-title` inside `text-xs` pages — it overrides to ~1.25rem
