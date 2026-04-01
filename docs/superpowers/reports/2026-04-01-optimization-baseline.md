# Optimization Baseline (Pre/Post Snapshot Context)

Date: 2026-04-01
Branch: `opt/aggregated-optimization`
Workspace: `.worktrees/opt-aggregated-optimization`

## Command Baseline

- `cargo check --features desktop`: pass (executed repeatedly during implementation validation)
- `cargo clippy --features desktop`: pass (executed repeatedly during implementation validation)
- `dotenvx run -- /Users/M061230/.cargo/bin/dx build --platform desktop`: pass in latest run (see results doc for captured output window)

## Manual Baseline Matrix (Reference)

This baseline is used as the comparison template for the final matrix:

1. Startup to first interactive screen (3 runs, median)
2. Sync queue drain behavior under representative pending ops
3. DHT value-change burst behavior (qualitative responsiveness + no starvation)

## Environment Notes

- Platform: macOS (darwin)
- Toolchain: nightly Rust (project standard)
- Build mode: desktop feature/profile via `dx build`
- This pass was run in a high-change greenfield phase with no new test files by request.
