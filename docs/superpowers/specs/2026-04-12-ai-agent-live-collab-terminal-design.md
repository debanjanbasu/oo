# AI Agent Live Collaboration Terminal Design

Date: 2026-04-12
Status: Approved for planning
Scope: v1 design for an in-app AI coding terminal in `oo` with live multi-device and multi-user collaboration

## 1) Problem and Goal

`oo` currently has an AI route (`Route::Ai`) with a static placeholder view (`src/components/features/ai.rs`).

Goal: ship a production-grade AI coding experience that feels high-tempo and collaborative, where users can:

- Start a coding session on one device and continue instantly on another.
- Keep a running host process and stream it to multiple devices.
- Collaborate with multiple approved users in the same session.
- Use YOLO-style defaults without losing safety and auditability.

Design intent: feel as responsive and coordinated as multiplayer gameplay, without turning the product into a game UI.

## 2) Product Decisions Locked in Brainstorm

- Build inside this repository first (do not split to a separate OSS repo yet).
- Prioritize in-app integration over generic framework extraction.
- Use capability-first host election with automatic failover.
- Support multi-device streaming from day 1.
- Support multi-user collaboration in v1.
- Default to hybrid YOLO by role:
  - owner: YOLO Max
  - editor: YOLO Safe
  - observer: read-only
- Restrict collaboration to approved contacts/team list in v1.
- Keep policy fully configurable and versioned for future governance needs.

## 3) What We Learn from Reference Agents

### pi (`badlogic/pi-mono/packages/coding-agent`)

- Effective interaction stack is header + message stream + editor + footer.
- Strong keyboard-first command flow and slash-command discoverability.
- Startup is metadata-oriented; no required large ASCII splash.
- Terminal behavior is tool-driven shell execution, not only a standalone PTY emulator.

### opencode (`anomalyco/opencode`)

- Session and terminal state are treated as first-class persistent objects.
- Reconnect behavior expects reattach to existing PTY/session when possible.
- Terminal tabs and inactive-buffer persistence are tested explicitly.
- Permission/question/todo docking pattern keeps workflows fast and contextual.

### codex (`openai/codex`)

- Strong typed protocol boundaries around threads, turns, process I/O, and approvals.
- Resume/start semantics and turn-steer CAS style (`expectedTurnId`) help avoid stale writes.
- Structured streaming deltas for plans and outputs are easier to sync and replay.

## 4) Chosen Architecture

### 4.1 Session topology

- One active host runtime per `agent_session_id`.
- Many attached clients (same user multi-device and multi-user collaborators).
- Host provides authoritative ordering for action-plane mutations.

### 4.2 Capability-first host election

Any eligible participant device can request host role. Host election is gated by capability profile:

- PTY support
- command execution support
- storage and workspace access
- background survivability
- network stability

If active host degrades or dies, failover promotes the best eligible candidate by deterministic ranking:

1. role eligibility
2. capability score
3. heartbeat freshness
4. network quality
5. tie-break by stable device id

### 4.3 Backends

Use a pluggable execution abstraction:

- `PtyBackend`: real shell PTY (desktop, capable Android)
- `SandboxBackend`: restricted shell-like execution for constrained devices
- `RemoteAttachBackend`: stream/control an existing host runtime

The UI binds to one backend interface and does not branch per platform in rendering code.

### 4.4 Event model (local-first, sync-safe)

All activity is represented as append-only typed events and persisted local-first.

Core event families:

- session lifecycle: start/resume/close
- host lease: beat/expired/failover-start/failover-complete
- conversation stream: token/tool deltas
- process stream: stdout/stderr chunks, stdin writes, resize, terminate
- arbitration: accepted/rejected/stale/rebase-required
- governance: permission prompts and approvals

Events are durable and replayable for instant attach and recovery.

## 5) Multi-Writer Arbitration Model (v1)

### 5.1 Two planes

- Draft plane (collaborative): multiple devices/users can edit prompt drafts concurrently using CRDT text semantics.
- Action plane (authoritative): send/execute/interrupt/approval actions are serialized by host arbiter.

### 5.2 Intent envelope

All action-plane intents include:

- `intent_id`
- `session_id`
- `user_id`
- `device_id`
- `target` (`turn` or `process`)
- `expected_turn_id` and/or `expected_process_epoch`
- `timestamp`
- payload

### 5.3 Ordering and conflict policy

- Deterministic ordering key: `(server_recv_ts, user_id, device_id, intent_id)`.
- CAS guard rejects stale intents when expected ids do not match current head.
- Rejections are explicit and machine-readable (`winner_intent_id`, `reason`, `rebase_hint`).
- Idempotency via `intent_id` dedup cache across failover and reconnect.

### 5.4 Process ownership semantics

- Multiple writers are allowed by default.
- Optionally pin temporary stdin ownership for sensitive long-running commands.
- Arbitration banners in UI must explain conflicts, dropped/stale writes, and winning intent.

## 6) Multi-User Collaboration Model (v1)

### 6.1 Roles

- `owner`: full control, policy authority, destructive command authority
- `editor`: collaborative write access under policy
- `observer`: live stream and context visibility only

### 6.2 Membership and trust

