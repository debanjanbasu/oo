# Lints

The full stack is `deny` (rustc lints, clippy `all`/`pedantic`/`nursery`/`cargo`, plus `unwrap_used`, `expect_used`, `panic`, `print_*`, `todo`, `unimplemented`, etc. — see `Cargo.toml [lints]`). Tests are exempted via `clippy.toml` `allow-*-in-tests`. No `unsafe`, ever (`unsafe_code = "forbid"`).

Duplicate crates are allowed only through the auto-generated `allowed-duplicate-crates` list in `clippy.toml`; do not hand-edit it. It is regenerated from `Cargo.lock` by `scripts/sync-duplicates.ts`, which the weekly `update-deps` workflow runs automatically.