- v1 membership source: approved contacts/team list only.
- Membership and role changes are signed events in session metadata stream.
- Session keys are distributed per participant using wrapped-key entries.

### 6.3 Governance

- Destructive operations default to elevated approval rules.
- Policy supports per-role overrides and per-session runtime changes.
- Every mutation has audit stamps: `user_id`, `device_id`, `intent_id`, `policy_rule_id`.

## 7) YOLO Policy System

### 7.1 Defaults

- owner -> `yolo_max`
- editor -> `yolo_safe`
- observer -> `readonly`

### 7.2 Risk tiers

- `low`: auto-run
- `medium`: auto-run with checkpoint
- `high`: confirm or delegated rule

Typical high-risk classes:

- broad delete or recursive destructive operations
- out-of-workspace writes
- dependency installs and environment-changing commands
- remote pushes/releases

### 7.3 Config layering

Override order:

1. org/team default
2. workspace default
3. session config
4. runtime override

Config must be versioned, synced, and replay-safe.

## 8) UX Design for "Coding Feels Like Gaming"

Not game mechanics; game-grade responsiveness and team flow.

- Mission panel: current objective, subgoals, blockers.
- Presence rail: who is viewing, typing, controlling.
- Control baton: request/grant/take-back flows for active control.
- High-tempo stream: immediate deltas for model, tool, and process output.
- Lightweight event beats (subtle visual emphasis, no noisy gimmicks).
- Fast command palette and slash operations.
- Checkpoint timeline for branch/retry/time travel of session decisions.

## 9) Startup Header and ASCII Treatment

- Keep startup primarily metadata-first (like pi): shortcuts, model, mode, host device, policy preset, loaded skills/extensions.
- Add a branded optional ASCII banner block in the stream:
  - deterministic per session seed
  - theme-aware fallback for constrained terminals
  - short reveal only, dismissible, replayable on attach

pi does not require a large ASCII startup art block by default; this is an intentional `oo` enhancement.

## 10) Platform Strategy

- Desktop/laptop: full host capability expected.
- Android: target full parity, capability-gated local host when available.
- iOS: attach/control path is primary; host role allowed only when capability checks pass.

Product parity is defined by session continuity and control semantics, not by forcing identical local subprocess behavior on all devices.

## 11) Integration Plan in `oo` (Module Boundaries)

Keep feature in-repo and design for future extraction.

Proposed new domain boundaries:

- `src/agent/session/` (session lifecycle, host lease, failover)
- `src/agent/arbitration/` (intent ordering, CAS checks, dedup)
- `src/agent/backend/` (`pty`, `sandbox`, `remote_attach`)
- `src/agent/policy/` (risk tiers, role presets, resolver)
- `src/agent/model/` (events, snapshots, role/membership model)
- `src/agent/ui/` (Dioxus components for stream/editor/presence)

Route integration:

- Replace placeholder in `src/components/features/ai.rs` with composed agent UI shell.
- Preserve existing router entry (`Route::Ai`) and nav semantics.

Sync integration:

- Use existing local-first pending-op and DHT sync patterns for agent session records.
- Reuse background error surfacing for non-fatal agent failures.

## 12) Failure and Recovery Rules

- Missed lease beats -> deterministic election.
- Host handoff emits continuity marker (`lease_epoch` bump).
- Rehydrate from checkpoint + event tail, never from ad-hoc mutable state.
- Degraded mode keeps read/observe and local draft editing until host is healthy.
- Reconnect should reattach to existing process/session whenever possible.

## 13) Verification Requirements

Build/lint checks:

- `cargo check`
- `cargo clippy -- -D warnings`
- `dotenvx run -- ~/.cargo/bin/dx build --platform macos`
- `dotenvx run -- ~/.cargo/bin/dx build --platform web` (if web paths are touched)

Scenario matrix (manual or automated as added later):

- multi-device simultaneous stream attach
- failover during active process output
- multi-writer conflict arbitration correctness
- reconnect without replacing process when possible
- role and policy enforcement for risky operations
- approved-contact-only collaboration access
- Android capability downgrade and fallback behavior

Release gate for v1:

- no data loss across failover/reconnect
- deterministic action ordering
- explicit conflict visibility
- auditability of all mutating actions

## 14) Delivery Slices (M0 -> M3)

M0: Foundation

- session/event schemas
- host lease heartbeat and election
- attach stream plumbing

M1: Single-user multi-device

- full stream and command loop
- reconnect/failover continuity
- startup header and baseline terminal UX

M2: Multi-user collaboration

- roles, membership, signed governance events
- multi-writer arbitration with conflict surfaces

M3: YOLO policy and polish

- hybrid-by-role defaults
- configurable policy layering
- mission/presence/baton UX polish
- optional ASCII startup enhancement

## 15) Out of Scope for v1

- Open public invite links/codes (beyond approved contacts)
- Full plugin marketplace rollout
- Cross-organization trust federation
- Cosmetic-only gamification not tied to usability

## 16) Extraction Strategy (Post-v1)

Do not split now. Revisit extraction after:

- at least two internal consumers need the same agent core
- API churn is low across multiple releases
- `oo`-specific integration is mostly isolated to a bridge layer

At that point, move `session/arbitration/backend/policy` into workspace crates first, then consider external OSS split.
